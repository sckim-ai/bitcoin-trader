//! V5 설계변수 진단 — 어떤 변수가 무의미하거나(결과에 영향 없음) 과적합만 만드는지(학습에서만 이득).
//!
//! 운용 시점 t(2022-07 ~ 분기)마다 IS = [t−30개월, t−6개월), OOS = [t−6개월, t), 운용 = [t, t+3개월).
//! 권장 프로토콜(TR + OOS, balanced)로 최적화한 해 θ*에서 변수 하나만 범위 전체 6개 값으로 바꿔
//!   * IS 이득   = θ* 대비 학습 로그수익 손실 평균 (≈0 이면 그 변수는 결과를 안 바꿈 = 무의미)
//!   * 운용 이득 = θ* 대비 운용 로그수익 손실 평균 (≤0 이면 최적화한 값이 다음 3개월에 도움 안 됨 = 과적합)
//!   * 일관성   = 최적값 위치(범위 0~1)의 반복 간 차이 (무작위면 약 0.33)
//! 임계값 그룹(lo/hi/pow)은 "RSI 적응 제거(lo=hi=RSI 50 값)", "곡선 제거(pow=1)"도 같은 방식으로 본다.
//!
//! cargo test --release --features tauri-app --test v5_param_study -- --ignored --nocapture
//! PS_REPEATS(2) PS_POP(100) PS_GEN(100) PS_STRATEGY(V5) PS_OUT(target/walkforward/v5_param_study.md)

use bitcoin_trader_lib::core::day_psy_store::load_market_data;
use bitcoin_trader_lib::core::optimizer::{get_parameter, optimizable_ranges, set_parameter, simulate_window, Individual, Nsga2Optimizer, Window};
use bitcoin_trader_lib::models::config::{OptimizerConfig, ParameterRange};
use bitcoin_trader_lib::models::market::MarketData;
use bitcoin_trader_lib::models::trading::TradingParameters;
use bitcoin_trader_lib::strategies::{Strategy, StrategyRegistry};
use chrono::{Datelike, Duration, NaiveDate, TimeZone, Utc};
use rayon::prelude::*;
use rusqlite::{Connection, OpenFlags};
use std::fmt::Write as _;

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

fn log_ret(s: &dyn Strategy, data: &[MarketData], from: usize, p: &TradingParameters) -> f64 {
    let (r, _) = simulate_window(s, Window { data, from }, p);
    (1.0 + r.total_return / 100.0).max(1e-6).ln()
}

fn select(pop: &[Individual]) -> &Individual {
    let m = |i: &Individual, k: &str| i.metrics.get(k).copied().unwrap_or(f64::NEG_INFINITY);
    pop.iter()
        .filter(|i| i.rank == 0 && i.constraint_violation <= 0.0)
        .max_by(|a, b| (m(a, "oos_min_monthly"), m(a, "total_return")).partial_cmp(&(m(b, "oos_min_monthly"), m(b, "total_return"))).unwrap())
        .unwrap_or_else(|| pop.iter().min_by(|a, b| a.constraint_violation.partial_cmp(&b.constraint_violation).unwrap()).unwrap())
}

/// 변형 하나: 이름, θ*를 바꾸는 함수들(값 6개 또는 1개)
type Variant = (String, Vec<TradingParameters>);

fn variants(best: &TradingParameters, ranges: &[ParameterRange]) -> Vec<Variant> {
    let mut out = Vec::new();
    for r in ranges {
        let vals = (0..6)
            .map(|k| {
                let mut p = best.clone();
                set_parameter(&mut p, &r.name, r.min + (r.max - r.min) * (k as f64 + 0.5) / 6.0);
                p
            })
            .collect();
        out.push((r.name.clone(), vals));
    }
    // 그룹: *_lo / *_hi / *_pow
    for r in ranges.iter().filter(|r| r.name.ends_with("_lo")) {
        let g = &r.name[..r.name.len() - 3];
        let (lo, hi, pw) = (get_parameter(best, &format!("{g}_lo")), get_parameter(best, &format!("{g}_hi")), get_parameter(best, &format!("{g}_pow")));
        let mid = lo + (hi - lo) * 0.5_f64.powf(if pw > 0.0 { pw } else { 1.0 });
        let mut flat = best.clone();
        set_parameter(&mut flat, &format!("{g}_lo"), mid);
        set_parameter(&mut flat, &format!("{g}_hi"), mid);
        out.push((format!("[그룹] {g} RSI 적응 제거"), vec![flat]));
        let mut lin = best.clone();
        set_parameter(&mut lin, &format!("{g}_pow"), 1.0);
        out.push((format!("[그룹] {g} pow=1"), vec![lin]));
    }
    // 전체: 모든 그룹 RSI 적응 제거 / 모든 pow=1
    let mut all_flat = best.clone();
    let mut all_lin = best.clone();
    for r in ranges.iter().filter(|r| r.name.ends_with("_lo")) {
        let g = &r.name[..r.name.len() - 3];
        let (lo, hi, pw) = (get_parameter(best, &format!("{g}_lo")), get_parameter(best, &format!("{g}_hi")), get_parameter(best, &format!("{g}_pow")));
        let mid = lo + (hi - lo) * 0.5_f64.powf(if pw > 0.0 { pw } else { 1.0 });
        set_parameter(&mut all_flat, &format!("{g}_lo"), mid);
        set_parameter(&mut all_flat, &format!("{g}_hi"), mid);
        set_parameter(&mut all_lin, &format!("{g}_pow"), 1.0);
    }
    out.push(("[전체] 모든 RSI 적응 제거".into(), vec![all_flat]));
    out.push(("[전체] 모든 pow=1".into(), vec![all_lin]));
    out
}

#[test]
#[ignore]
fn v5_param_study() {
    let registry = StrategyRegistry::new();
    let key = std::env::var("PS_STRATEGY").unwrap_or_else(|_| "V5".into());
    let s = registry.get(&key).expect("strategy");
    let ranges = optimizable_ranges(s);
    let repeats: usize = env_or("PS_REPEATS", 2);
    let config = OptimizerConfig {
        population_size: env_or("PS_POP", 100),
        generations: env_or("PS_GEN", 100),
        crossover_rate: 0.9,
        mutation_rate: 0.1,
        objectives: vec!["total_return".into(), "oos_return".into()],
        min_win_rate: 0.0,
        min_trades: 40,
        min_return: 0.0,
        patience: 30,
    };
    let conn = Connection::open_with_flags(bitcoin_trader_lib::db::paths::local_db_path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();

    // (변형 이름) → 표본들: (IS 이득, 운용 이득)
    let mut gains: Vec<(String, Vec<(f64, f64)>)> = Vec::new();
    // 변수별 최적값 위치 (fold, repeat)
    let mut pos: Vec<Vec<Vec<f64>>> = vec![Vec::new(); ranges.len()];
    let mut t = NaiveDate::from_ymd_opt(2022, 7, 1).unwrap();
    while add_months(t, 3) <= NaiveDate::from_ymd_opt(2026, 10, 1).unwrap() {
        let is = load(&conn, add_months(t, -30), add_months(t, -6));
        let oos = load(&conn, add_months(t, -6), t);
        let test = load(&conn, t, add_months(t, 3));
        let mut fold_pos = vec![Vec::new(); ranges.len()];
        for _ in 0..repeats {
            let pop = Nsga2Optimizer::new(config.clone()).run_windows(
                Window { data: &is.0, from: is.1 },
                Some(Window { data: &oos.0, from: oos.1 }),
                s, None, 0, None, None,
            );
            let best = select(&pop).parameters.clone();
            for (j, r) in ranges.iter().enumerate() {
                fold_pos[j].push(((get_parameter(&best, &r.name) - r.min) / (r.max - r.min)).clamp(0.0, 1.0));
            }
            let base = (log_ret(s, &is.0, is.1, &best), log_ret(s, &test.0, test.1, &best));
            let vs = variants(&best, &ranges);
            let res: Vec<(String, f64, f64)> = vs
                .par_iter()
                .map(|(name, ps)| {
                    let n = ps.len() as f64;
                    let g_is = ps.iter().map(|p| base.0 - log_ret(s, &is.0, is.1, p)).sum::<f64>() / n;
                    let g_te = ps.iter().map(|p| base.1 - log_ret(s, &test.0, test.1, p)).sum::<f64>() / n;
                    (name.clone(), g_is, g_te)
                })
                .collect();
            for (name, a, b) in res {
                match gains.iter_mut().find(|(k, _)| *k == name) {
                    Some((_, v)) => v.push((a, b)),
                    None => gains.push((name, vec![(a, b)])),
                }
            }
        }
        for j in 0..ranges.len() {
            pos[j].push(fold_pos[j].clone());
        }
        println!("{t} done");
        t = add_months(t, 3);
    }

    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let tstat = |v: &[f64]| {
        let m = mean(v);
        let sd = (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (v.len().max(2) - 1) as f64).sqrt();
        if sd > 0.0 { m / (sd / (v.len() as f64).sqrt()) } else { 0.0 }
    };
    let mut rep = String::new();
    let _ = writeln!(rep, "# {key} 설계변수 진단 (운용 2022-07 ~ 2026-09, 17 fold × {repeats}회)\n");
    let _ = writeln!(rep, "이득 = θ*(최적화 값) 대비 다른 값을 썼을 때 로그수익이 얼마나 낮아지나(%p 근사). IS 이득 ≈ 0 → 무의미, 운용 이득 ≤ 0 → 과적합.\n");
    let _ = writeln!(rep, "| 변형 | IS 이득 | 운용 이득 (3개월) | 운용 t | 반복 간 위치 차이 |");
    let _ = writeln!(rep, "|---|---|---|---|---|");
    let mut rows: Vec<(String, f64, f64, f64, String)> = gains
        .iter()
        .map(|(name, v)| {
            let a: Vec<f64> = v.iter().map(|x| x.0).collect();
            let b: Vec<f64> = v.iter().map(|x| x.1).collect();
            let consistency = ranges
                .iter()
                .position(|r| r.name == *name)
                .map(|j| {
                    let d: Vec<f64> = pos[j].iter().filter(|f| f.len() >= 2).map(|f| (f[0] - f[1]).abs()).collect();
                    format!("{:.2}", mean(&d))
                })
                .unwrap_or_default();
            (name.clone(), mean(&a) * 100.0, mean(&b) * 100.0, tstat(&b), consistency)
        })
        .collect();
    rows.sort_by(|x, y| y.2.partial_cmp(&x.2).unwrap());
    for (name, a, b, t, c) in rows {
        let _ = writeln!(rep, "| {name} | {a:+.1} | {b:+.2} | {t:+.2} | {c} |");
    }
    let out = std::env::var("PS_OUT").unwrap_or_else(|_| "target/walkforward/v5_param_study.md".into());
    std::fs::create_dir_all(std::path::Path::new(&out).parent().unwrap()).ok();
    std::fs::write(&out, &rep).unwrap();
    println!("{rep}");
}
