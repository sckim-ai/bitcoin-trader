//! run 216 최고 수익 해를 숏 규모만 바꿔 돌린다. 실DB 읽기 전용.
//! `cargo test --release --test short_size_check -- --ignored --nocapture`

use bitcoin_trader_lib::core::day_psy_store::load_market_data;
use bitcoin_trader_lib::core::optimizer::set_parameter;
use bitcoin_trader_lib::models::trading::TradingParameters;
use bitcoin_trader_lib::strategies::StrategyRegistry;
use rusqlite::{Connection, OpenFlags};

#[test]
#[ignore]
fn short_size_sweep() {
    let conn = Connection::open_with_flags(bitcoin_trader_lib::db::paths::local_db_path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let data = load_market_data(&conn, "ETH", Some("2020-01-01T00:00:00Z"), Some("2026-06-02T23:59:59Z")).unwrap();
    let reg = StrategyRegistry::new();
    let s = reg.get("V15-ML").unwrap();
    println!("봉 {}개: {} ~ {}", data.len(), data[0].candle.timestamp, data.last().unwrap().candle.timestamp);

    // 최적화가 저장한 해(키 5개)를 시뮬레이션 커맨드와 같은 방식으로 적용: 시장 기본값 + 덮어쓰기
    let solution = [("v15_in", 0.4), ("v15_out", 0.2), ("v15_short", 1.0), ("v15_short_in", 0.2), ("v15_short_out", 0.8)];
    let applied = || {
        let mut p = TradingParameters::default_for_market("ETH");
        for (k, v) in solution {
            set_parameter(&mut p, k, v);
        }
        p
    };
    let p0 = applied();
    println!("해 적용 직후 실제 값: 숏 규모 {} / 이용수수료 {} / 최대 보유일 {} / 수수료 {}", p0.v15_short_size, p0.v15_borrow_fee_day, p0.v15_short_max_days, p0.v3_fee_rate);

    for (label, fee_add) in [("시뮬레이션(수수료 0.05%)", 0.0), ("최적화 평가(수수료 0.05% + 슬리피지 0.05%)", 0.0005)] {
        println!("--- {label}");
        for size in [None, Some(0.0), Some(0.1), Some(0.5), Some(0.594), Some(0.7), Some(0.8), Some(0.8372925), Some(0.85), Some(1.0)] {
            let mut p = applied();
            p.v3_fee_rate += fee_add;
            if let Some(v) = size {
                set_parameter(&mut p, "v15_short_size", v);
            }
            let r = s.run_simulation(&data, &p);
            let shorts: Vec<_> = r.trades.iter().filter(|t| t.is_short()).collect();
            let worst = shorts.iter().map(|t| t.pnl_pct).fold(0.0_f64, f64::min);
            let count = |label: &str| shorts.iter().filter(|t| t.sell_signal == label).count();
            println!(
                "  숏 규모 {:<10} 누적 {:>8.1}%  연 {:>6.1}%  MDD {:>5.1}%  거래 {} (숏 {}, 자체 청산 {}, 강제청산 {})  숏 1건 최대 손실 {:.1}%",
                size.map(|v| format!("{v}")).unwrap_or_else(|| "미지정".into()),
                r.total_return, r.annual_return, r.max_drawdown, r.total_trades, shorts.len(), count("ltv_cover"), count("liquidation"), worst * 100.0,
            );
        }
    }
}
