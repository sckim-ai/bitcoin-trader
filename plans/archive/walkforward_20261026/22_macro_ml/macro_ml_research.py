"""매크로 활용 방식 + 머신러닝 연구 (일봉, numpy만 사용).

E0 기준: V9 구조(ETH 밴드 + BTC 밴드), 매월 직전 24개월 수익 최대 파라미터 선택
E1 매크로 국면별 ETH 밴드 전환 (위험선호: 좁은 밴드 / 위험회피: 넓은 밴드) + BTC 필터
E2 V9 + 매크로 위험선호 국면에서만 눌림 매수(익절/손절/7일) 합성
E3 머신러닝(로지스틱, 부스팅 스텀프) 7일 후 수익 방향 예측: 단독 / V9 필터, 매크로 피처 유무

공통: 일봉 종가 신호 → 다음 날 종가 체결, 편도 비용 0.1%, 운용 2022-07 ~ 2026-09, 매월 재설정.
매크로는 하루 전 확정값(FRED), 주말·휴일은 직전 값.
"""
import os, sys, sqlite3, math, itertools
import numpy as np

sys.stdout.reconfigure(encoding="utf-8")
MACRO = sys.argv[1]
COST = float(os.environ.get("COST", "0.001"))
DB = os.path.expandvars(r"%LOCALAPPDATA%\bitcoin-trader\bitcoin_trader.db")
con = sqlite3.connect(f"file:{DB}?mode=ro", uri=True)


def load(market):
    rows = con.execute("select substr(timestamp,1,10), close, volume from market_data where market=? and timeframe='day' order by timestamp", (market,)).fetchall()
    return {d: (c, v) for d, c, v in rows}


eth, btc = load("ETH"), load("BTC")
dates = sorted(d for d in eth if d in btc and d >= "2019-12-01")
E = np.array([eth[d][0] for d in dates]); V = np.array([eth[d][1] for d in dates]); B = np.array([btc[d][0] for d in dates])
n = len(dates)
idx = {d: i for i, d in enumerate(dates)}


def macro(code):
    path = os.path.join(MACRO, code + ".csv")
    vals = {}
    for line in open(path, encoding="utf-8").read().splitlines()[1:]:
        p = line.split(",")
        try:
            vals[p[0]] = float(p[1])
        except Exception:
            pass
    keys = sorted(vals)
    out = np.full(n, np.nan); j = -1; last = np.nan
    import datetime as dt
    for i, d in enumerate(dates):
        usable = (dt.date.fromisoformat(d) - dt.timedelta(days=1)).isoformat()
        while j + 1 < len(keys) and keys[j + 1] <= usable:
            j += 1; last = vals[keys[j]]
        out[i] = last
    return out


M = {c: macro(c) for c in ["DGS10", "DGS30", "DGS2", "DFII10", "T10Y2Y", "DCOILWTICO", "DTWEXBGS", "VIXCLS", "SP500", "NASDAQCOM", "WALCL"]}


def sma(x, k):
    out = np.full(len(x), np.nan)
    c = np.cumsum(np.insert(np.nan_to_num(x), 0, 0.0))
    valid = np.cumsum(np.insert(~np.isnan(x), 0, 0))
    for i in range(k - 1, len(x)):
        if valid[i + 1] - valid[i + 1 - k] == k:
            out[i] = (c[i + 1] - c[i + 1 - k]) / k
    return out


def band(x, m, b):
    held = False; out = np.zeros(len(x), bool)
    for i in range(len(x)):
        if not np.isnan(m[i]):
            held = (x[i] >= m[i] * (1 - b)) if held else (x[i] > m[i] * (1 + b))
        out[i] = held
    return out


def run(want, a, b):
    """want[t] = 종가 t 결정 → 종가 t+1 체결. [a, b) 구간 수익, 거래(연속 보유 구간) 목록."""
    eq = 1.0; pos = False; trades = []; teq = 1.0; daily = []
    for t in range(a, b):
        if t > a and pos:
            r = E[t] / E[t - 1]; eq *= r; teq *= r
        w = bool(want[t - 1]) if t >= 1 else False
        if w != pos:
            eq *= 1 - COST; teq *= 1 - COST
            if pos:
                trades.append(teq - 1)
            else:
                teq = 1 - COST
            pos = w
        daily.append(eq)
    if pos:
        trades.append(teq - 1)
    return eq - 1, trades, np.array(daily)


def month_starts(start, end):
    out = []; y, m = start
    while (y, m) < end:
        out.append(f"{y:04d}-{m:02d}-01"); m += 1
        if m == 13: y += 1; m = 1
    return out


def first_idx(d):
    return next(i for i, x in enumerate(dates) if x >= d)


MONTHS = month_starts((2022, 7), (2026, 10))
BOUNDS = [first_idx(m) for m in MONTHS] + [first_idx("2026-10-01") if "2026-10-01" <= dates[-1] else n]


def shift_months(d, k):
    y, m = int(d[:4]), int(d[5:7]); t = y * 12 + m - 1 + k
    return f"{t // 12:04d}-{t % 12 + 1:02d}-01"


def walkforward(cands):
    """cands: list of bool arrays. 매월 직전 24개월 수익 최대 후보를 그 달에 사용 → 연결된 체결 시계열로 평가."""
    final = np.zeros(n, bool)
    for mi, m in enumerate(MONTHS):
        a = first_idx(shift_months(m, -24)); s, e = BOUNDS[mi], BOUNDS[mi + 1]
        best = max(range(len(cands)), key=lambda k: run(cands[k], max(a, 1), s)[0])
        final[s - 1:e - 1] = cands[best][s - 1:e - 1]   # 결정 t는 체결 t+1 — 그 달 체결분의 결정 구간
    return evaluate(final)


def evaluate(final):
    s, e = BOUNDS[0], BOUNDS[-1]
    ret, trades, path = run(final, s, e)
    mrets = []
    for mi in range(len(MONTHS)):
        a, b = BOUNDS[mi] - s, BOUNDS[mi + 1] - s
        prev = path[a - 1] if a > 0 else 1.0
        mrets.append(path[b - 1] / prev - 1)
    dr = np.diff(np.log(path))
    sharpe = dr.mean() / dr.std() * math.sqrt(365) if dr.std() > 0 else 0
    pk = np.maximum.accumulate(path); mdd = ((pk - path) / pk).max()
    wins = sum(1 for t in trades if t > 0)
    return dict(ret=ret, sharpe=sharpe, mdd=mdd, trades=len(trades), wr=wins / max(1, len(trades)), monthly=np.array(mrets), expo=final[s - 1:e - 1].mean())


# ── E0 V9 구조 후보 ──
eth_b = {(d, b): band(E, sma(E, d), b) for d in (20, 30, 50, 70, 100, 150) for b in (0, .01, .02, .03, .05)}
btc_b = {(k, b): band(B, sma(B, k), b) for k in (50, 100, 150, 200) for b in (0, .02, .03, .05)}
v8 = list(eth_b.values())
v9 = [e & f for e in eth_b.values() for f in btc_b.values()]
btc100 = btc_b[(100, .02)]
results = {}
results["ETH 단순 보유"] = evaluate(np.ones(n, bool))
results["V8 구조"] = walkforward(v8)
results["E0 V9 구조 (기준)"] = walkforward(v9)


def favorable(code, k, rising):
    x = M[code]; m = sma(x, k)
    ok = np.where(np.isnan(x) | np.isnan(m), True, (x > m) if rising else (x < m))
    return ok


MAC = [("DGS10", False, "미10년 하락"), ("DGS2", False, "미2년 하락"), ("T10Y2Y", True, "금리차 확대"), ("DFII10", False, "실질금리 하락"),
       ("VIXCLS", False, "VIX 하락"), ("SP500", True, "S&P 상승"), ("NASDAQCOM", True, "나스닥 상승"), ("WALCL", True, "연준자산 증가"),
       ("DTWEXBGS", False, "달러 약세"), ("DCOILWTICO", False, "유가 하락")]

# ── E1 매크로 국면별 ETH 밴드 전환 (+BTC 필터) ──
for code, rising, name in MAC:
    cands = []
    for k in (50, 100):
        on = favorable(code, k, rising)
        for d in (30, 50, 70, 100):
            m = sma(E, d)
            for b_on, b_off in ((0, .03), (0, .05), (.01, .05), (.01, .08), (.02, .08)):
                # 국면에 따라 진입·청산 밴드를 바꾸는 히스테리시스
                held = False; out = np.zeros(n, bool)
                for i in range(n):
                    if not np.isnan(m[i]):
                        bb = b_on if on[i] else b_off
                        held = (E[i] >= m[i] * (1 - bb)) if held else (E[i] > m[i] * (1 + bb))
                    out[i] = held
                for f in (btc100, btc_b[(50, .02)]):
                    cands.append(out & f)
    results[f"E1 국면 밴드전환: {name}"] = walkforward(cands)


# ── E2 V9 + 위험선호 국면 눌림 매수 ──
def rolling_high(x, k):
    out = np.full(len(x), np.nan)
    for i in range(k, len(x)):
        out[i] = x[i - k:i].max()
    return out


hi7 = rolling_high(E, 7)


def dip(regime, depth, tp, sl, maxd):
    held = False; entry = 0; days = 0; out = np.zeros(n, bool)
    for i in range(n):
        if not held:
            if regime[i] and not np.isnan(hi7[i]) and E[i] <= hi7[i] * (1 - depth):
                held = True; entry = E[i]; days = 0
        else:
            days += 1
            if E[i] >= entry * (1 + tp) or E[i] <= entry * (1 - sl) or days >= maxd or not regime[i]:
                held = False
        out[i] = held
    return out


v9_best_struct = [eth_b[(d, b)] & btc100 for d in (30, 50, 70, 100) for b in (0, .02, .03)]
for code, rising, name in MAC[:8]:
    on = favorable(code, 50, rising) & btc100
    dips = [dip(on, dp, tp, sl, 7) for dp in (.05, .08, .12) for tp in (.05, .08) for sl in (.08,)]
    cands = [a | b for a in v9_best_struct for b in dips]
    results[f"E2 V9 + 눌림({name})"] = walkforward(cands)


# ── E3 머신러닝 ──
def pct(x, k):
    out = np.full(len(x), np.nan); out[k:] = x[k:] / x[:-k] - 1; return out


def dist(x, k):
    return x / sma(x, k) - 1


def rsi(x, k=14):
    d = np.diff(x, prepend=x[0]); up = np.where(d > 0, d, 0); dn = np.where(d < 0, -d, 0)
    au, ad = sma(up, k), sma(dn, k); return np.where(ad > 0, 100 - 100 / (1 + au / np.where(ad > 0, ad, 1)), 50)


def change(x, k):
    out = np.full(len(x), np.nan); out[k:] = x[k:] - x[:-k]; return out


ret1 = pct(E, 1)
vol14 = np.array([np.nanstd(ret1[max(0, i - 13):i + 1]) if i >= 14 else np.nan for i in range(n)])
tech = {"eth_r7": pct(E, 7), "eth_r30": pct(E, 30), "eth_d20": dist(E, 20), "eth_d50": dist(E, 50), "eth_d100": dist(E, 100), "eth_d200": dist(E, 200),
        "eth_vol14": vol14, "eth_rsi": rsi(E), "eth_vr": V / sma(V, 30), "btc_r7": pct(B, 7), "btc_r30": pct(B, 30), "btc_d50": dist(B, 50),
        "btc_d100": dist(B, 100), "btc_d200": dist(B, 200), "ratio_r30": pct(E / B, 30), "ratio_d50": dist(E / B, 50)}
mac = {"dgs10_c20": change(M["DGS10"], 20), "dgs2_c20": change(M["DGS2"], 20), "t10y2y": M["T10Y2Y"], "dfii10_c20": change(M["DFII10"], 20),
       "vix": M["VIXCLS"], "vix_c20": change(M["VIXCLS"], 20), "dxy_r20": pct(M["DTWEXBGS"], 20), "spx_r20": pct(M["SP500"], 20),
       "spx_d100": dist(M["SP500"], 100), "ndx_r20": pct(M["NASDAQCOM"], 20), "wti_r20": pct(M["DCOILWTICO"], 20), "walcl_r60": pct(M["WALCL"], 60)}
H = 7
label = np.full(n, np.nan)
for t in range(n - H - 1):
    label[t] = 1.0 if E[t + 1 + H] / E[t + 1] - 1 > 2 * COST else 0.0


def logistic(X, y, l2=1.0, it=300, lr=0.5):
    w = np.zeros(X.shape[1]); b0 = 0.0
    for _ in range(it):
        p = 1 / (1 + np.exp(-(X @ w + b0)))
        g = X.T @ (p - y) / len(y) + l2 * w / len(y); gb = (p - y).mean()
        w -= lr * g; b0 -= lr * gb
    return lambda Z: 1 / (1 + np.exp(-(Z @ w + b0)))


def boost(X, y, rounds=150, lr=0.1):
    """로지스틱 손실 그래디언트 부스팅, 깊이 1 스텀프(피처별 분위수 후보 9개)."""
    F = np.zeros(len(y)); base = math.log((y.mean() + 1e-6) / (1 - y.mean() + 1e-6)); F += base; stumps = []
    qs = [np.quantile(X[:, j], np.linspace(.1, .9, 9)) for j in range(X.shape[1])]
    for _ in range(rounds):
        p = 1 / (1 + np.exp(-F)); g = y - p; best = None
        for j in range(X.shape[1]):
            for th in qs[j]:
                left = X[:, j] <= th
                if left.all() or (~left).all():
                    continue
                gl, gr = g[left].mean(), g[~left].mean()
                gain = left.sum() * gl * gl + (~left).sum() * gr * gr
                if best is None or gain > best[0]:
                    best = (gain, j, th, gl, gr)
        _, j, th, gl, gr = best
        stumps.append((j, th, lr * gl * 4, lr * gr * 4))
        F += np.where(X[:, j] <= th, lr * gl * 4, lr * gr * 4)

    def pred(Z):
        f = np.full(len(Z), base)
        for j, th, a, b in stumps:
            f += np.where(Z[:, j] <= th, a, b)
        return 1 / (1 + np.exp(-f))
    return pred


def ml_probs(feats, model):
    Xall = np.column_stack([feats[k] for k in feats])
    prob = np.full(n, np.nan)
    for mi, m in enumerate(MONTHS):
        s, e = BOUNDS[mi], BOUNDS[mi + 1]
        tr_end = s - 1 - (H + 1)            # 라벨 겹침 제거 (purge)
        tr_start = first_idx(shift_months(m, -24))
        rows = [t for t in range(tr_start, tr_end) if not np.isnan(label[t]) and not np.isnan(Xall[t]).any()]
        X = Xall[rows]; y = label[rows]
        mu, sd = X.mean(0), X.std(0) + 1e-9
        f = model((X - mu) / sd, y)
        Z = np.nan_to_num((Xall[s - 1:e - 1] - mu) / sd)
        prob[s - 1:e - 1] = f(Z)
    return prob


def hyst(p, on=0.55, off=0.45):
    held = False; out = np.zeros(n, bool)
    for i in range(n):
        if not np.isnan(p[i]):
            held = (p[i] >= off) if held else (p[i] > on)
        out[i] = held
    return out


for mname, model in (("로지스틱", logistic), ("부스팅", boost)):
    for fname, feats in (("기술+매크로", {**tech, **mac}), ("기술만", tech)):
        p = ml_probs(feats, model)
        results[f"E3 ML {mname} [{fname}] 단독"] = evaluate(hyst(p))
        results[f"E3 ML {mname} [{fname}] × V9"] = walkforward([c & (np.nan_to_num(p, nan=1.0) > 0.5) for c in v9])

base = results["E0 V9 구조 (기준)"]["monthly"]
print(f"# 매크로·ML 연구 (일봉, 운용 2022-07 ~ 2026-09, 매월 재설정, 편도 비용 {COST*100:.1f}%)\n")
print("| 방식 | 누적 | 연환산 Sharpe | MDD | 승률 | 거래 | 보유 비율 | V9 대비 월 t |")
print("|---|---|---|---|---|---|---|---|")
for k, r in results.items():
    d = r["monthly"] - base; t = d.mean() / (d.std(ddof=1) / math.sqrt(len(d))) if d.std() > 0 else 0
    print(f"| {k} | {r['ret']*100:+.0f}% | {r['sharpe']:.2f} | {r['mdd']*100:.0f}% | {r['wr']*100:.0f}% | {r['trades']} | {r['expo']*100:.0f}% | {t:+.2f} |")
