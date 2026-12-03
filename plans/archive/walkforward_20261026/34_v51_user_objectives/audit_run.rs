//! 앱 최적화 실행(run)의 front 해를 지정 구간에서 다시 평가해 저장된 holdout 수익과 대조한다.
//! AR_RUN(175) AR_SINCE(2026-04-29) AR_UNTIL(2026-10-29) AR_N(5)
//! cargo test --release --features tauri-app --test audit_run -- --ignored --nocapture

use bitcoin_trader_lib::core::day_psy_store::load_market_data;
use bitcoin_trader_lib::core::optimizer::{set_parameter, simulate_window, with_slippage, Window};
use bitcoin_trader_lib::models::trading::TradingParameters;
use bitcoin_trader_lib::strategies::StrategyRegistry;
use chrono::{Duration, NaiveDate, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;

#[test]
#[ignore]
fn audit_run() {
    let run: i64 = std::env::var("AR_RUN").ok().and_then(|v| v.parse().ok()).unwrap_or(175);
    let since: NaiveDate = std::env::var("AR_SINCE").ok().and_then(|v| v.parse().ok()).unwrap_or(NaiveDate::from_ymd_opt(2026, 4, 29).unwrap());
    let until: NaiveDate = std::env::var("AR_UNTIL").ok().and_then(|v| v.parse().ok()).unwrap_or(NaiveDate::from_ymd_opt(2026, 10, 29).unwrap());
    let n: usize = std::env::var("AR_N").ok().and_then(|v| v.parse().ok()).unwrap_or(5);
    let c = Connection::open_with_flags(bitcoin_trader_lib::db::paths::local_db_path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let key: String = c.query_row("select strategy_key from optimization_runs where id=?", [run], |r| r.get(0)).unwrap();
    let reg = StrategyRegistry::new();
    let s = reg.get(&key).unwrap();
    let utc = |d: NaiveDate| Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap());
    let fmt = |t: chrono::DateTime<Utc>| t.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let data = load_market_data(&c, "ETH", Some(&fmt(utc(since) - Duration::days(240))), Some(&fmt(utc(until) - Duration::seconds(1)))).unwrap();
    let from = data.iter().position(|x| x.candle.timestamp >= utc(since)).unwrap();
    let mut stmt = c
        .prepare("select parameters, metrics_json from optimization_results where run_id=? and generation=(select max(generation) from optimization_results where run_id=?) and rank=0 limit ?")
        .unwrap();
    let rows: Vec<(String, String)> = stmt.query_map([run, run, n as i64], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
    println!("run {run} {key} 구간 {since} ~ {until}");
    for (pj, mj) in rows {
        let pm: HashMap<String, f64> = serde_json::from_str(&pj).unwrap();
        let mm: HashMap<String, f64> = serde_json::from_str(&mj).unwrap();
        let mut p = TradingParameters::default_for_market("ETH");
        for (k, v) in &pm {
            set_parameter(&mut p, k, *v);
        }
        let (r0, _) = simulate_window(s, Window { data: &data, from }, &p);
        let (r1, _) = simulate_window(s, Window { data: &data, from }, &with_slippage(&p, 0.0005));
        println!(
            "저장 holdout {:+.2}% ({}건) | 재계산 수수료만 {:+.2}% / 슬리피지 포함 {:+.2}% ({}건, 승률 {:.0}%)",
            mm.get("holdout_return").copied().unwrap_or(f64::NAN), mm.get("holdout_trades").copied().unwrap_or(f64::NAN),
            r0.total_return, r1.total_return, r1.total_trades, r1.win_rate
        );
    }
}
