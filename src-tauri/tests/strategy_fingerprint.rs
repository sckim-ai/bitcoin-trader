//! 전략 출력 지문 — 리팩터링 전후로 전략 결과가 1비트도 바뀌지 않았는지 확인한다.
//! 실DB(읽기 전용) 데이터에 기본값 + 시드 고정 무작위 파라미터 N개를 돌려 결과를 한 줄씩 출력.
//! 두 버전의 출력 파일을 diff 하면 된다:
//! ```text
//! FP_OUT=a.txt cargo test --release --features tauri-app --test strategy_fingerprint -- --ignored
//! ```

use bitcoin_trader_lib::core::day_psy_store::load_market_data;
use bitcoin_trader_lib::core::optimizer::set_parameter;
use bitcoin_trader_lib::models::trading::TradingParameters;
use bitcoin_trader_lib::strategies::StrategyRegistry;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use rusqlite::{Connection, OpenFlags};
use std::fmt::Write as _;

#[test]
#[ignore]
fn strategy_fingerprint() {
    let keys: Vec<String> = std::env::var("FP_STRATEGIES")
        .unwrap_or_else(|_| "V3,V3.1,V5,V5.1,V6".into())
        .split(',')
        .map(|s| s.trim().to_string())
        .collect();
    let n: u64 = std::env::var("FP_N").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    let conn = Connection::open_with_flags(
        bitcoin_trader_lib::db::paths::local_db_path(),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let data = load_market_data(&conn, "ETH", Some("2024-01-01T00:00:00Z"), Some("2026-10-01T00:00:00Z")).unwrap();
    let registry = StrategyRegistry::new();
    let mut out = String::new();
    for key in &keys {
        let s = registry.get(key).expect("registered");
        let ranges = s.parameter_ranges();
        for seed in 0..=n {
            let mut p = TradingParameters::default();
            if seed > 0 {
                let mut rng = StdRng::seed_from_u64(seed);
                for r in &ranges {
                    let v = r.min + rng.gen::<f64>() * (r.max - r.min);
                    set_parameter(&mut p, &r.name, v);
                }
            }
            let res = s.run_simulation(&data, &p);
            let idx_sum: usize = res.trades.iter().map(|t| t.buy_index * 7 + t.sell_index).sum();
            let _ = writeln!(
                out,
                "{key} seed={seed} ret={:.10} trades={} idx={} wr={:.6} mdd={:.6} sig={} last={}",
                res.total_return, res.total_trades, idx_sum, res.win_rate, res.max_drawdown,
                res.signal_log.len(), res.last_position
            );
        }
    }
    let path = std::env::var("FP_OUT").unwrap_or_else(|_| "target/fingerprint.txt".into());
    std::fs::write(&path, &out).unwrap();
    println!("{} lines → {path}", out.lines().count());
}

/// V8 교차 확인 — 추세 규칙 벤치마크(`trend_filter_benchmark`)와 같은 파라미터면 비슷한 누적이 나와야 한다.
#[test]
#[ignore]
fn v8_sanity_vs_trend_benchmark() {
    let conn = Connection::open_with_flags(
        bitcoin_trader_lib::db::paths::local_db_path(),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let data = load_market_data(&conn, "ETH", Some("2020-06-01T00:00:00Z"), Some("2026-09-30T23:59:59Z")).unwrap();
    let start = data.iter().position(|d| d.candle.timestamp.to_rfc3339() >= "2021-01-01".to_string()).unwrap();
    let s = StrategyRegistry::new();
    let v8 = s.get("V8").unwrap();
    for (days, band, fee) in [(50.0, 0.03, 0.0005), (50.0, 0.03, 0.001), (20.0, 0.02, 0.001)] {
        let p = TradingParameters { v8_sma_days: days, v8_band: band, ..TradingParameters { v3_fee_rate: fee, ..Default::default() } };
        let r = v8.run_simulation(&data[start - 24 * 200..], &p);
        println!("V8 sma={days} band={band} fee={fee}: total={:+.0}% trades={} mdd={:.0}%", r.total_return, r.total_trades, r.max_drawdown);
    }
}
