//! 검증 방식 점검 (2026-10-28).
//!
//! 1. `audit_fixed_params` — 고정 파라미터 V8 결과를 출력해 Python 독립 계산과 대조
//! 2. `audit_oracle` — 각 운용 분기를 **미리 알고** 그 분기 자체로 최적화(사후 최적화)했을 때의 상한.
//!    전략 구조가 "승률 60% + 많은 거래 + 큰 수익"을 낼 수 있기라도 한지 본다.
//!    목적함수 total_return + win_rate, 분기별 최소 거래 AO_MIN_TRADES(6).
//!
//! cargo test --release --features tauri-app --test audit_oracle -- --ignored --nocapture
//! AO_STRATEGIES(V5,V9) AO_POP(100) AO_GEN(100) AO_MIN_TRADES(6)

use bitcoin_trader_lib::core::day_psy_store::load_market_data;
use bitcoin_trader_lib::core::optimizer::{simulate_window, Individual, Nsga2Optimizer, Window};
use bitcoin_trader_lib::models::config::OptimizerConfig;
use bitcoin_trader_lib::models::market::MarketData;
use bitcoin_trader_lib::models::trading::TradingParameters;
use bitcoin_trader_lib::strategies::StrategyRegistry;
use chrono::{Datelike, Duration, NaiveDate, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};

fn env_or<T: std::str::FromStr>(k: &str, d: T) -> T {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}

fn add_months(d: NaiveDate, m: i32) -> NaiveDate {
    let t = d.year() * 12 + d.month0() as i32 + m;
    NaiveDate::from_ymd_opt(t.div_euclid(12), t.rem_euclid(12) as u32 + 1, 1).unwrap()
}

fn load(conn: &Connection, from: NaiveDate, to: NaiveDate) -> (Vec<MarketData>, usize) {
    let utc = |d: NaiveDate| Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap());
    let fmt = |t: chrono::DateTime<Utc>| t.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let d = load_market_data(conn, "ETH", Some(&fmt(utc(from) - Duration::days(240))), Some(&fmt(utc(to) - Duration::seconds(1)))).unwrap();
    let idx = d.iter().position(|x| x.candle.timestamp >= utc(from)).unwrap_or(d.len());
    (d, idx)
}

fn conn() -> Connection {
    Connection::open_with_flags(bitcoin_trader_lib::db::paths::local_db_path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

#[test]
#[ignore]
fn audit_fixed_params() {
    let c = conn();
    let reg = StrategyRegistry::new();
    let (data, from) = load(&c, NaiveDate::from_ymd_opt(2022, 7, 1).unwrap(), NaiveDate::from_ymd_opt(2026, 10, 1).unwrap());
    for (k, p) in [
        ("V8", TradingParameters { v8_sma_days: 50.0, v8_band: 0.03, v3_fee_rate: 0.0005, ..Default::default() }),
        ("V8", TradingParameters { v8_sma_days: 20.0, v8_band: 0.0, v3_fee_rate: 0.0005, ..Default::default() }),
        ("V9", TradingParameters { v8_sma_days: 50.0, v8_band: 0.03, v9_btc_sma_days: 100.0, v9_btc_band: 0.02, v3_fee_rate: 0.0005, ..Default::default() }),
    ] {
        let (r, _) = simulate_window(reg.get(k).unwrap(), Window { data: &data, from }, &p);
        println!(
            "FIXED {k} sma={} band={} btc={}/{}: return {:+.2}% trades {} win {:.1}% mdd {:.1}%",
            p.v8_sma_days, p.v8_band, p.v9_btc_sma_days, p.v9_btc_band, r.total_return, r.total_trades, r.win_rate, r.max_drawdown
        );
    }
}

fn best<'a>(pop: &'a [Individual], ok: impl Fn(&Individual) -> bool) -> Option<&'a Individual> {
    let m = |i: &Individual, k: &str| i.metrics.get(k).copied().unwrap_or(f64::NEG_INFINITY);
    pop.iter()
        .filter(|i| i.constraint_violation <= 0.0 && ok(i))
        .max_by(|a, b| m(a, "total_return").partial_cmp(&m(b, "total_return")).unwrap())
}

#[test]
#[ignore]
fn audit_oracle() {
    let c = conn();
    let reg = StrategyRegistry::new();
    let keys: Vec<String> = std::env::var("AO_STRATEGIES").unwrap_or_else(|_| "V5,V9".into()).split(',').map(|s| s.trim().to_string()).collect();
    let config = OptimizerConfig {
        population_size: env_or("AO_POP", 100),
        generations: env_or("AO_GEN", 100),
        crossover_rate: 0.9,
        mutation_rate: 0.1,
        objectives: vec!["total_return".into(), "win_rate".into()],
        min_win_rate: 0.0,
        min_trades: env_or("AO_MIN_TRADES", 6),
        min_return: 0.0,
        patience: 30,
    };
    let m = |i: &Individual, k: &str| i.metrics.get(k).copied().unwrap_or(0.0);
    println!("| 전략 | 분기 | B&H | 사후 최고 수익 (승률/거래) | 승률≥60% 중 최고 수익 (승률/거래) | 승률≥60% & 거래≥20 중 최고 |");
    println!("|---|---|---|---|---|---|");
    for k in &keys {
        let s = reg.get(k).expect("strategy");
        let (mut eq_best, mut eq_wr, mut eq_wr20, mut eq_bh) = (1.0, 1.0, 1.0, 1.0);
        let (mut n_wr, mut n_wr20, mut n) = (0, 0, 0);
        let mut t = NaiveDate::from_ymd_opt(2022, 7, 1).unwrap();
        while add_months(t, 3) <= NaiveDate::from_ymd_opt(2026, 10, 1).unwrap() {
            let (data, from) = load(&c, t, add_months(t, 3));
            let bh = data[data.len() - 1].candle.close / data[from - 1].candle.close - 1.0;
            let pop = Nsga2Optimizer::new(config.clone()).run_windows(Window { data: &data, from }, None, s, None, 0, None, None);
            let fmt = |o: Option<&Individual>| match o {
                Some(i) => format!("{:+.1}% ({:.0}%/{})", m(i, "total_return"), m(i, "win_rate"), m(i, "total_trades")),
                None => "없음".into(),
            };
            let b = best(&pop, |_| true);
            let w = best(&pop, |i| m(i, "win_rate") >= 60.0);
            let w20 = best(&pop, |i| m(i, "win_rate") >= 60.0 && m(i, "total_trades") >= 20.0);
            let r = |o: Option<&Individual>| o.map(|i| m(i, "total_return") / 100.0).unwrap_or(0.0);
            eq_best *= 1.0 + r(b);
            eq_wr *= 1.0 + r(w);
            eq_wr20 *= 1.0 + r(w20);
            eq_bh *= 1.0 + bh;
            n += 1;
            n_wr += w.is_some() as usize;
            n_wr20 += w20.is_some() as usize;
            println!("| {k} | {t} | {:+.1}% | {} | {} | {} |", bh * 100.0, fmt(b), fmt(w), fmt(w20));
            t = add_months(t, 3);
        }
        println!(
            "| **{k} 누적** | {n}분기 | {:+.0}% | **{:+.0}%** | {:+.0}% (가능 {n_wr}/{n}) | {:+.0}% (가능 {n_wr20}/{n}) |",
            (eq_bh - 1.0) * 100.0, (eq_best - 1.0) * 100.0, (eq_wr - 1.0) * 100.0, (eq_wr20 - 1.0) * 100.0
        );
    }
}
