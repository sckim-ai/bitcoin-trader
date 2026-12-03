import sqlite3, os, datetime as dt
con = sqlite3.connect(f"file:{os.path.expandvars(r'%LOCALAPPDATA%\bitcoin-trader\bitcoin_trader.db')}?mode=ro", uri=True)
for m in ("ETH", "BTC"):
    rows = con.execute("select timestamp from market_data where market=? and timeframe='hour' order by timestamp", (m,)).fetchall()
    ts = [dt.datetime.fromisoformat(r[0].replace('Z', '+00:00')) for r in rows]
    by = {}
    for t in ts: by[t.year] = by.get(t.year, 0) + 1
    gaps = [(a, b) for a, b in zip(ts, ts[1:]) if (b - a).total_seconds() > 3600]
    big = sorted(gaps, key=lambda g: (g[1] - g[0]), reverse=True)[:3]
    print(m, "bars", len(ts), "first", ts[0], "last", ts[-1])
    print("  per year", by)
    print("  gaps>1h", len(gaps), "largest", [(str(a), round((b - a).total_seconds() / 3600)) for a, b in big])
    dup = con.execute("select count(*) from (select timestamp from market_data where market=? and timeframe='hour' group by timestamp having count(*)>1)", (m,)).fetchone()[0]
    print("  duplicate timestamps", dup)
