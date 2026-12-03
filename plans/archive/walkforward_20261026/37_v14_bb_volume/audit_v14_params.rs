//! V14가 고르는 시나리오 분석 — 전체 기간(2020-01 ~ 2026-10) 누적 학습 + TR·MDD·Median로 3회 최적화하고
//! ★(Monthly Median 최대) 해의 변수와 front 전체의 결합 방식 분포를 출력한다.
//! cargo test --release --features tauri-app --test audit_v14_params -- --ignored --nocapture

use bitcoin_trader_lib::core::day_psy_store::load_market_data;
use bitcoin_trader_lib::core::optimizer::{get_parameter, optimizable_ranges, Nsga2Optimizer, Window};
use bitcoin_trader_lib::models::config::OptimizerConfig;
use bitcoin_trader_lib::strategies::trend_bbvol::TrendBbVolStrategy;
use bitcoin_trader_lib::strategies::Strategy;
use rusqlite::{Connection, OpenFlags};

#[test]
#[ignore]
fn audit_v14_params() {
    let c = Connection::open_with_flags(bitcoin_trader_lib::db::paths::local_db_path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let data = load_market_data(&c, "ETH", Some("2019-05-01T00:00:00Z"), Some("2026-10-30T23:59:59Z")).unwrap();
    let from = data.iter().position(|d| d.candle.timestamp.format("%Y-%m-%d").to_string() .as_str() >= "2020-01-01").unwrap();
    let s = TrendBbVolStrategy { btc: true };
    let ranges = optimizable_ranges(&s);
    let cfg = OptimizerConfig {
        population_size: 100,
        generations: 100,
        crossover_rate: 0.9,
        mutation_rate: 0.1,
        objectives: vec!["total_return".into(), "max_drawdown".into(), "monthly_median".into()],
        min_win_rate: 0.0,
        min_trades: 6,
        min_return: 0.0,
        patience: 30,
        slippage: 0.0005,
    };
    let label = |k: &str, v: f64| -> String {
        match k {
            "v14_b_mode" | "v14_s_mode" => ["동시", "순서(A→B)", "둘 중 하나"][(v.round() as usize).min(2)].into(),
            "v14_bz_dir" => if v >= 0.5 { "돌파(z≥)".into() } else { "눌림(z≤)".into() },
            "v14_sz_exit" => if v >= 0.5 { "이탈".into() } else { "터치".into() },
            _ => format!("{v:.2}"),
        }
    };
    for rep in 0..3 {
        let pop = Nsga2Optimizer::new(cfg.clone()).run_windows(Window { data: &data, from }, None, &s, None, 0, None, None);
        let front: Vec<_> = pop.iter().filter(|i| i.rank == 0 && i.constraint_violation <= 0.0).collect();
        let m = |i: &bitcoin_trader_lib::core::optimizer::Individual, k: &str| i.metrics.get(k).copied().unwrap_or(0.0);
        let star = front.iter().max_by(|a, b| (m(a, "monthly_median"), m(a, "total_return")).partial_cmp(&(m(b, "monthly_median"), m(b, "total_return"))).unwrap()).unwrap();
        println!("\n## 반복 {} — front {}개, ★ 학습 수익 {:+.0}% · MDD {:.0}% · 승률 {:.0}% · 거래 {}", rep + 1, front.len(), m(star, "total_return"), m(star, "max_drawdown"), m(star, "win_rate"), m(star, "total_trades"));
        let line: Vec<String> = ranges.iter().filter(|r| r.name != "v3_fee_rate").map(|r| format!("{}={}", r.name.trim_start_matches("v14_"), label(&r.name, get_parameter(&star.parameters, &r.name)))).collect();
        println!("★ {}", line.join(", "));
        for k in ["v14_b_mode", "v14_bz_dir", "v14_s_mode", "v14_sz_exit"] {
            let mut cnt = std::collections::BTreeMap::<String, usize>::new();
            for i in &front {
                *cnt.entry(label(k, get_parameter(&i.parameters, k))).or_default() += 1;
            }
            println!("  front {k}: {cnt:?}");
        }
    }
}
