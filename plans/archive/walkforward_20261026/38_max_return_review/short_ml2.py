"""short_ml.py 후속: 결합의 비용·지연 민감도, 전량(앱 방식) 롱+숏, 숏 보유 기간, 숏 규모별 강제상환 여유."""
import itertools, os
import numpy as np, pandas as pd
from short_ml import M, db_hourly, short_pos, net_short, net_long, stat, nested, trades, OOS0

u, btc = db_hourly("ETH"), db_hourly("BTC")
spot = pd.read_pickle(os.path.join(M.CACHE, "spot_ETHUSDT.pkl"))
perp = pd.read_pickle(os.path.join(M.CACHE, "perp_ETHUSDT.pkl"))
x = M.features(u, btc, spot, perp)
c, r = u["close"], u["close"].pct_change()
g = lambda pre: [k for k in x if k.startswith(pre)]
subsets = {"pfk": list(x.columns), "pf": g("p_") + g("f_"), "pk": g("p_") + g("k_"), "p": g("p_")}
L, S = {}, {}
for (name, cols), h in itertools.product(subsets.items(), M.HORIZONS):
    p = M.predictions(x, c, h, name, cols)
    for sm, (hi, lo) in itertools.product(M.SMOOTH, M.THRESHOLDS):
        ps = p.rolling(sm).mean().dropna() if sm > 1 else p
        L[(name, h, sm, hi, lo)] = M.position(ps, hi, lo)
        S[(name, h, sm, hi, lo)] = short_pos(ps, round(1 - hi, 2), round(1 - lo, 2))
L, S = pd.DataFrame(L).fillna(0), pd.DataFrame(S).fillna(0)
RL = pd.DataFrame({k: net_long(L[k], r) for k in L})
RS = pd.DataFrame({k: net_short(S[k], r) for k in S})
wl, ws = nested(L, RL), nested(S, RS)
ws0 = ws.where(wl.reindex(ws.index).fillna(0) == 0, 0)

print("[A] 롱 + 숏×0.5 민감도 (비중 방식)")
for nm, kw_l, kw_s in [("기본", {}, {}), ("비용 2배", dict(cost=.002), dict(cost=.002)), ("1h 지연", dict(delay=1), dict(delay=1)),
                       ("수수료 0.1%/일", {}, dict(fee=.001)), ("비용2배+지연+수수료2배", dict(cost=.002, delay=1), dict(cost=.002, delay=1, fee=.001))]:
    print(f"  {nm:<22}", stat(net_long(wl, r, **kw_l) + net_short(ws0 * 0.5, r, **kw_s)), "| 롱만", stat(net_long(wl, r, **kw_l)).split("| CAGR")[1].split("|")[0])

print("\n[B] 다른 선택 방식에서의 숏 (nested top3 / top10 / 6개월 / 모델별 12개 평균)")
print("  top3            ", stat(net_short(nested(S, RS, 3), r)))
print("  top10           ", stat(net_short(nested(S, RS, 10), r)))
for k in sorted({(a, b) for a, b, *_ in S.columns}):
    cols = [q for q in S.columns if q[0] == k[0] and q[1] == k[1]]
    print(f"  {k[0]:>3} {k[1]}h 12개 평균", stat(RS[cols].mean(axis=1)))


def binary(w, tin, tout):
    pos, held = np.zeros(len(w)), 0
    for i, v in enumerate(w.values):
        held = (v >= tout) if held else (v >= tin)
        pos[i] = held
    return pd.Series(pos, index=w.index)


print("\n[C] 전량(앱 방식): 롱 in1.0/out0.8 + 숏 in/out, 숏 규모 0.5")
bl = binary(wl, 1.0, 0.8)
trl = trades(bl[bl.index >= OOS0], c, 1)
print("  롱만                 ", stat(net_long(bl, r)), f"| 거래 {len(trl)}, 승률 {100*(trl>0).mean():.0f}%")
for tin, tout in [(0.6, 0.4), (0.8, 0.6), (1.0, 0.8)]:
    bs = binary(ws, tin, tout).where(bl.reindex(ws.index).fillna(0) == 0, 0)
    trs = trades(bs[bs.index >= OOS0], c, -1)
    allt = np.concatenate([trl, trs])
    print(f"  + 숏 {tin}/{tout} ×0.5     ", stat(net_long(bl, r) + net_short(bs * 0.5, r)),
          f"| 숏 거래 {len(trs)}, 숏 승률 {100*(trs>0).mean():.0f}%, 전체 승률 {100*(allt>0).mean():.0f}%")
    print(f"  + 숏 {tin}/{tout} ×0.5 악조건", stat(net_long(bl, r, cost=.002, delay=1) + net_short(bs * 0.5, r, cost=.002, delay=1, fee=.001)))

print("\n[D] 숏 보유 기간(전량 0.8/0.6), 30일 만기 대비")
bs = binary(ws, 0.8, 0.6)
bs = bs[bs.index >= OOS0]
ch = bs.diff().fillna(bs)
ent, ext = list(bs.index[ch > 0]), list(bs.index[ch < 0])
dur, adv = [], []
for a in ent:
    b = next((e for e in ext if e > a), None)
    if b is None:
        break
    dur.append((b - a).total_seconds() / 86400)
    adv.append(u["high"][a:b].max() / c[a] - 1)
dur, adv = np.array(dur), np.array(adv)
print(f"  거래 {len(dur)}: 보유 중앙값 {np.median(dur):.1f}일, 90% {np.quantile(dur,.9):.1f}일, 최장 {dur.max():.1f}일, 30일 초과 {int((dur>30).sum())}건")
print(f"  진입가 대비 최대 역행(고가 기준): 중앙값 {100*np.median(adv):+.1f}%, 95% {100*np.quantile(adv,.95):+.1f}%, 최악 {100*adv.max():+.1f}%")
for ltv in [0.85, 0.7, 0.5]:
    lim = 0.95 / ltv - 1
    print(f"  담보 대비 숏 {ltv:.0%}: 강제상환까지 +{100*lim:.0f}% 상승 여유 → 과거 해당 {int((adv>=lim).sum())}건")

print("\n[E] 연도·국면별 숏 기여 (숏×0.5, 롱 0일 때만)")
sr = net_short(ws0 * 0.5, r)
sr = sr[sr.index >= OOS0]
print("  숏 부분만 연도별 %:", " / ".join(f"{((1+v).prod()-1)*100:+.0f}" for _, v in sr.groupby(sr.index.year)))
q = sr.groupby([sr.index.year, sr.index.quarter]).apply(lambda v: ((1 + v).prod() - 1) * 100)
print(f"  분기 {len(q)}개 중 양수 {int((q>0).sum())}, 최악 {q.min():+.0f}%, 최고 {q.max():+.0f}%")
