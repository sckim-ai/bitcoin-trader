"""V15-ML 신호 생성기.

Upbit 시간봉(앱 DB)과 Binance 현물·선물 시간봉(공개 API)으로 특징을 만들고, 그래디언트
부스팅 모델 8개(특징 묶음 4 × 예측 24·72시간)를 누적 학습(3개월마다 재학습)한다. 모델마다
매매 기준 6가지를 적용해 설정 48개의 보유 여부를 만들고, 분기마다 직전 12개월 순수익 상위
5개의 평균을 목표 비중(0 ~ 1)으로 삼아 앱 DB의 `ml_signals` 테이블에 쓴다.

숏(코인빌리기 공매도) 목표 비중도 같은 방식으로 만든다: 롱 설정을 뒤집은 숏 설정 48개(예측이
직전 180일 분포의 하위 30 / 20 / 10%에 들면 공매도) 중 직전 12개월 순수익(이용수수료 포함)
상위 5개의 평균을 `short_signal` 열에 쓴다.

사용:
    python ml_signal.py            # 신호 갱신(처음 실행은 10 ~ 20분, 이후 1분 안쪽)
    python ml_signal.py --report   # 갱신 후 연도별 성과 요약 출력
    python ml_signal.py --dry-run  # DB에 쓰지 않음
    python ml_signal.py --log      # 출력을 캐시 폴더의 ml_signal.log에 기록(자동 실행용)

필요 패키지: requirements.txt. 캐시(Binance 데이터, 학습된 모델)는 DB 옆 `ml_signal/` 폴더.
검증 기록: Manual/strategy-v15-ml.md
"""
import argparse
import itertools
import os
import pickle
import sqlite3
import time
import warnings

import numpy as np
import pandas as pd
import requests
from sklearn.ensemble import HistGradientBoostingRegressor

warnings.filterwarnings("ignore")

MARKET = "ETH"
DB = os.path.join(os.environ["LOCALAPPDATA"], "bitcoin-trader", "bitcoin_trader.db")
CACHE = os.path.join(os.path.dirname(DB), "ml_signal")
TRAIN_START = pd.Timestamp("2021-01-01", tz="UTC")  # 첫 예측 구간 시작(그 전은 학습 전용)
SIGNAL_START = pd.Timestamp("2022-01-01", tz="UTC")  # 설정 선택에 12개월이 필요
COST = 0.001  # 설정 선택에 쓰는 편도 비용
HORIZONS = [24, 72]
THRESHOLDS = [(0.7, 0.4), (0.8, 0.5), (0.9, 0.5)]  # 진입·청산 분위(직전 180일 예측 분포)
SMOOTH = [1, 12]
TOP_N, LOOKBACK_MONTHS, STEP_MONTHS = 5, 12, 3
BORROW_FEE_DAY = 0.0005  # 코인빌리기 이용수수료(하루). 숏 설정 선택에만 쓴다


def upbit_hourly(market):
    con = sqlite3.connect(f"file:{DB}?mode=ro", uri=True)
    d = pd.read_sql(
        "select timestamp, open, high, low, close, volume from market_data "
        "where market=? and timeframe='hour' order by timestamp",
        con, params=[market], parse_dates=["timestamp"],
    ).set_index("timestamp")
    con.close()
    # 앱이 아직 저장하지 않은 최근 봉은 Upbit 공개 API에서 직접 받아 덧붙인다
    r = requests.get("https://api.upbit.com/v1/candles/minutes/60", params={"market": f"KRW-{market}", "count": 200}, timeout=20)
    r.raise_for_status()
    t = pd.DataFrame(r.json())[["candle_date_time_utc", "opening_price", "high_price", "low_price", "trade_price", "candle_acc_trade_volume"]]
    t.columns = ["timestamp", "open", "high", "low", "close", "volume"]
    t["timestamp"] = pd.to_datetime(t["timestamp"], utc=True)
    t = t.set_index("timestamp").sort_index()
    d = pd.concat([d[d.index < t.index[0]], t])
    # 마감된 봉만 쓴다
    return d[d.index + pd.Timedelta(hours=1) <= pd.Timestamp.now(tz="UTC")]


def binance_hourly(symbol, futures):
    """캐시에 이어서 받는다. 마감된 봉만 남긴다."""
    path = os.path.join(CACHE, f"{'perp' if futures else 'spot'}_{symbol}.pkl")
    old = pd.read_pickle(path) if os.path.exists(path) else None
    t = int((old.index[-1] if old is not None else pd.Timestamp("2019-12-01", tz="UTC")).timestamp() * 1000)
    url = "https://fapi.binance.com/fapi/v1/klines" if futures else "https://api.binance.com/api/v3/klines"
    rows = []
    while True:
        r = requests.get(url, params=dict(symbol=symbol, interval="1h", startTime=t, limit=1000), timeout=20)
        r.raise_for_status()
        j = r.json()
        if not j:
            break
        rows += j
        t = j[-1][0] + 1
        if len(j) < 1000:
            break
        time.sleep(0.15)
    new = pd.DataFrame(rows, columns="t o h l c v ct qv n tbv tbq x".split())
    new["t"] = pd.to_datetime(new["t"], unit="ms", utc=True)
    new = new.set_index("t").drop(columns=["ct", "x"]).astype(float)
    d = new if old is None else pd.concat([old[old.index < new.index[0]], new]) if len(new) else old
    d = d[d.index + pd.Timedelta(hours=1) <= pd.Timestamp.now(tz="UTC")]
    d.to_pickle(path)
    return d


def features(u, btc, spot, perp):
    ix, c = u.index, u["close"]
    s, p = spot.reindex(ix).ffill(), perp.reindex(ix).ffill()
    bc = btc["close"].reindex(ix).ffill()
    z = lambda x, n: (x - x.rolling(n).mean()) / x.rolling(n).std()
    x = pd.DataFrame(index=ix)
    for n in [1, 4, 24, 72, 168, 720]:
        x[f"p_ret_{n}"] = c / c.shift(n) - 1
    x["p_btc_ret_1"] = bc / bc.shift(1) - 1
    x["p_btc_ret_24"] = bc / bc.shift(24) - 1
    x["p_rel_72"] = (c / bc) / (c / bc).shift(72) - 1
    x["p_vol_24"] = c.pct_change().rolling(24).std()
    x["p_vol_ratio"] = x["p_vol_24"] / c.pct_change().rolling(720).std()
    for name, d in [("spot", s), ("perp", p)]:  # 매수 체결 비중
        for n in [4, 24, 72]:
            x[f"f_imb_{name}_{n}"] = (2 * d["tbq"] - d["qv"]).rolling(n).sum() / d["qv"].rolling(n).sum()
    x["f_vol_z"] = z(np.log(s["qv"].rolling(24).sum()), 720)
    x["f_avg_trade"] = z(np.log(s["qv"] / s["n"]).rolling(24).mean(), 720)
    imp = np.log(c / s["c"])  # 원화 가격 ÷ 달러 가격 = 내재 환율 → 김치 프리미엄 변화
    x["k_kimchi_z"] = z(imp, 720)
    x["k_kimchi_d24"] = imp.diff(24)
    x["k_upbit_share"] = z(np.log((u["volume"] * c).rolling(24).sum() / (s["qv"].rolling(24).sum() * np.exp(imp))), 720)
    x["t_hour"] = ix.hour
    x["t_dow"] = ix.dayofweek
    return x.replace([np.inf, -np.inf], np.nan)


def predictions(x, c, h, name, cols):
    """분기마다 그 전 데이터로 학습한 모델로 그 분기를 예측한다. 모델은 캐시."""
    xs = x[cols].dropna()
    y = (c.shift(-h) / c - 1).reindex(xs.index)
    out, t = [], TRAIN_START
    while t <= xs.index[-1]:
        t2 = t + pd.DateOffset(months=STEP_MONTHS)
        path = os.path.join(CACHE, f"model_{MARKET}_{name}_{h}_{t:%Y%m%d}.pkl")
        if os.path.exists(path):
            m = pickle.load(open(path, "rb"))
        else:
            tr = y[y.index < t - pd.Timedelta(hours=h)].dropna()
            m = HistGradientBoostingRegressor(
                max_depth=3, learning_rate=0.03, max_iter=200, min_samples_leaf=500,
                l2_regularization=1.0, random_state=0,
            ).fit(xs.loc[tr.index][::4], tr[::4])
            pickle.dump(m, open(path, "wb"))
        te = xs[(xs.index >= t) & (xs.index < t2)]
        if len(te):
            out.append(pd.Series(m.predict(te), index=te.index))
        t = t2
    return pd.concat(out)


def position(p, hi, lo, win=24 * 180):
    """예측이 직전 180일 분포의 hi 분위를 넘으면 보유, lo 분위 밑이면 청산."""
    a = p.rolling(win, min_periods=24 * 30).quantile(hi).shift(1).values
    b = p.rolling(win, min_periods=24 * 30).quantile(lo).shift(1).values
    pos, held = np.zeros(len(p)), 0
    for i, v in enumerate(p.values):
        if held == 0 and v > a[i]:
            held = 1
        elif held == 1 and v < b[i]:
            held = 0
        pos[i] = held
    return pd.Series(pos, index=p.index)


def short_position(p, lo, out, win=24 * 180):
    """예측이 직전 180일 분포의 lo 분위 밑이면 공매도, out 분위를 넘으면 청산(`position`의 거울상)."""
    a = p.rolling(win, min_periods=24 * 30).quantile(lo).shift(1).values
    b = p.rolling(win, min_periods=24 * 30).quantile(out).shift(1).values
    pos, held = np.zeros(len(p)), 0
    for i, v in enumerate(p.values):
        if held == 0 and v < a[i]:
            held = 1
        elif held == 1 and v > b[i]:
            held = 0
        pos[i] = held
    return pd.Series(pos, index=p.index)


def net(pos, r, cost=COST):
    pp = pos.shift(1).fillna(0)
    return pp * r.reindex(pos.index).fillna(0) - pp.diff().abs().fillna(0) * cost


def net_short(pos, r, cost=COST, fee=BORROW_FEE_DAY):
    pp = pos.shift(1).fillna(0)
    return -pp * r.reindex(pos.index).fillna(0) - pp.diff().abs().fillna(0) * cost - pp * fee / 24


def select(P, R):
    """분기마다 직전 12개월 순수익 상위 TOP_N개 설정의 보유 여부 평균."""
    parts, t = [], SIGNAL_START
    while t <= P.index[-1]:
        t2 = t + pd.DateOffset(months=STEP_MONTHS)
        past = R[(R.index >= t - pd.DateOffset(months=LOOKBACK_MONTHS)) & (R.index < t)]
        top = np.log1p(past).sum().sort_values(ascending=False).index[:TOP_N]
        parts.append(P.loc[(P.index >= t) & (P.index < t2), top].mean(axis=1))
        t = t2
    return pd.concat(parts).round(4)


def build_signal():
    os.makedirs(CACHE, exist_ok=True)
    u, btc = upbit_hourly(MARKET), upbit_hourly("BTC")
    x = features(u, btc, binance_hourly(MARKET + "USDT", False), binance_hourly(MARKET + "USDT", True))
    c, r = u["close"], u["close"].pct_change()
    g = lambda pre: [k for k in x if k.startswith(pre)]
    subsets = {"pfk": list(x.columns), "pf": g("p_") + g("f_"), "pk": g("p_") + g("k_"), "p": g("p_")}
    cfg, scfg = {}, {}
    for (name, cols), h in itertools.product(subsets.items(), HORIZONS):
        p = predictions(x, c, h, name, cols)
        for sm, (hi, lo) in itertools.product(SMOOTH, THRESHOLDS):
            ps = p.rolling(sm).mean().dropna() if sm > 1 else p
            cfg[(name, h, sm, hi, lo)] = position(ps, hi, lo)
            scfg[(name, h, sm, hi, lo)] = short_position(ps, round(1 - hi, 2), round(1 - lo, 2))
    P, S = pd.DataFrame(cfg).fillna(0), pd.DataFrame(scfg).fillna(0)
    signal = pd.DataFrame({
        "signal": select(P, pd.DataFrame({k: net(P[k], r) for k in P})),
        "short": select(S, pd.DataFrame({k: net_short(S[k], r) for k in S})),
    }).fillna(0)
    return signal, r


def write(signal):
    con = sqlite3.connect(DB, timeout=60)
    con.execute(
        "CREATE TABLE IF NOT EXISTS ml_signals (market TEXT NOT NULL, timestamp TEXT NOT NULL, "
        "signal REAL NOT NULL, updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, "
        "short_signal REAL NOT NULL DEFAULT 0, PRIMARY KEY (market, timestamp))"
    )
    if "short_signal" not in [c[1] for c in con.execute("PRAGMA table_info(ml_signals)")]:
        con.execute("ALTER TABLE ml_signals ADD COLUMN short_signal REAL NOT NULL DEFAULT 0")  # 앱 마이그레이션 022와 같음
    rows = [(MARKET, t.strftime("%Y-%m-%dT%H:%M:%SZ"), float(a), float(b))
            for t, a, b in zip(signal.index, signal["signal"], signal["short"])]
    with con:
        con.executemany("INSERT OR REPLACE INTO ml_signals (market, timestamp, signal, short_signal) VALUES (?,?,?,?)", rows)
    con.close()
    return len(rows)


def report(signal, r):
    long, short = signal["signal"], signal["short"].where(signal["signal"] == 0, 0)  # 숏은 롱 비중이 0일 때만
    held = (long >= 0.6).astype(float)  # 앱 기본값과 비슷한 단순 기준(이력 없이 0.6 이상 보유)
    for name, ret in [("목표 비중 그대로", net(long, r)), ("0.6 이상일 때 전량", net(held, r)),
                      ("롱 + 숏 50%", net(long, r) + net_short(short * 0.5, r))]:
        y = ret.groupby(ret.index.year).apply(lambda v: ((1 + v).prod() - 1) * 100).round(0).astype(int)
        eq = (1 + ret).cumprod()
        print(f"{name}: " + " / ".join(f"{k} {v:+d}%" for k, v in y.items())
              + f" | 최대 낙폭 {(eq / eq.cummax() - 1).min() * 100:.0f}%")


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--report", action="store_true")
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--log", action="store_true", help="화면 대신 캐시 폴더의 ml_signal.log에 기록(자동 실행용)")
    a = ap.parse_args()
    if a.log:
        import sys, traceback
        os.makedirs(CACHE, exist_ok=True)
        sys.stdout = sys.stderr = open(os.path.join(CACHE, "ml_signal.log"), "a", encoding="utf8")
        print(f"--- {pd.Timestamp.now(tz='UTC'):%Y-%m-%d %H:%M:%S} UTC")
    try:
        signal, r = build_signal()
        print(f"신호 {len(signal)}개, 마지막 {signal.index[-1]:%Y-%m-%d %H:%M} UTC = "
              f"롱 {signal['signal'].iloc[-1]:.2f} / 숏 {signal['short'].iloc[-1]:.2f}")
        if not a.dry_run:
            print(f"ml_signals에 {write(signal)}행 기록")
        if a.report:
            report(signal, r)
    except Exception:
        if not a.log:
            raise
        traceback.print_exc()
        sys.exit(1)
