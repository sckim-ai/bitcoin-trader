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


START = os.environ.get("START", "2022-07")
MONTHS = month_starts((int(START[:4]), int(START[5:7])), (2026, 10))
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



# ── 대조군: 후보 집합 효과인지, 매크로 정보 효과인지 ──
def e1_cands(ons):
    cands = []
    for on in ons:
        for d in (30, 50, 70, 100):
            m = sma(E, d)
            for b_on, b_off in ((0, .03), (0, .05), (.01, .05), (.01, .08), (.02, .08)):
                held = False; out = np.zeros(n, bool)
                for i in range(n):
                    if not np.isnan(m[i]):
                        bb = b_on if on[i] else b_off
                        held = (E[i] >= m[i] * (1 - bb)) if held else (E[i] > m[i] * (1 + bb))
                    out[i] = held
                for f in (btc100, btc_b[(50, .02)]):
                    cands.append(out & f)
    return cands


v9s = [eth_b[(d, b)] & btc100 for d in (30, 50, 70, 100) for b in (0, .02, .03)]


def e2_cands(on):
    on = on & btc100
    dips = [dip(on, dp, tp, sl, 7) for dp in (.05, .08, .12) for tp in (.05, .08) for sl in (.08,)]
    return [a | b for a in v9s for b in dips]


def random_regime(seed, mean_len=60):
    rng = np.random.default_rng(seed); out = np.zeros(n, bool); i = 0; state = rng.random() < 0.5
    while i < n:
        L = int(rng.geometric(1 / mean_len)); out[i:i + L] = state; state = not state; i += L
    return out


T = np.ones(n, bool); F = np.zeros(n, bool)
rows = {}
rows["E0 V9 구조"] = walkforward(v9)
rows["E1 대조: 국면 없음 (같은 밴드 후보 전부)"] = walkforward(e1_cands([T, F]))
rows["E1 금리차 확대"] = walkforward(e1_cands([favorable("T10Y2Y", k, True) for k in (50, 100)]))
rows["E2 대조: 국면 없음 (BTC 필터만)"] = walkforward(e2_cands(T))
rows["E2 VIX 하락"] = walkforward(e2_cands(favorable("VIXCLS", 50, False)))
p1, p2 = [], []
for s in range(20):
    p1.append(walkforward(e1_cands([random_regime(s), random_regime(s + 100)]))["ret"])
    p2.append(walkforward(e2_cands(random_regime(s + 200)))["ret"])

print(f"## 대조군 (운용 {MONTHS[0]} ~, 비용 {COST*100:.1f}%)\n")
print("| 방식 | 누적 | Sharpe | MDD | 승률 |")
print("|---|---|---|---|---|")
for k, r in rows.items():
    print(f"| {k} | {r['ret']*100:+.0f}% | {r['sharpe']:.2f} | {r['mdd']*100:.0f}% | {r['wr']*100:.0f}% |")
for name, p, real in (("E1 무작위 국면 20회", p1, rows["E1 금리차 확대"]["ret"]), ("E2 무작위 국면 20회", p2, rows["E2 VIX 하락"]["ret"])):
    p = np.array(p)
    print(f"| {name} | 중앙 {np.median(p)*100:+.0f}% · 90%분위 {np.quantile(p, .9)*100:+.0f}% · 최대 {p.max()*100:+.0f}% | 실제 매크로보다 높은 횟수 {int((p >= real).sum())}/20 | | |")
