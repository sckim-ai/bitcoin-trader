import sqlite3, os
import numpy as np
con = sqlite3.connect(f"file:{os.path.expandvars(r'%LOCALAPPDATA%\bitcoin-trader\bitcoin_trader.db')}?mode=ro", uri=True)
def load(m):
    return con.execute("select timestamp, close from market_data where market=? and timeframe='hour' and timestamp>='2021-11-01' and timestamp<'2026-10-01' order by timestamp", (m,)).fetchall()
e = load("ETH"); b = dict(load("BTC"))
ts = [r[0] for r in e]; c = np.array([r[1] for r in e])
# BTC forward-fill
bt = []; last = 0.0
for t in ts:
    last = b.get(t, last); bt.append(last)
bt = np.array(bt)
start = next(i for i, t in enumerate(ts) if t >= "2022-07-01")
def sma(x, n):
    out = np.full(len(x), np.nan); cs = np.cumsum(np.insert(x, 0, 0))
    out[n-1:] = (cs[n:] - cs[:-n]) / n; return out
def band(x, m, b):
    held = False; out = np.zeros(len(x), bool)
    for i in range(len(x)):
        if not np.isnan(m[i]): held = (x[i] >= m[i]*(1-b)) if held else (x[i] > m[i]*(1+b))
        out[i] = held
    return out
def evaluate(pos, fee=0.0005):
    # 평가 구간: start-1 종가 기준, 보유 상태 pos[start-1]에서 시작 (Rust simulate_window와 같은 방식)
    eq = 1.0; trades = []; held = pos[start-1]; entry = c[start-1] if held else None
    peak = 1.0; mdd = 0.0
    for i in range(start, len(c)):
        if held: eq *= c[i] / c[i-1]
        if pos[i] != held:
            eq *= (1 - fee)
            if held: trades.append(c[i] / entry * (1 - fee) ** 2 - 1)
            else: entry = c[i]
            held = pos[i]
        peak = max(peak, eq); mdd = max(mdd, 1 - eq / peak)
    if held: trades.append(c[-1] / entry * (1 - fee) ** 2 - 1)
    wins = sum(t > 0 for t in trades)
    return eq - 1, len(trades), wins / max(1, len(trades)), mdd
for name, pos in [("V8 50/3%", band(c, sma(c, 1200), .03)), ("V8 20/0%", band(c, sma(c, 480), 0)),
                  ("V9 50/3% + BTC 100/2%", band(c, sma(c, 1200), .03) & band(bt, sma(bt, 2400), .02))]:
    r, n, w, mdd = evaluate(pos)
    print(f"PY {name}: return {r*100:+.2f}% trades {n} win {w*100:.1f}% mdd {mdd*100:.1f}%")
