//! 실DB(읽기 전용) 신호로 V15-ML 롱 / 롱 + 숏을 돌려 연도별 수익을 출력한다 (Python 연구 수치와 대조용).
//! `cargo test --release --test v15_short_check -- --ignored --nocapture`

use bitcoin_trader_lib::core::day_psy_store::load_market_data;
use bitcoin_trader_lib::core::optimizer::{simulate_window, Nsga2Optimizer, Window};
use bitcoin_trader_lib::core::period_analysis::{period_report, Granularity};
use bitcoin_trader_lib::models::config::OptimizerConfig;
use bitcoin_trader_lib::models::trading::TradingParameters;
use bitcoin_trader_lib::strategies::trend_band_v8::ShortTerms;
use bitcoin_trader_lib::strategies::StrategyRegistry;
use rusqlite::{Connection, OpenFlags};

#[test]
#[ignore]
fn v15_long_short_yearly() {
    let conn = Connection::open_with_flags(bitcoin_trader_lib::db::paths::local_db_path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let data = load_market_data(&conn, "ETH", Some("2022-01-01T00:00:00Z"), None).unwrap();
    let reg = StrategyRegistry::new();
    let s = reg.get("V15-ML").unwrap();
    let base = TradingParameters { v3_fee_rate: 0.001, ..Default::default() };
    let cases: Vec<(&str, TradingParameters)> = vec![
        ("롱 0.6/0.4 (기본)", base.clone()),
        ("롱 1.0/0.8", TradingParameters { v15_in: 1.0, v15_out: 0.8, ..base.clone() }),
        ("롱 1.0/0.8 + 숏 1.0/0.8 ×0.5", TradingParameters { v15_in: 1.0, v15_out: 0.8, v15_short: 1.0, ..base.clone() }),
        ("롱 1.0/0.8 + 숏 0.8/0.6 ×0.5", TradingParameters { v15_in: 1.0, v15_out: 0.8, v15_short: 1.0, v15_short_in: 0.8, v15_short_out: 0.6, ..base.clone() }),
        ("롱 1.0/0.8 + 숏 0.6/0.4 ×0.5", TradingParameters { v15_in: 1.0, v15_out: 0.8, v15_short: 1.0, v15_short_in: 0.6, v15_short_out: 0.4, ..base.clone() }),
        ("롱 0.6/0.4 + 숏 1.0/0.8 ×0.5", TradingParameters { v15_short: 1.0, ..base.clone() }),
        ("롱 0.4/0.2 + 숏 0.2/0.2 ×0.5 (수수료 0.05%)", TradingParameters { v15_in: 0.4, v15_out: 0.2, v15_short: 1.0, v15_short_in: 0.2, v15_short_out: 0.4, v3_fee_rate: 0.0005, ..base.clone() }),
        ("숏만 1.0/0.8 ×1.0", TradingParameters { v15_in: 9.0, v15_out: 9.0, v15_short: 1.0, v15_short_size: 1.0, ..base.clone() }),
    ];
    for (name, p) in &cases {
        let r = s.run_simulation(&data, p);
        let rep = period_report(&data, &r, p.v3_fee_rate, ShortTerms::of(p), Granularity::Year);
        let years: Vec<String> = rep.rows.iter().map(|x| format!("{:+.0}", x.ret)).collect();
        let shorts = r.trades.iter().filter(|t| t.is_short()).count();
        let short_wins = r.trades.iter().filter(|t| t.is_short() && t.pnl_pct > 0.0).count();
        // 기간 분석 누적이 엔진 누적과 맞는지도 확인
        assert!((rep.summary.cum - r.total_return).abs() < 1e-6 * (1.0 + r.total_return.abs()), "{name}: {} vs {}", rep.summary.cum, r.total_return);
        // 평가 구간 재회계(워밍업 240일 뒤)도 같은 자산 곡선을 준다
        let day_of = |i: usize| data[i].candle.timestamp.format("%Y-%m-%d").to_string();
        let mut from = 240 * 24;
        while day_of(from - 1) == day_of(from) {
            from += 1;
        }
        let (w, _) = simulate_window(s, Window { data: &data, from }, p);
        // 일 단위 자산 곡선에서 같은 구간의 수익을 읽는다 (from − 1 봉이 그 날의 마지막 봉)
        let day = day_of(from - 1);
        let at = rep.equity.iter().find(|e| e.ts == day).unwrap().strategy;
        let want = (rep.equity.last().unwrap().strategy / at - 1.0) * 100.0;
        println!(
            "{name:<34} {} | 누적 {:+.0}% 연 {:+.0}% MDD -{:.0}% | 거래 {} (숏 {}, 숏 승률 {:.0}%) 승률 {:.0}% | 구간 재회계 {:+.1}% vs 곡선 {:+.1}%",
            years.join(" / "), r.total_return, r.annual_return, r.max_drawdown, r.total_trades, shorts,
            if shorts > 0 { 100.0 * short_wins as f64 / shorts as f64 } else { 0.0 }, r.win_rate, w.total_return, want,
        );
    }
}

#[test]
#[ignore]
fn v15_optimizer_with_and_without_short() {
    let conn = Connection::open_with_flags(bitcoin_trader_lib::db::paths::local_db_path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let data = load_market_data(&conn, "ETH", Some("2022-01-01T00:00:00Z"), None).unwrap();
    let reg = StrategyRegistry::new();
    let s = reg.get("V15-ML").unwrap();
    for allow_short in [false, true] {
        let cfg = OptimizerConfig {
            population_size: 60,
            generations: 15,
            objectives: vec!["total_return".into(), "max_drawdown".into(), "monthly_median".into()],
            slippage: 0.0005,
            allow_short,
            ..Default::default()
        };
        let pop = Nsga2Optimizer::new(cfg).run_windows(Window::full(&data), None, s, None, 0, None, None);
        assert!(pop.iter().all(|i| i.parameters.v15_short == if allow_short { 1.0 } else { 0.0 }), "숏 스위치가 설정대로 고정돼야 한다");
        let mut front: Vec<_> = pop.iter().filter(|i| i.rank == 0).collect();
        front.sort_by(|a, b| b.metrics["monthly_median"].partial_cmp(&a.metrics["monthly_median"]).unwrap());
        front.dedup_by(|a, b| {
            (a.parameters.v15_in, a.parameters.v15_out, a.parameters.v15_short_in, a.parameters.v15_short_out)
                == (b.parameters.v15_in, b.parameters.v15_out, b.parameters.v15_short_in, b.parameters.v15_short_out)
        });
        println!("allow_short = {allow_short}: front {}개", front.len());
        for i in front.iter().take(6) {
            let p = &i.parameters;
            println!(
                "  in {:.1} out {:.1} | short {} in {:.1} out {:.1} | 수익 {:+.0}% MDD -{:.0}% 월중앙 {:+.2}% 승률 {:.0}% 거래 {}",
                p.v15_in, p.v15_out, p.v15_short, p.v15_short_in, p.v15_short_out,
                i.metrics["total_return"], i.metrics["max_drawdown"], i.metrics["monthly_median"], i.metrics["win_rate"], i.metrics["total_trades"],
            );
        }
    }
}
