//! 워크포워드 벤치마크 — 전략 버전을 같은 조건으로 공정하게 비교한다.
//!
//! fold마다: 학습 구간(기본 12개월)으로 NSGA-II 최적화 → **학습 데이터만 보고** 고정 규칙으로
//! 해 1개 선택 → 바로 다음 테스트 구간(기본 3개월)에서 평가. 테스트 구간은 최적화·선택
//! 어디에도 쓰이지 않으므로 이어 붙인 테스트 성과가 진짜 out-of-sample 성과다.
//!
//! 실DB를 **읽기 전용**으로 연다. 수 분~수십 분 걸리므로 `#[ignore]`:
//! ```text
//! cargo test --release --features tauri-app --test walkforward_benchmark -- --ignored --nocapture
//! ```
//! 환경변수: WF_START(2020-01-01) WF_END(2026-10-01) WF_TRAIN_MONTHS(12) WF_TEST_MONTHS(3)
//! WF_POP(200) WF_GEN(150) WF_PATIENCE(30) WF_MIN_TRADES(20) WF_SLIPPAGE(0.0005)
//! WF_STRATEGIES(쉼표 목록, 기본 전체) WF_OUT(보고서 경로, 기본 target/walkforward/report.md)
//! WF_REPEATS(3) — 같은 fold를 다른 난수로 반복 최적화해 NSGA-II 무작위성의 영향을 평균/범위로 보인다.
//! WF_BASELINE(V5) — fold별 짝비교(t값)의 기준 전략.
//! WF_SET(versions|ablation|all) — versions: 등록 전략 + V5.1 변형, ablation: V5에 부품 하나씩.
//! WF_SELECT(p25|return|robust) — 학습 front에서 해를 고르는 규칙 (아래 `select` 참고).
//! WF_WARMUP_DAYS(240) — 테스트 구간 앞에 붙이는 지표 워밍업 (SMA 200일 추세 전략도 테스트 시작부터 신호가 나도록).
//!
//! ### 검증 프로토콜 (운용 시작일 t 기준, 과거 → 현재)
//! `[IS: WF_TRAIN_MONTHS][OOS: WF_OOS_MONTHS][검증: WF_VAL_MONTHS] → t → [운용: WF_TEST_MONTHS]`
//! * OOS > 0이면 OOS 구간이 최적화 목적함수(`oos_*`)로 들어간다 (WF_OBJECTIVES로 지정).
//! * 검증 > 0이면 선택된 해를 검증 구간에서 평가하고, WF_GATE=cash면 검증 수익 ≤ 0일 때 그 운용
//!   기간은 현금(0%)으로 둔다. 검증 구간은 최적화·선택 어디에도 쓰이지 않는다.
//! * 운용 기간 = 재설정 주기 (3이면 3개월마다 재최적화).
//! WF_OBJECTIVES(total_return,monthly_p25) WF_OOS_MONTHS(0) WF_VAL_MONTHS(0) WF_GATE(none|cash)
//! WF_DEPLOY_START(기본: WF_START + IS + OOS + 검증) — 프로토콜끼리 같은 운용 구간을 비교할 때 지정.
//! WF_MIN_TRADES_TREND(4) / WF_MIN_TRADES_COMBO(10) — V8 / V5+8의 12개월 최소 거래 수.
//! WF_MIN_WIN_RATE(0) — 최소 승률 제약(%). IS·OOS 양쪽에 적용.
//! WF_SELECT에 `oos`(OOS 수익 최대), `balanced`(IS·OOS 월환산 중 약한 쪽 최대) 추가.
//! `wr_match` — |IS 승률 − OOS 승률| ≤ WF_WR_TOL(%p, 기본 10)인 해 중 IS·OOS 월환산 수익 평균 최대.
//! WF_SET=v8 — V5, V8(기울기 없음), V8+Slope, V5+8 Gate/Union (+ V5|V8 50/50 분산 합성 행).
//! WF_SET=v8x — V8 + 확장 하나씩(Fine/SplitBand/Check/Confirm/EMA/Stops/Cooldown) + V8+Slope.
//! WF_SET=v9 — V8, V9(V8 + BTC 추세 필터).
//! WF_TEST_DAYS(0) — >0이면 운용·재설정 주기를 일 단위로(7 = 매주). 0이면 WF_TEST_MONTHS.
//! WF_OPT_WARMUP(1) — 1이면 IS·OOS에도 WF_WARMUP_DAYS 지표 워밍업을 붙여 최적화(앱과 동일). 0이면 이전 방식.
//! WF_ANCHOR(날짜) — IS 시작을 고정하고 데이터를 늘려 간다(확장 윈도우). 최소 거래는 fold별 IS 개월에 비례.
//! WF_SELECT에 `median`(Monthly Median 최대), `random`(front에서 무작위) 추가.
//! WF_WR_FLOOR(%, 기본 0) — `wr_match`에서 IS·OOS 승률이 모두 이 값 이상인 해만 (없으면 하한 무시).
//!
//! 기본 경로는 앱과 같은 `core::walkforward::run_repeat`로 돌린다(운용 비용 = 0.0005 + WF_SLIPPAGE).
//! 검증 구간(WF_VAL_MONTHS)·일 단위 주기(WF_TEST_DAYS)·WF_OPT_WARMUP=0·WF_OPT_SLIPPAGE≠WF_SLIPPAGE는
//! 하니스 전용 실험이라 자체 루프로 돌린다(운용 비용 = 파라미터 수수료 + WF_SLIPPAGE).

use bitcoin_trader_lib::core::day_psy_store::load_market_data;
use bitcoin_trader_lib::core::optimizer::{Nsga2Optimizer, Window};
use bitcoin_trader_lib::core::walkforward::{
    add_months, build_folds, chain_boundary_costs, evaluate_test, load_fold_data, run_repeat, select, Fold, FoldOutcome,
    SelectRule, TestResult, WalkforwardConfig,
};
use bitcoin_trader_lib::models::config::OptimizerConfig;
use bitcoin_trader_lib::models::market::MarketData;
use bitcoin_trader_lib::strategies::enhanced_adaptive::{EnhancedAdaptiveVariant, V5Opts};
use bitcoin_trader_lib::strategies::enhanced_adaptive_v51::EnhancedAdaptiveV51Strategy;
use bitcoin_trader_lib::strategies::combined_v58::{CombineMode, CombinedV58Strategy};
use bitcoin_trader_lib::strategies::trend_band_v8::{TrendBandV8Strategy, V8Ext};
use bitcoin_trader_lib::strategies::trend_btc_v9::TrendBtcV9Strategy;
use bitcoin_trader_lib::strategies::{Strategy, StrategyRegistry};
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};
use std::fmt::Write as _;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

fn env_or<T: std::str::FromStr>(key: &str, default: T) -> T {
    std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn utc(d: NaiveDate) -> DateTime<Utc> {
    Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
}

fn ts(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn load(conn: &Connection, since: DateTime<Utc>, until_excl: DateTime<Utc>) -> Vec<MarketData> {
    let until = until_excl - Duration::seconds(1);
    load_market_data(conn, "ETH", Some(&ts(since)), Some(&ts(until))).expect("load market data")
}

struct FoldRow {
    /// 검증 게이트에 걸려 이 운용 기간을 현금으로 보냈는가
    gated: bool,
    is_return: f64,
    is_p25: f64,
    is_trades: f64,
    test: TestResult,
    bh: f64,
}

#[test]
#[ignore]
fn walkforward_benchmark() {
    let start: NaiveDate = env_or("WF_START", NaiveDate::from_ymd_opt(2020, 1, 1).unwrap());
    let end: NaiveDate = env_or("WF_END", NaiveDate::from_ymd_opt(2026, 10, 1).unwrap());
    let train_m: i32 = env_or("WF_TRAIN_MONTHS", 12);
    let anchor: Option<NaiveDate> = std::env::var("WF_ANCHOR").ok().and_then(|v| v.parse().ok());
    let test_m: i32 = env_or("WF_TEST_MONTHS", 3);
    let slippage: f64 = env_or("WF_SLIPPAGE", 0.0005);
    let config = OptimizerConfig {
        population_size: env_or("WF_POP", 200),
        generations: env_or("WF_GEN", 150),
        crossover_rate: 0.9,
        mutation_rate: 0.1,
        objectives: std::env::var("WF_OBJECTIVES")
            .unwrap_or_else(|_| "total_return,monthly_p25".into())
            .split(',')
            .map(|x| x.trim().to_string())
            .collect(),
        min_win_rate: env_or("WF_MIN_WIN_RATE", 0.0),
        min_trades: env_or("WF_MIN_TRADES", 20),
        min_return: 0.0,
        patience: env_or("WF_PATIENCE", 30),
        allow_short: false,
        short_size: 0.5,
        // 최적화도 평가와 같은 비용을 보게 한다 (WF_OPT_SLIPPAGE로 따로 지정 가능)
        slippage: env_or("WF_OPT_SLIPPAGE", slippage),
    };
    let warmup_days: i64 = env_or("WF_WARMUP_DAYS", 240);
    let warmup = Duration::days(warmup_days);
    let opt_warmup = env_or("WF_OPT_WARMUP", 1) == 1;
    let repeats: usize = env_or("WF_REPEATS", 3);
    let select_rule = std::env::var("WF_SELECT").unwrap_or_else(|_| "p25".into());
    let rule = match select_rule.parse::<SelectRule>().expect("WF_SELECT") {
        SelectRule::WrMatch { .. } => SelectRule::WrMatch { tol: env_or("WF_WR_TOL", 10.0), floor: env_or("WF_WR_FLOOR", 0.0) },
        r => r,
    };
    let oos_m: i32 = env_or("WF_OOS_MONTHS", 0);
    let val_m: i32 = env_or("WF_VAL_MONTHS", 0);
    let gate = std::env::var("WF_GATE").unwrap_or_else(|_| "none".into());
    let deploy_start: NaiveDate = env_or("WF_DEPLOY_START", add_months(start, train_m + oos_m + val_m));
    let test_days: i64 = env_or("WF_TEST_DAYS", 0);

    let registry = StrategyRegistry::new();
    let v8_slope = TrendBandV8Strategy { with_slope: true, ext: V8Ext::default() };
    // V8 확장 일괄 검증 (WF_SET=v8x) — 확장 하나씩
    let v8x = [
        ("V8+Fine", V8Ext { fine: true, ..Default::default() }),
        ("V8+SplitBand", V8Ext { split_band: true, ..Default::default() }),
        ("V8+Check", V8Ext { check: true, ..Default::default() }),
        ("V8+Confirm", V8Ext { confirm: true, ..Default::default() }),
        ("V8+EMA", V8Ext { ema: true, ..Default::default() }),
        ("V8+Stops", V8Ext { stops: true, ..Default::default() }),
        ("V8+Cooldown", V8Ext { cooldown: true, ..Default::default() }),
    ]
    .map(|(n, e)| (n, TrendBandV8Strategy::with_ext(e)));
    let v58_gate = CombinedV58Strategy { mode: CombineMode::Gate };
    let v58_union = CombinedV58Strategy { mode: CombineMode::Union };
    let v51 = EnhancedAdaptiveV51Strategy::V51_OPTS;
    let v5_reg = |p: usize| V5Opts { regime_period: p, ..V5Opts::default() };
    let v51_variants = [
        EnhancedAdaptiveV51Strategy::variant("V5.1+ATR", V5Opts { atr_exits: true, ..v51 }),
        EnhancedAdaptiveV51Strategy::variant("V5.1+Regime", V5Opts { regime_period: 336, ..v51 }),
        EnhancedAdaptiveV51Strategy::variant("V5.1+ATR+Regime", V5Opts { atr_exits: true, regime_period: 336, ..v51 }),
    ];
    // V5에 부품 하나씩 — V5.1의 어떤 변경이 성과를 바꿨는지 분리한다.
    let v5_variants = [
        EnhancedAdaptiveVariant::new("V5+UrgentFix", V5Opts { fix_urgent_set_volume: true, ..V5Opts::default() }),
        EnhancedAdaptiveVariant::new("V5+EarlyExit", V5Opts { early_exits: true, ..V5Opts::default() }),
        EnhancedAdaptiveVariant::new("V5+Regime168", v5_reg(168)),
        EnhancedAdaptiveVariant::new("V5+Regime336", v5_reg(336)),
        EnhancedAdaptiveVariant::new("V5+Regime720", v5_reg(720)),
    ];
    let v51_ablation = [EnhancedAdaptiveV51Strategy::variant("V5.1-EarlyExit", V5Opts { early_exits: false, ..v51 })];
    let set = std::env::var("WF_SET").unwrap_or_else(|_| "versions".into());
    let mut candidates: Vec<(&str, &dyn Strategy)> = Vec::new();
    if set == "versions" || set == "all" {
        for k in ["V3", "V3.1", "V5", "V5.1", "V6", "V8"] {
            candidates.push((k, registry.get(k).expect("registered")));
        }
        candidates.push(("V8+Slope", &v8_slope));
        for v in &v51_variants {
            candidates.push((v.name(), v));
        }
    }
    if set == "v8" {
        for k in ["V5", "V8"] {
            candidates.push((k, registry.get(k).expect("registered")));
        }
        candidates.push(("V8+Slope", &v8_slope));
    }
    let v9_fixed = TrendBtcV9Strategy::fixed(100.0, 0.02);
    let v8_max100 = TrendBandV8Strategy::with_ext(V8Ext { sma_max_days: 100.0, ..Default::default() });
    let v9_max100 = TrendBtcV9Strategy { sma_max_days: 100.0, ..TrendBtcV9Strategy::optimized() };
    if set == "v9" {
        for k in ["V8", "V9"] {
            candidates.push((k, registry.get(k).expect("registered")));
        }
        candidates.push(("V9-Fixed", &v9_fixed));
        candidates.push(("V8-Max100", &v8_max100));
        candidates.push(("V9-Max100", &v9_max100));
    }
    if set == "v8x" {
        candidates.push(("V8", registry.get("V8").expect("registered")));
        for (n, s) in &v8x {
            candidates.push((n, s));
        }
        candidates.push(("V8+Slope", &v8_slope));
    }
    if set == "v8" || set == "all" {
        candidates.push(("V5+8 Gate", &v58_gate));
        candidates.push(("V5+8 Union", &v58_union));
    }
    if set == "ablation" || set == "all" {
        if set == "ablation" {
            for k in ["V5", "V5.1"] {
                candidates.push((k, registry.get(k).expect("registered")));
            }
        }
        for v in &v5_variants {
            candidates.push((v.name(), v));
        }
        for v in &v51_ablation {
            candidates.push((v.name(), v));
        }
    }
    if let Ok(filter) = std::env::var("WF_STRATEGIES") {
        let keep: Vec<&str> = filter.split(',').map(str::trim).collect();
        candidates.retain(|(k, _)| keep.contains(k));
    }

    let db = bitcoin_trader_lib::db::paths::local_db_path();
    let conn = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open DB read-only");

    let wf = WalkforwardConfig {
        strategies: candidates.iter().map(|(k, _)| k.to_string()).collect(),
        market: "ETH".into(),
        deploy_start,
        end,
        train_months: train_m,
        anchor,
        // 검증 구간은 하니스 전용 — OOS 뒤에 붙여 fold를 만들고 아래에서 OOS/검증으로 나눈다
        oos_months: oos_m + val_m,
        test_months: test_m,
        repeats,
        optimizer: config.clone(),
        min_trades_per_year: config.min_trades,
        select: rule,
        slippage,
        warmup_days,
    };
    // fold 경계: 운용 시작 t가 deploy_start부터 test_m 간격, 운용 끝 ≤ end.
    let folds: Vec<Fold> = if test_days > 0 {
        // 일 단위 운용 주기 (하니스 전용 — 라이브러리 fold는 월 단위)
        let mut v = Vec::new();
        let mut t = deploy_start;
        while t + Duration::days(test_days) <= end {
            let o = add_months(add_months(t, -val_m), -oos_m);
            let next = t + Duration::days(test_days);
            v.push(Fold { is_start: anchor.unwrap_or(add_months(o, -train_m)), oos_start: o, test_start: t, test_end: next });
            t = next;
        }
        assert!(v[0].is_start >= start, "IS 시작 {}이 데이터 시작 {start}보다 이르다", v[0].is_start);
        v
    } else {
        build_folds(&wf, start).expect("fold 구성")
    };
    println!("walk-forward: {} folds × {} strategies × {} repeats, cfg pop={} gen={} patience={} min_trades={} slippage={}",
        folds.len(), candidates.len(), repeats, config.population_size, config.generations,
        config.patience, config.min_trades, slippage);

    // fold 데이터는 전략 간에 공유 — 한 번만 로드.
    let mut fold_data = load_fold_data(&conn, "ETH", &folds, warmup_days).expect("fold 데이터 로드");
    // 하니스 전용 보정: 검증 구간이 있으면 OOS를 [OOS 시작, 검증 시작)으로 다시 자르고 검증+워밍업을 따로 로드,
    // WF_OPT_WARMUP=0이면 IS·OOS를 워밍업 없이 다시 로드.
    let with_warmup = |from: NaiveDate, to: NaiveDate| {
        let d = load(&conn, utc(from) - warmup, utc(to));
        let idx = d.iter().position(|x| x.candle.timestamp >= utc(from)).unwrap_or(d.len());
        (d, idx)
    };
    let opt = |a: NaiveDate, b: NaiveDate| if opt_warmup { with_warmup(a, b) } else { (load(&conn, utc(a), utc(b)), 0) };
    let vals: Vec<Option<(Vec<MarketData>, usize)>> = folds
        .iter()
        .zip(fold_data.iter_mut())
        .map(|(f, fd)| {
            let v = add_months(f.test_start, -val_m);
            if val_m > 0 || !opt_warmup {
                fd.train = opt(f.is_start, f.oos_start);
                fd.oos = (oos_m > 0).then(|| opt(f.oos_start, v));
            }
            (val_m > 0).then(|| with_warmup(v, f.test_start))
        })
        .collect();

    let mut report = String::new();
    // summary[strategy] = (key, repeat별 fold 행)
    let mut summary: Vec<(String, Vec<Vec<FoldRow>>)> = Vec::new();
    // 기본 경로는 앱과 같은 `run_repeat`. 아래 실험 설정이 하나라도 있으면 하니스 전용 루프를 쓴다.
    let harness_only = val_m > 0 || test_days > 0 || !opt_warmup || config.slippage != slippage;
    let no_cancel = Arc::new(AtomicBool::new(false));
    let to_row = |gated: bool, o: FoldOutcome| FoldRow {
        gated,
        is_return: o.is_return,
        is_p25: o.is_p25,
        is_trades: o.is_trades,
        test: o.test,
        bh: o.bh,
    };
    for (key, strategy) in &candidates {
        let t0 = Instant::now();
        let mut runs: Vec<Vec<FoldRow>> = Vec::new();
        // 12개월 기준 최소 거래 수 — 추세(V8)·복합(V5+8)은 본래 거래가 적다. 학습 길이에 비례.
        let base_trades = if key.starts_with("V8") || key.starts_with("V9") {
            env_or("WF_MIN_TRADES_TREND", 4)
        } else if key.starts_with("V5+8") {
            env_or("WF_MIN_TRADES_COMBO", 10)
        } else {
            config.min_trades
        };
        let key_cfg = WalkforwardConfig { min_trades_per_year: base_trades, ..wf.clone() };
        for _ in 0..repeats {
        if !harness_only {
            let outs = run_repeat(*strategy, &folds, &fold_data, &key_cfg, &no_cancel, &mut |_| {}).expect("취소 없음");
            runs.push(outs.into_iter().map(|o| to_row(false, o)).collect());
            continue;
        }
        // 하니스 전용 실험 루프: 검증 게이트·일 단위 주기·워밍업 끄기·최적화 슬리피지 별도 지정
        let mut outs: Vec<FoldOutcome> = Vec::new();
        let mut gated_rows = Vec::new();
        for fi in 0..folds.len() {
            let fd = &fold_data[fi];
            let mut cfg = config.clone();
            // fold별 실제 IS 길이(확장 윈도우면 fold마다 다르다)
            let fold_train_m = folds[fi].is_months();
            cfg.min_trades = (base_trades as f64 * fold_train_m as f64 / 12.0).round() as usize;
            let pop = Nsga2Optimizer::new(cfg).run_windows(
                Window { data: &fd.train.0, from: fd.train.1 },
                fd.oos.as_ref().map(|(d, f)| Window { data: d, from: *f }),
                *strategy, None, 0, None, None,
            );
            let best = select(&pop, &rule, *strategy, &fd.train.0, (fold_train_m as f64, oos_m as f64));
            let fee = best.parameters.v3_fee_rate.max(best.parameters.v31_fee_rate);
            // 검증 게이트: 검증 구간 수익이 0 이하면 이번 운용 기간은 현금
            let gated = gate == "cash"
                && vals[fi].as_ref().is_some_and(|(vd, vi)| {
                    evaluate_test(*strategy, &best.parameters, vd, *vi, fee + slippage).ret <= 0.0
                });
            let test_res = if gated {
                TestResult { ret: 0.0, trades: 0, wins: 0, max_dd: 0.0, start_hold: false, end_hold: false }
            } else {
                evaluate_test(*strategy, &best.parameters, &fd.test, fd.test_idx, fee + slippage)
            };
            let metric = |k: &str| best.metrics.get(k).copied().unwrap_or(0.0);
            outs.push(FoldOutcome {
                test: test_res,
                bh: fd.bh,
                is_return: metric("total_return"),
                is_p25: metric("monthly_p25"),
                is_trades: metric("total_trades"),
                params: Default::default(),
            });
            gated_rows.push(gated);
        }
        chain_boundary_costs(&mut outs, 0.0005 + slippage);
        runs.push(outs.into_iter().zip(gated_rows).map(|(o, g)| to_row(g, o)).collect());
        }
        println!("  {key}: {:.0}s", t0.elapsed().as_secs_f64());
        summary.push((key.to_string(), runs));
    }

    // V5|V8 50/50 분산 — 자금을 반씩 나눠 두 전략을 따로 운용(운용 기간마다 리밸런싱)한 합성 행
    let find = |k: &str| summary.iter().position(|(n, _)| n == k);
    if let (Some(a), Some(b)) = (find("V5"), find("V8")) {
        let runs: Vec<Vec<FoldRow>> = (0..summary[a].1.len().min(summary[b].1.len()))
            .map(|r| {
                (0..folds.len())
                    .map(|fi| {
                        let (x, y) = (&summary[a].1[r][fi], &summary[b].1[r][fi]);
                        FoldRow {
                            gated: x.gated && y.gated,
                            is_return: 0.0,
                            is_p25: 0.0,
                            is_trades: 0.0,
                            test: TestResult {
                                ret: 0.5 * (x.test.ret + y.test.ret),
                                trades: x.test.trades + y.test.trades,
                                wins: x.test.wins + y.test.wins,
                                max_dd: x.test.max_dd.max(y.test.max_dd),
                                start_hold: false,
                                end_hold: false,
                            },
                            bh: x.bh,
                        }
                    })
                    .collect()
            })
            .collect();
        summary.push(("V5|V8 50/50".into(), runs));
    }

    // ── 보고서 ──
    let months_total = if test_days > 0 { folds.len() as f64 * test_days as f64 / 30.44 } else { folds.len() as f64 * test_m as f64 };
    let _ = writeln!(report, "# Walk-forward benchmark\n");
    let deploy_label = if test_days > 0 { format!("{test_days}일") } else { format!("{test_m}개월") };
    if let Some(a) = anchor {
        let _ = writeln!(report, "- **확장 윈도우**: IS 시작 {a} 고정 (fold마다 IS가 길어짐, 아래 IS 개월 수는 무시)");
    }
    let _ = writeln!(report, "- 프로토콜: IS {train_m}개월 + OOS {oos_m}개월 + 검증 {val_m}개월 (게이트 `{gate}`) → 운용·재설정 {deploy_label}");
    let _ = writeln!(report, "- 운용 구간: {} ~ {} ({} folds) · 최적화 구간 워밍업 {}", folds[0].test_start, end, folds.len(), if opt_warmup { "있음" } else { "없음(이전 방식)" });
    let _ = writeln!(report, "- 최적화: pop {} · gen {} (early stop {}) · 목적함수 {} · min_trades {} (V8 {}, V5+8 {})",
        config.population_size, config.generations, config.patience, config.objectives.join(" + "), config.min_trades,
        env_or("WF_MIN_TRADES_TREND", 4), env_or("WF_MIN_TRADES_COMBO", 10));
    let _ = writeln!(report, "- 해 선택 규칙: `{select_rule}` (학습 데이터만 사용, 테스트 데이터 미사용)");
    let _ = writeln!(report, "- 테스트 비용: 수수료 + 슬리피지 {:.2}% (편도)\n", slippage * 100.0);
    let bh_total: f64 = fold_data.iter().map(|f| 1.0 + f.bh).product::<f64>() - 1.0;
    let _ = writeln!(report, "- 반복: fold마다 {repeats}회 독립 최적화 — 표의 값은 반복 평균, OOS 누적은 [최소 ~ 최대]\n");
    let _ = writeln!(report, "| 전략 | OOS 누적 (평균) | [최소 ~ 최대] | 월환산 | B&H 대비 | 양수 fold | B&H 초과 fold | 중앙 fold | 최악 fold | 거래/회 | 승률 | 최악 fold MDD | 게이트 현금 |");
    let _ = writeln!(report, "|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let nf = folds.len();
    for (key, runs) in &summary {
        let totals: Vec<f64> =
            runs.iter().map(|rows| rows.iter().map(|r| 1.0 + r.test.ret).product::<f64>() - 1.0).collect();
        let total = mean(&totals);
        let lo = totals.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = totals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let monthly = ((1.0 + total).max(1e-9).powf(1.0 / months_total) - 1.0) * 100.0;
        let pos = mean(&runs.iter().map(|rows| rows.iter().filter(|r| r.test.ret > 0.0).count() as f64).collect::<Vec<_>>());
        let beat = mean(&runs.iter().map(|rows| rows.iter().filter(|r| r.test.ret > r.bh).count() as f64).collect::<Vec<_>>());
        // fold별 반복 평균 수익률의 중앙값·최악값
        let mut fold_mean: Vec<f64> = (0..nf).map(|fi| mean(&runs.iter().map(|rows| rows[fi].test.ret).collect::<Vec<_>>())).collect();
        fold_mean.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let trades: usize = runs.iter().flat_map(|rows| rows.iter().map(|r| r.test.trades)).sum();
        let wins: usize = runs.iter().flat_map(|rows| rows.iter().map(|r| r.test.wins)).sum();
        let worst_dd = runs.iter().flat_map(|rows| rows.iter().map(|r| r.test.max_dd)).fold(0.0, f64::max);
        let _ = writeln!(report,
            "| {key} | {:+.1}% | [{:+.0}% ~ {:+.0}%] | {:+.2}% | {:+.1}%p | {:.1}/{nf} | {:.1}/{nf} | {:+.1}% | {:+.1}% | {:.0} | {:.0}% | {:.1}% | {:.1}/{nf} |",
            total * 100.0, lo * 100.0, hi * 100.0, monthly, (total - bh_total) * 100.0, pos, beat,
            fold_mean[nf / 2] * 100.0, fold_mean[0] * 100.0, trades as f64 / runs.len() as f64,
            if trades > 0 { wins as f64 / trades as f64 * 100.0 } else { 0.0 }, worst_dd * 100.0,
            mean(&runs.iter().map(|rows| rows.iter().filter(|r| r.gated).count() as f64).collect::<Vec<_>>()));
    }
    let _ = writeln!(report, "| ETH 단순 보유 | {:+.1}% | — | {:+.2}% | — | — | — | — | — | — | — | — | — |\n",
        bh_total * 100.0, ((1.0 + bh_total).max(1e-9).powf(1.0 / months_total) - 1.0) * 100.0);

    // fold별 반복 평균 수익률 — 짝비교·위험조정 지표의 입력
    let fold_means = |runs: &Vec<Vec<FoldRow>>| -> Vec<f64> {
        (0..nf).map(|fi| mean(&runs.iter().map(|rows| rows[fi].test.ret).collect::<Vec<_>>())).collect()
    };
    let sd = |v: &[f64]| {
        let m = mean(v);
        (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (v.len().max(2) - 1) as f64).sqrt()
    };
    let baseline = std::env::var("WF_BASELINE").unwrap_or_else(|_| "V5".into());
    let base_means = summary.iter().find(|(k, _)| *k == baseline).map(|(_, r)| fold_means(r));
    let bh_rets: Vec<f64> = fold_data.iter().map(|f| f.bh).collect();
    let _ = writeln!(report, "## 위험 조정 · 기준({baseline}) 대비 짝비교\n");
    let _ = writeln!(report, "fold 수익률(반복 평균)의 평균 ÷ 표준편차 = fold Sharpe(분기, 비연환산). 짝비교는 같은 fold끼리의 차이 평균과 t값(|t| ≥ 2면 대략 유의).\n");
    let _ = writeln!(report, "| 전략 | fold 평균 | fold 표준편차 | fold Sharpe | vs {baseline} 평균 차 | t값 | 이긴 fold |");
    let _ = writeln!(report, "|---|---|---|---|---|---|---|");
    for (key, runs) in &summary {
        let fm = fold_means(runs);
        let (diff, t, wins) = match &base_means {
            Some(b) => {
                let d: Vec<f64> = fm.iter().zip(b).map(|(x, y)| x - y).collect();
                let s = sd(&d);
                let t = if s > 0.0 { mean(&d) / (s / (nf as f64).sqrt()) } else { 0.0 };
                (mean(&d), t, d.iter().filter(|x| **x > 0.0).count())
            }
            None => (0.0, 0.0, 0),
        };
        let _ = writeln!(report, "| {key} | {:+.2}% | {:.2}% | {:.2} | {:+.2}%p | {:+.2} | {wins}/{nf} |",
            mean(&fm) * 100.0, sd(&fm) * 100.0, mean(&fm) / sd(&fm).max(1e-9), diff * 100.0, t);
    }
    let _ = writeln!(report, "| ETH 단순 보유 | {:+.2}% | {:.2}% | {:.2} | — | — | — |\n",
        mean(&bh_rets) * 100.0, sd(&bh_rets) * 100.0, mean(&bh_rets) / sd(&bh_rets).max(1e-9));

    let _ = writeln!(report, "## fold별 테스트 수익률 (%, 반복 평균) — 괄호는 회당 평균 거래 수\n");
    let _ = write!(report, "| 테스트 시작 | B&H |");
    for (key, _) in &summary {
        let _ = write!(report, " {key} |");
    }
    let _ = writeln!(report);
    let _ = writeln!(report, "|---|---|{}", "---|".repeat(summary.len()));
    for fi in 0..nf {
        let _ = write!(report, "| {} | {:+.1} |", folds[fi].test_start, fold_data[fi].bh * 100.0);
        for (_, runs) in &summary {
            let r = mean(&runs.iter().map(|rows| rows[fi].test.ret).collect::<Vec<_>>());
            let t = mean(&runs.iter().map(|rows| rows[fi].test.trades as f64).collect::<Vec<_>>());
            let _ = write!(report, " {:+.1} ({:.0}) |", r * 100.0, t);
        }
        let _ = writeln!(report);
    }
    let _ = writeln!(report, "\n## 학습 구간 (선택된 해, 반복 평균) — IS 수익률 / 월 P25 / 거래 수\n");
    let _ = write!(report, "| 테스트 시작 |");
    for (key, _) in &summary {
        let _ = write!(report, " {key} |");
    }
    let _ = writeln!(report);
    let _ = writeln!(report, "|---|{}", "---|".repeat(summary.len()));
    for fi in 0..nf {
        let _ = write!(report, "| {} |", folds[fi].test_start);
        for (_, runs) in &summary {
            let f = |g: fn(&FoldRow) -> f64| mean(&runs.iter().map(|rows| g(&rows[fi])).collect::<Vec<_>>());
            let _ = write!(report, " {:+.0} / {:+.1} / {:.0} |", f(|r| r.is_return), f(|r| r.is_p25), f(|r| r.is_trades));
        }
        let _ = writeln!(report);
    }

    let out = std::env::var("WF_OUT").unwrap_or_else(|_| "target/walkforward/report.md".into());
    if let Some(dir) = std::path::Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&out, &report).expect("write report");
    println!("\n{report}\nreport → {out}");
}
