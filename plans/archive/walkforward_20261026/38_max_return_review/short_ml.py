"""V15-ML 모델의 '하락 예측'으로 공매도(코인빌리기)를 했을 때의 성과.

운영 파이프라인(tools/ml_signal/ml_signal.py)의 특징·캐시된 모델을 그대로 쓴다(네트워크 호출 없음,
DB는 읽기 전용). 숏 설정 48개 = 모델 8 × (진입·청산 분위 3 × 평활 2), 롱 설정의 거울상.
비용: 편도 0.1% + 빌리기 이용수수료 하루 0.05%(Upbit 문서 예시값).
"""
import itertools, os, sqlite3, sys
import numpy as np, pandas as pd

sys.path.insert(0, r"D:\SW\bitcoin-trader\tools\ml_signal")
import ml_signal as M

FEE_DAY = 0.0005
OOS0 = pd.Timestamp("2022-01-01", tz="UTC")


def db_hourly(market):
    con = sqlite3.connect(f"file:{M.DB}?mode=ro", uri=True)
    d = pd.read_sql("select timestamp, open, high, low, close, volume from market_data "
                    "where market=? and timeframe='hour' order by timestamp", con, params=[market],
                    parse_dates=["timestamp"]).set_index("timestamp")
    con.close()
    if d.index.tz is None:
        d.index = d.index.tz_localize("UTC")
    return d


def short_pos(p, lo_q, out_q, win=24 * 180):
    a = p.rolling(win, min_periods=24 * 30).quantile(lo_q).shift(1).values
    b = p.rolling(win, min_periods=24 * 30).quantile(out_q).shift(1).values
    pos, held = np.zeros(len(p)), 0
    for i, v in enumerate(p.values):
        if held == 0 and v < a[i]:
            held = 1
        elif held == 1 and v > b[i]:
            held = 0
        pos[i] = held
    return pd.Series(pos, index=p.index)


def net_short(pos, r, cost=M.COST, fee=FEE_DAY, delay=0):
    pp = pos.shift(1 + delay).fillna(0)
    return -pp * r.reindex(pos.index).fillna(0) - pp.diff().abs().fillna(0) * cost - pp * fee / 24


def net_long(pos, r, cost=M.COST, delay=0):
    pp = pos.shift(1 + delay).fillna(0)
    return pp * r.reindex(pos.index).fillna(0) - pp.diff().abs().fillna(0) * cost


def stat(ret):
    ret = ret[ret.index >= OOS0]
    eq = (1 + ret).cumprod()
    y = ret.groupby(ret.index.year).apply(lambda v: ((1 + v).prod() - 1) * 100).round(0).astype(int)
    yrs = (ret.index[-1] - ret.index[0]).days / 365.25
    cagr = (eq.iloc[-1] ** (1 / yrs) - 1) * 100
    mdd = (eq / eq.cummax() - 1).min() * 100
    return " / ".join(f"{v:+d}" for v in y.values) + f" | CAGR {cagr:+.0f}% | MDD {mdd:.0f}%"


def nested(P, R, topn=5):
    parts, t = [], M.SIGNAL_START
    while t <= P.index[-1]:
        t2 = t + pd.DateOffset(months=M.STEP_MONTHS)
        past = R[(R.index >= t - pd.DateOffset(months=M.LOOKBACK_MONTHS)) & (R.index < t)]
        top = np.log1p(past).sum().sort_values(ascending=False).index[:topn]
        parts.append(P.loc[(P.index >= t) & (P.index < t2), top].mean(axis=1))
        t = t2
    return pd.concat(parts)


def trades(pos, c, side, cost=M.COST, fee=FEE_DAY):
    """전량 진입·청산 거래별 순수익."""
    ch = pos.diff().fillna(pos)
    ent, ext = list(pos.index[ch > 0]), list(pos.index[ch < 0])
    out = []
    for a in ent:
        b = next((e for e in ext if e > a), None)
        if b is None:
            break
        g = c[b] / c[a] - 1
        hrs = (b - a).total_seconds() / 3600
        out.append((g if side > 0 else -g - fee * hrs / 24) - 2 * cost)
    return np.array(out)


if __name__ == "__main__":
    u, btc = db_hourly("ETH"), db_hourly("BTC")
    spot = pd.read_pickle(os.path.join(M.CACHE, "spot_ETHUSDT.pkl"))
    perp = pd.read_pickle(os.path.join(M.CACHE, "perp_ETHUSDT.pkl"))
    x = M.features(u, btc, spot, perp)
    c, r = u["close"], u["close"].pct_change()
    g = lambda pre: [k for k in x if k.startswith(pre)]
    subsets = {"pfk": list(x.columns), "pf": g("p_") + g("f_"), "pk": g("p_") + g("k_"), "p": g("p_")}
    L, S, preds = {}, {}, {}
    for (name, cols), h in itertools.product(subsets.items(), M.HORIZONS):
        p = M.predictions(x, c, h, name, cols)
        preds[(name, h)] = p
        for sm, (hi, lo) in itertools.product(M.SMOOTH, M.THRESHOLDS):
            ps = p.rolling(sm).mean().dropna() if sm > 1 else p
            L[(name, h, sm, hi, lo)] = M.position(ps, hi, lo)
            S[(name, h, sm, hi, lo)] = short_pos(ps, round(1 - hi, 2), round(1 - lo, 2))
    L, S = pd.DataFrame(L).fillna(0), pd.DataFrame(S).fillna(0)
    RL = pd.DataFrame({k: net_long(L[k], r) for k in L})
    RS = pd.DataFrame({k: net_short(S[k], r) for k in S})
    print(f"data to {u.index[-1]}  |  years 2022..2026")

    # 0. 예측 분위별 실제 24시간 뒤 수익(모델이 하락도 가려내는가)
    print("\n[0] 예측 분위(직전 180일 기준)별 다음 24h 평균 수익 %, OOS 2022~")
    fwd = (c.shift(-24) / c - 1)
    for k, p in preds.items():
        rk = p.rolling(24 * 180, min_periods=24 * 30).rank(pct=True).shift(0)
        d = pd.DataFrame({"q": rk, "f": fwd.reindex(p.index)}).dropna()
        d = d[d.index >= OOS0]
        b = d.groupby(pd.cut(d.q, [0, .1, .2, .3, .7, .8, .9, 1.0]))["f"].mean() * 100
        print(f"  {k[0]:>3} {k[1]:>2}h  " + "  ".join(f"{v:+.2f}" for v in b.values))
    print("        bins: 0-10 | 10-20 | 20-30 | 30-70 | 70-80 | 80-90 | 90-100 %")

    # 1. 기준
    hold = r.copy()
    print("\n[1] 기준")
    print("  ETH 보유            ", stat(hold))
    print("  ETH 항상 공매도     ", stat(net_short(pd.Series(1.0, index=r.index), r)))
    wl = nested(L, RL)
    print("  롱 nested top5      ", stat(net_long(wl, r)))

    # 2. 숏만
    print("\n[2] 숏만 (편도 0.1% + 이용수수료 0.05%/일)")
    ws = nested(S, RS)
    print("  숏 nested top5      ", stat(net_short(ws, r)), f"| 보유비중 {ws[ws.index>=OOS0].mean():.2f}")
    print("  숏 48개 평균        ", stat(RS.mean(axis=1)))
    print("  숏 nested, 비용 2배 ", stat(net_short(ws, r, cost=2 * M.COST)))
    print("  숏 nested, 1h 지연  ", stat(net_short(ws, r, delay=1)))
    print("  숏 nested, 수수료 0 ", stat(net_short(ws, r, fee=0)))
    cs = np.array([float(stat(RS[k]).split("CAGR ")[1].split("%")[0]) for k in RS])
    print(f"  개별 48개 CAGR: 중앙값 {np.median(cs):+.0f}%, 범위 {cs.min():+.0f} ~ {cs.max():+.0f}%, 양수 {int((cs>0).sum())}/48")

    # 3. 가짜 숏(같은 숏 비중을 시간축으로 민 것) 40개
    print("\n[3] 가짜 숏 비교 (숏 비중을 120일 이상 밀기, 40개)")
    w = ws[ws.index >= OOS0]
    rng = np.random.default_rng(0)
    real = float(stat(net_short(w, r)).split("CAGR ")[1].split("%")[0])
    fake = []
    for _ in range(40):
        k = int(rng.integers(24 * 120, len(w) - 24 * 120))
        f = pd.Series(np.roll(w.values, k), index=w.index)
        fake.append(float(stat(net_short(f, r)).split("CAGR ")[1].split("%")[0]))
    fake = np.array(fake)
    print(f"  실제 {real:+.0f}% | 가짜 중앙값 {np.median(fake):+.0f}%, 범위 {fake.min():+.0f} ~ {fake.max():+.0f}% | 실제가 이긴 비율 {100*(fake<real).mean():.0f}%")

    # 4. 롱 + 숏 결합 (롱 비중이 0일 때만 숏)
    print("\n[4] 롱 + 숏 결합")
    ws0 = ws.where(wl.reindex(ws.index).fillna(0) == 0, 0)
    for sc in [0.25, 0.5, 1.0]:
        comb = net_long(wl, r) + net_short(ws0 * sc, r)
        print(f"  롱 + 숏×{sc:<4}        ", stat(comb))
    # BTC 200일선 아래에서만 숏
    bc = btc["close"].reindex(r.index).ffill()
    bear = (bc < bc.rolling(24 * 200).mean()).shift(1).fillna(False)
    wsb = ws0.where(bear.reindex(ws0.index), 0)
    print("  숏(BTC 200일선 아래만)", stat(net_short(wsb, r)))
    print("  롱 + 숏×0.5(BTC 아래) ", stat(net_long(wl, r) + net_short(wsb * 0.5, r)))

    # 5. 앱 방식(전량) 숏: 숏 합의 비중 기준
    print("\n[5] 전량 숏 (숏 합의 비중 in/out), 거래 승률")
    for tin, tout in [(0.6, 0.4), (0.8, 0.6), (1.0, 0.6), (1.0, 0.8)]:
        pos, held = np.zeros(len(ws)), 0
        for i, v in enumerate(ws.values):
            held = (v >= tout) if held else (v >= tin)
            pos[i] = held
        pos = pd.Series(pos, index=ws.index)
        tr = trades(pos[pos.index >= OOS0], c, -1)
        print(f"  in {tin} / out {tout}: ", stat(net_short(pos, r)),
              f"| 거래 {len(tr)}, 승률 {100*(tr>0).mean():.0f}%, 평균 이익 {100*tr[tr>0].mean():+.1f}% / 손실 {100*tr[tr<=0].mean():+.1f}%")
        mx = []
        ch = pos.diff().fillna(pos)
        for a in pos.index[(ch > 0) & (pos.index >= OOS0)]:
            seg = pos[a:]
            b = seg.index[(seg == 0).values.argmax()] if (seg == 0).any() else seg.index[-1]
            mx.append(c[a:b].max() / c[a] - 1)
        print(f"      보유 중 최대 역행: 중앙값 {100*np.median(mx):+.1f}%, 최악 {100*max(mx):+.1f}%")
