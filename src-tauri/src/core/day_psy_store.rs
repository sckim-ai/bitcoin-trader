//! Persistent day-PSY pipeline.
//!
//! Design (matches the clean-semantic plan, separate from legacy hybrid):
//! * Each hour bar owns a `day_psy` column — computed once at ingest, never
//!   recomputed. Write-once guarantees deterministic back-test results across
//!   rebuilds of the DB from the same Upbit snapshot.
//! * `day_psy(hour bar)` = PSY(`calc_psy` period=10 over day closes) of the
//!   latest day candle already **closed** at the bar's open
//!   (`indicators::day_psy_ref_date`). Never a forming candle → no lookahead,
//!   and the value can't depend on when the row happened to be ingested.
//! * Warmup (first 10 day candles) leaves `day_psy = NULL`. Strategies
//!   interpret NULL → NaN at load time and rely on `NaN < threshold == false`
//!   to skip those bars without adding explicit branches.
//!
//! Call `refresh_day_psy(conn, market)` after ingesting new candles for
//! that market (either timeframe). Idempotent: only NULL rows get
//! populated so the function is safe to call repeatedly.

use crate::core::indicators;
use crate::migration::csv_import;
use rusqlite::{params, Connection};
use std::collections::BTreeMap;

/// Populate `day_psy` on every hour-bar in `market_data` that is currently
/// NULL. Returns the number of rows updated. Missing day-candle history for
/// a given KST date leaves the corresponding hour row untouched — callers
/// can re-run once the day candle arrives.
pub fn refresh_day_psy(
    conn: &Connection,
    market: &str,
) -> Result<usize, Box<dyn std::error::Error>> {
    // 1. Build the KST-date → closed day-PSY map from stored day candles.
    //    DB상 마지막 일봉은 형성 중이거나 앱 종료로 갱신이 멈춘 값일 수 있다 —
    //    다음 일봉이 저장돼야 마감이 확인되므로 제외. (write-once라 미확정 값이
    //    한 번 기록되면 영구히 남는다.)
    let day_candles = csv_import::load_candles(conn, market, "day", None)?;
    if day_candles.len() < 2 {
        return Ok(0);
    }
    let psy_map = indicators::build_day_psy_map(&day_candles[..day_candles.len() - 1]);

    // 2. For each hour row with NULL day_psy, look up the latest closed
    //    day-PSY. Skip warmup (0.0) or missing entries.
    let mut stmt = conn.prepare(
        "SELECT id, timestamp FROM market_data
         WHERE market = ?1 AND timeframe = 'hour' AND day_psy IS NULL",
    )?;
    let rows: Vec<(i64, String)> = stmt
        .query_map(params![market], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);

    let tx = conn.unchecked_transaction()?;
    let mut update_stmt = tx.prepare(
        "UPDATE market_data SET day_psy = ?1 WHERE id = ?2",
    )?;
    let mut updated = 0usize;
    for (id, ts_str) in rows {
        let ts: chrono::DateTime<chrono::Utc> = match ts_str.parse() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if let Some(&psy) = psy_map.get(&indicators::day_psy_ref_date(ts)) {
            if psy != 0.0 {
                update_stmt.execute(params![psy, id])?;
                updated += 1;
            }
        }
    }
    drop(update_stmt);
    tx.commit()?;

    Ok(updated)
}

/// Load `(Vec<Candle>, Vec<Option<f64>>)` side-by-side: candles as usual
/// and the persisted `day_psy` column aligned by index. NULL in DB becomes
/// `None`; downstream code converts to `f64::NAN` when building indicators.
pub fn load_hour_with_day_psy(
    conn: &Connection,
    market: &str,
    since: Option<&str>,
    until: Option<&str>,
) -> Result<(Vec<crate::models::market::Candle>, Vec<Option<f64>>), Box<dyn std::error::Error>> {
    let mut where_clauses = String::from("market = ?1 AND timeframe = 'hour'");
    let mut idx = 2usize;
    let since_owned = since.map(str::to_string);
    let until_owned = until.map(str::to_string);
    if since_owned.is_some() {
        where_clauses.push_str(&format!(" AND timestamp >= ?{}", idx));
        idx += 1;
    }
    if until_owned.is_some() {
        where_clauses.push_str(&format!(" AND timestamp <= ?{}", idx));
    }
    let sql = format!(
        "SELECT timestamp, open, high, low, close, volume, day_psy
         FROM market_data WHERE {} ORDER BY timestamp ASC",
        where_clauses
    );
    let mut stmt = conn.prepare(&sql)?;

    let mut bound_args: Vec<&dyn rusqlite::ToSql> = vec![&market];
    if let Some(s) = since_owned.as_ref() { bound_args.push(s); }
    if let Some(u) = until_owned.as_ref() { bound_args.push(u); }

    let mut candles = Vec::new();
    let mut day_psy_values = Vec::new();
    let rows = stmt.query_map(rusqlite::params_from_iter(bound_args), |row| {
        let ts_str: String = row.get(0)?;
        let open: f64 = row.get(1)?;
        let high: f64 = row.get(2)?;
        let low: f64 = row.get(3)?;
        let close: f64 = row.get(4)?;
        let volume: f64 = row.get(5)?;
        let day_psy: Option<f64> = row.get(6)?;
        Ok((ts_str, open, high, low, close, volume, day_psy))
    })?;
    for row in rows {
        let (ts_str, open, high, low, close, volume, day_psy) = row?;
        let timestamp: chrono::DateTime<chrono::Utc> = ts_str
            .parse()
            .unwrap_or_else(|_| chrono::DateTime::parse_from_rfc3339("2000-01-01T00:00:00Z").unwrap().into());
        candles.push(crate::models::market::Candle {
            timestamp,
            open,
            high,
            low,
            close,
            volume,
        });
        day_psy_values.push(day_psy);
    }
    Ok((candles, day_psy_values))
}

/// Build a `MarketData` vector from DB rows: loads hour candles + persisted
/// day_psy, then computes the rest of the indicator set on the hour series.
/// NULL day_psy → `f64::NAN` so strategy buy-conditions (`psy_day < T`)
/// naturally skip warmup bars.
pub fn load_market_data(
    conn: &Connection,
    market: &str,
    since: Option<&str>,
    until: Option<&str>,
) -> Result<Vec<crate::models::market::MarketData>, Box<dyn std::error::Error>> {
    let (candles, day_psy_values) = load_hour_with_day_psy(conn, market, since, until)?;
    if candles.is_empty() {
        return Ok(Vec::new());
    }
    let psy_map: BTreeMap<chrono::NaiveDate, f64> = candles
        .iter()
        .zip(day_psy_values.iter())
        .filter_map(|(c, v)| {
            v.map(|val| (indicators::day_psy_ref_date(c.timestamp), val))
        })
        .collect();
    let indicator_sets = indicators::calculate_all_with_day_psy(&candles, Some(&psy_map));
    let mut data: Vec<crate::models::market::MarketData> = candles
        .into_iter()
        .zip(indicator_sets)
        .map(|(candle, indicators)| crate::models::market::MarketData { candle, indicators })
        .collect();
    if market != REFERENCE_MARKET {
        attach_reference_close(conn, &mut data)?;
    }
    attach_ml_signal(conn, market, &mut data);
    Ok(data)
}

/// 학습 모델 신호를 직전 값으로 채워 쓸 수 있는 최대 시간. 넘으면 0(미보유)으로 본다.
pub const ML_SIGNAL_MAX_STALE_HOURS: i64 = 3;

/// 각 봉에 `ml_signals`의 목표 비중을 `indicators.ml_signal`(롱)·`ml_short_signal`(숏)로 붙인다. 같은 시각 신호가 없으면
/// 최대 `ML_SIGNAL_MAX_STALE_HOURS`시간 전 값까지 쓰고, 그보다 오래되면 0. 테이블이 없거나
/// 읽기에 실패해도 0으로 두고 넘어간다(다른 전략에 영향 없음).
pub fn attach_ml_signal(conn: &Connection, market: &str, data: &mut [crate::models::market::MarketData]) {
    let (Some(first), Some(last)) = (data.first(), data.last()) else { return };
    let fmt = |t: chrono::DateTime<chrono::Utc>| t.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let stale = chrono::Duration::hours(ML_SIGNAL_MAX_STALE_HOURS);
    let Ok(mut stmt) = conn.prepare(
        "SELECT timestamp, signal, short_signal FROM ml_signals
         WHERE market = ?1 AND timestamp >= ?2 AND timestamp <= ?3 ORDER BY timestamp ASC",
    ) else { return };
    let Ok(rows) = stmt.query_map(
        rusqlite::params![market, fmt(first.candle.timestamp - stale), fmt(last.candle.timestamp)],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, f64>(1)?, row.get::<_, f64>(2)?)),
    ) else { return };
    let sigs: Vec<(chrono::DateTime<chrono::Utc>, f64, f64)> =
        rows.filter_map(|r| r.ok()).filter_map(|(ts, s, sh)| ts.parse().ok().map(|t| (t, s, sh))).collect();
    let mut j = 0usize;
    let mut latest: Option<(chrono::DateTime<chrono::Utc>, f64, f64)> = None;
    for d in data.iter_mut() {
        while j < sigs.len() && sigs[j].0 <= d.candle.timestamp {
            latest = Some(sigs[j]);
            j += 1;
        }
        (d.indicators.ml_signal, d.indicators.ml_short_signal) = match latest {
            Some((t, s, sh)) if d.candle.timestamp - t <= stale => (s, sh),
            _ => (0.0, 0.0),
        };
    }
}

/// `candle_ts` 봉(또는 그 뒤)의 학습 모델 신호가 `ml_signals`에 기록돼 있는가. 테이블이 없으면 false.
/// 라이브 스케줄러가 V15-ML 세션을 돌리기 전에 방금 닫힌 봉의 신호가 도착했는지 볼 때 쓴다.
pub fn has_ml_signal(conn: &Connection, market: &str, candle_ts: chrono::DateTime<chrono::Utc>) -> bool {
    conn.query_row(
        "SELECT 1 FROM ml_signals WHERE market = ?1 AND timestamp >= ?2 LIMIT 1",
        rusqlite::params![market, candle_ts.format("%Y-%m-%dT%H:%M:%SZ").to_string()],
        |_| Ok(()),
    )
    .is_ok()
}

/// 교차 자산 필터(V9)의 기준 시장.
pub const REFERENCE_MARKET: &str = "BTC";

/// 각 봉에 같은 시각의 BTC 시간봉 종가를 `indicators.ref_close`로 붙인다. 같은 시각 봉이 아직
/// 없으면(라이브에서 BTC 최신 봉이 늦게 기록된 경우 등) 직전 BTC 종가로 채운다. 첫 BTC 봉 이전은 0.
pub fn attach_reference_close(
    conn: &Connection,
    data: &mut [crate::models::market::MarketData],
) -> Result<(), Box<dyn std::error::Error>> {
    let (Some(first), Some(last)) = (data.first(), data.last()) else { return Ok(()) };
    let fmt = |t: chrono::DateTime<chrono::Utc>| t.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    // 직전 값으로 채울 수 있게 하루 앞부터 읽는다
    let since = fmt(first.candle.timestamp - chrono::Duration::days(1));
    let until = fmt(last.candle.timestamp);
    let mut stmt = conn.prepare(
        "SELECT timestamp, close FROM market_data
         WHERE market = ?1 AND timeframe = 'hour' AND timestamp >= ?2 AND timestamp <= ?3
         ORDER BY timestamp ASC",
    )?;
    let refs: Vec<(chrono::DateTime<chrono::Utc>, f64)> = stmt
        .query_map(rusqlite::params![REFERENCE_MARKET, since, until], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, f64>(1)?))
        })?
        .filter_map(|r| r.ok())
        .filter_map(|(ts, c)| ts.parse().ok().map(|t| (t, c)))
        .collect();
    let mut j = 0usize;
    let mut last_close = 0.0;
    for d in data.iter_mut() {
        while j < refs.len() && refs[j].0 <= d.candle.timestamp {
            last_close = refs[j].1;
            j += 1;
        }
        d.indicators.ref_close = last_close;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_close_is_aligned_and_forward_filled() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE market_data (market TEXT, timeframe TEXT, timestamp TEXT, open REAL, high REAL,
             low REAL, close REAL, volume REAL, day_psy REAL);",
        )
        .unwrap();
        for (h, c) in [(0, 10.0), (1, 11.0), (2, 12.0), (3, 13.0)] {
            conn.execute("INSERT INTO market_data VALUES ('ETH','hour',?1,?2,?2,?2,?2,1,NULL)",
                rusqlite::params![format!("2026-01-01T0{h}:00:00Z"), c]).unwrap();
        }
        // BTC는 01시 봉이 빠져 있다 → 01시는 00시 값으로 채워져야 한다
        for (h, c) in [(0, 100.0), (2, 102.0), (3, 103.0)] {
            conn.execute("INSERT INTO market_data VALUES ('BTC','hour',?1,?2,?2,?2,?2,1,NULL)",
                rusqlite::params![format!("2026-01-01T0{h}:00:00Z"), c]).unwrap();
        }
        let d = load_market_data(&conn, "ETH", None, None).unwrap();
        let refs: Vec<f64> = d.iter().map(|x| x.indicators.ref_close).collect();
        assert_eq!(refs, vec![100.0, 100.0, 102.0, 103.0]);
        // BTC 자신은 기준을 붙이지 않는다
        let b = load_market_data(&conn, "BTC", None, None).unwrap();
        assert!(b.iter().all(|x| x.indicators.ref_close == 0.0));
    }

    #[test]
    fn ml_signal_is_forward_filled_up_to_stale_limit() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE market_data (market TEXT, timeframe TEXT, timestamp TEXT, open REAL, high REAL,
             low REAL, close REAL, volume REAL, day_psy REAL);",
        )
        .unwrap();
        for h in 0..8 {
            conn.execute("INSERT INTO market_data VALUES ('BTC','hour',?1,1,1,1,1,1,NULL)",
                rusqlite::params![format!("2026-01-01T0{h}:00:00Z")]).unwrap();
        }
        // 테이블이 없으면 모두 0
        let d = load_market_data(&conn, "BTC", None, None).unwrap();
        assert!(d.iter().all(|x| x.indicators.ml_signal == 0.0));
        let at = |h: u32| format!("2026-01-01T0{h}:00:00Z").parse::<chrono::DateTime<chrono::Utc>>().unwrap();
        assert!(!has_ml_signal(&conn, "BTC", at(1)));
        conn.execute_batch(include_str!("../../migrations/021_ml_signals.sql")).unwrap();
        conn.execute_batch(include_str!("../../migrations/022_ml_short_signal.sql")).unwrap();
        // 01시 0.6, 02시 1.0 뒤로 신호 없음 → 05시(3시간 뒤)까지 1.0, 06시부터 0. 숏 비중도 같은 규칙.
        for (h, s, sh) in [(1, 0.6, 0.2), (2, 1.0, 0.0)] {
            conn.execute("INSERT INTO ml_signals (market, timestamp, signal, short_signal) VALUES ('BTC',?1,?2,?3)",
                rusqlite::params![format!("2026-01-01T0{h}:00:00Z"), s, sh]).unwrap();
        }
        let d = load_market_data(&conn, "BTC", None, None).unwrap();
        let s: Vec<f64> = d.iter().map(|x| x.indicators.ml_signal).collect();
        assert_eq!(s, vec![0.0, 0.6, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0]);
        let sh: Vec<f64> = d.iter().map(|x| x.indicators.ml_short_signal).collect();
        assert_eq!(sh, vec![0.0, 0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        // 02시 봉 신호까지 기록됨 → 02시는 도착, 03시는 아직, 다른 시장은 없음
        assert!(has_ml_signal(&conn, "BTC", at(2)));
        assert!(!has_ml_signal(&conn, "BTC", at(3)));
        assert!(!has_ml_signal(&conn, "ETH", at(1)));
    }

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../../migrations/001_initial.sql")).unwrap();
        conn.execute_batch(include_str!("../../migrations/003_day_psy.sql")).unwrap();
        conn
    }

    fn insert(conn: &Connection, tf: &str, ts: &str, close: f64) {
        conn.execute(
            "INSERT INTO market_data (market, timeframe, timestamp, open, high, low, close, volume)
             VALUES ('ETH', ?1, ?2, ?3, ?3, ?3, ?3, 1.0)",
            params![tf, ts, close],
        ).unwrap();
    }

    fn hour_psy(conn: &Connection, ts: &str) -> Option<f64> {
        conn.query_row(
            "SELECT day_psy FROM market_data WHERE timeframe = 'hour' AND timestamp = ?1",
            params![ts], |r| r.get(0),
        ).unwrap()
    }

    #[test]
    fn refresh_waits_until_referenced_day_candle_is_closed() {
        let conn = setup();
        // 09-15..09-28 일봉 14개 (warmup 10 이후 PSY 산출 가능). 마지막(09-28)은 DB상 최신 = 미마감으로 간주.
        for d in 15..=28 {
            let close = if d % 3 == 0 { 100.0 - d as f64 } else { 100.0 + d as f64 };
            insert(&conn, "day", &format!("2026-09-{d:02}T00:00:00Z"), close);
        }
        insert(&conn, "hour", "2026-09-28T19:00:00Z", 1.0); // → 09-27 일봉(마감) 참조
        insert(&conn, "hour", "2026-09-29T00:00:00Z", 1.0); // → 09-28 일봉 참조

        refresh_day_psy(&conn, "ETH").unwrap();
        assert!(hour_psy(&conn, "2026-09-28T19:00:00Z").is_some());
        // 다음 일봉이 들어오기 전엔 09-28 일봉이 확정됐다고 볼 수 없다 → NULL 유지.
        assert_eq!(hour_psy(&conn, "2026-09-29T00:00:00Z"), None);

        // 09-29 일봉 도착 = 09-28 마감 확인 → 채워짐, 값은 09-28 일봉 PSY.
        insert(&conn, "day", "2026-09-29T00:00:00Z", 50.0);
        refresh_day_psy(&conn, "ETH").unwrap();
        let days = csv_import::load_candles(&conn, "ETH", "day", None).unwrap();
        let expected = indicators::build_day_psy_map(&days)[&chrono::NaiveDate::from_ymd_opt(2026, 9, 28).unwrap()];
        assert_eq!(hour_psy(&conn, "2026-09-29T00:00:00Z"), Some(expected));
    }
}
