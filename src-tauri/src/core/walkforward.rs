//! 워크포워드 검증 — 운용 시작일마다 학습 구간(IS[+OOS])으로 NSGA-II 최적화 → **학습 데이터만 보고**
//! 고정 규칙으로 해 1개 선택 → 바로 다음 운용 구간에서 평가. 운용 구간은 최적화·선택 어디에도
//! 쓰이지 않으므로 이어 붙인 운용 성과가 진짜 out-of-sample 성과다.
//!
//! 앱(Simulation 탭)과 벤치마크 하니스(`tests/walkforward_benchmark.rs`)가 같은 코드를 쓴다.
//!
//! 재설정 경계 비용: 직전 운용 기간이 보유로 끝났고 새 파라미터도 보유로 시작하면 실제로는 매매가
//! 없으므로 비용을 매기지 않는다. 상태가 바뀔 때만 편도 1회. 마지막 운용 기간 끝의 보유분은 청산 비용 1회.

use crate::core::day_psy_store::load_market_data;
use crate::core::optimizer::{get_parameter, optimizable_ranges_for, perturb, Individual, Nsga2Optimizer, Window};
use crate::models::config::OptimizerConfig;
use crate::models::market::MarketData;
use crate::models::trading::TradingParameters;
use crate::strategies::Strategy;
use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone, Utc};
use rand::rngs::StdRng;
use rand::SeedableRng;
use rayon::prelude::*;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering as CmpOrdering;
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// 월 단위 이동 — 일자를 유지하고, 해당 월에 같은 날이 없으면 말일로 맞춘다.
pub fn add_months(d: NaiveDate, m: i32) -> NaiveDate {
    let total = d.year() * 12 + d.month0() as i32 + m;
    let (y, m) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
    let last = NaiveDate::from_ymd_opt(y + (m == 12) as i32, m % 12 + 1, 1).unwrap().pred_opt().unwrap().day();
    NaiveDate::from_ymd_opt(y, m, d.day().min(last)).unwrap()
}

fn utc(d: NaiveDate) -> DateTime<Utc> {
    Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
}

fn ts(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// 학습 front에서 해를 고르는 규칙 (학습 데이터만 사용).
///
/// JSON 표현(serde 기본 외부 태그, snake_case): 값 없는 규칙은 소문자 문자열
/// `"p25" | "return" | "robust" | "oos" | "balanced" | "median" | "random"`,
/// `WrMatch`는 `{"wr_match": {"tol": 10.0, "floor": 0.0}}`. 문자열 파싱(`FromStr`)의
/// `"wr_match"`는 tol 10, floor 0.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectRule {
    /// 제약을 만족하는 rank-0 해 중 `monthly_p25` 최대 (동률이면 total_return)
    P25,
    /// 학습 수익률 최대 (사람이 흔히 고르는 방식)
    Return,
    /// `p25` 상위 10개 중 파라미터를 범위 ±5%로 흔든 이웃 8개의 학습 수익률 평균 최대 (뾰족한 봉우리 해 배제)
    Robust,
    /// OOS 수익 최대
    Oos,
    /// IS·OOS 월환산 중 약한 쪽 최대
    Balanced,
    /// |IS 승률 − OOS 승률| ≤ `tol`(%p)인 해 중 IS·OOS 월환산 수익 평균 최대.
    /// `floor`(%) — IS·OOS 승률이 모두 이 값 이상인 해만 (없으면 하한 무시).
    WrMatch { tol: f64, floor: f64 },
    /// `monthly_median` 최대 (동률이면 total_return)
    Median,
    /// front에서 무작위 1개 — 반복하면 해 선택과 무관한 "방식 자체"의 성과.
    Random,
}

impl FromStr for SelectRule {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        Ok(match s {
            "p25" => Self::P25,
            "return" => Self::Return,
            "robust" => Self::Robust,
            "oos" => Self::Oos,
            "balanced" => Self::Balanced,
            "wr_match" => Self::WrMatch { tol: 10.0, floor: 0.0 },
            "median" => Self::Median,
            "random" => Self::Random,
            _ => return Err(format!("알 수 없는 선택 규칙: {s}")),
        })
    }
}

/// 워크포워드 실행 설정.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalkforwardConfig {
    pub strategies: Vec<String>,
    pub market: String,
    /// 첫 운용 시작일
    pub deploy_start: NaiveDate,
    /// 운용 끝 상한 (마지막 운용 구간 끝 ≤ end)
    pub end: NaiveDate,
    pub train_months: i32,
    /// 있으면 IS 시작을 이 날로 고정(확장 윈도우, `train_months` 무시)
    pub anchor: Option<NaiveDate>,
    pub oos_months: i32,
    /// 운용 기간 = 재설정 주기
    pub test_months: i32,
    pub repeats: usize,
    pub optimizer: OptimizerConfig,
    /// 12개월 기준 최소 거래 수 — fold의 학습 개월 수에 비례 환산해 `optimizer.min_trades`로 쓴다.
    pub min_trades_per_year: usize,
    pub select: SelectRule,
    /// 편도 슬리피지(비율). 최적화와 운용 평가 양쪽에 쓴다.
    pub slippage: f64,
    /// 각 구간 앞에 붙이는 지표 워밍업 일수
    pub warmup_days: i64,
}

/// fold 경계: 학습 [is_start, oos_start), OOS [oos_start, test_start), 운용 [test_start, test_end).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fold {
    pub is_start: NaiveDate,
    pub oos_start: NaiveDate,
    pub test_start: NaiveDate,
    pub test_end: NaiveDate,
}

impl Fold {
    /// 학습(IS) 개월 수 — 확장 윈도우면 fold마다 다르다.
    pub fn is_months(&self) -> i32 {
        let (is, o) = (self.is_start, self.oos_start);
        (o.year() * 12 + o.month() as i32) - (is.year() * 12 + is.month() as i32)
    }
}

/// 운용 시작이 `deploy_start`부터 `test_months` 간격, 운용 끝 ≤ `end`인 fold들.
pub fn build_folds(cfg: &WalkforwardConfig, data_start: NaiveDate) -> Result<Vec<Fold>, String> {
    if cfg.test_months < 1 || cfg.oos_months < 0 || (cfg.anchor.is_none() && cfg.train_months < 1) {
        return Err(format!(
            "개월 수가 올바르지 않습니다 (학습 {} · OOS {} · 운용 {})",
            cfg.train_months, cfg.oos_months, cfg.test_months
        ));
    }
    let mut folds = Vec::new();
    let mut t = cfg.deploy_start;
    while add_months(t, cfg.test_months) <= cfg.end {
        let o = add_months(t, -cfg.oos_months);
        let next = add_months(t, cfg.test_months);
        // anchor: IS 시작을 고정하고 데이터를 늘려 간다(확장 윈도우). 없으면 train_months 고정 길이.
        folds.push(Fold { is_start: cfg.anchor.unwrap_or(add_months(o, -cfg.train_months)), oos_start: o, test_start: t, test_end: next });
        t = next;
    }
    let first = folds.first().ok_or_else(|| {
        format!("운용 구간이 없습니다: {} + {}개월이 끝 {}을 넘습니다", cfg.deploy_start, cfg.test_months, cfg.end)
    })?;
    if first.is_start < data_start {
        return Err(format!("학습 시작 {}이 데이터 시작 {}보다 이릅니다", first.is_start, data_start));
    }
    if first.is_start >= first.oos_start {
        return Err(format!("학습 시작 {}이 학습 끝 {}보다 늦습니다", first.is_start, first.oos_start));
    }
    Ok(folds)
}

/// fold 하나의 데이터. 각 구간은 (워밍업 + 구간, 구간 시작 index).
pub struct FoldData {
    pub train: (Vec<MarketData>, usize),
    pub oos: Option<(Vec<MarketData>, usize)>,
    pub test: Vec<MarketData>,
    pub test_idx: usize,
    /// 운용 구간 단순 보유 수익
    pub bh: f64,
}

/// fold 데이터 로드 — 각 구간 앞에 `warmup_days` 지표 워밍업을 붙인다. 구간이 비어 있으면 `Err`.
pub fn load_fold_data(conn: &Connection, market: &str, folds: &[Fold], warmup_days: i64) -> Result<Vec<FoldData>, String> {
    let warmup = Duration::days(warmup_days);
    let with_warmup = |from: NaiveDate, to: NaiveDate| -> Result<(Vec<MarketData>, usize), String> {
        let until = utc(to) - Duration::seconds(1);
        let d = load_market_data(conn, market, Some(&ts(utc(from) - warmup)), Some(&ts(until)))
            .map_err(|e| format!("{market} 데이터 로드 실패: {e}"))?;
        let idx = d.iter().position(|x| x.candle.timestamp >= utc(from)).unwrap_or(d.len());
        if idx >= d.len() {
            return Err(format!("{from} ~ {to} 구간에 {market} 데이터가 없습니다"));
        }
        Ok((d, idx))
    };
    folds
        .iter()
        .map(|f| {
            let (test, test_idx) = with_warmup(f.test_start, f.test_end)?;
            let bh = test[test.len() - 1].candle.close / test[test_idx.saturating_sub(1)].candle.close - 1.0;
            Ok(FoldData {
                train: with_warmup(f.is_start, f.oos_start)?,
                oos: if f.oos_start < f.test_start { Some(with_warmup(f.oos_start, f.test_start)?) } else { None },
                test,
                test_idx,
                bh,
            })
        })
        .collect()
}

/// 학습 데이터만 보고 고르는 고정 규칙 (운용 데이터는 보지 않는다). 제약을 만족하는 rank-0 해가
/// 없으면 위반량이 가장 작은 해. `months` = (IS 개월, OOS 개월) — 월환산용.
pub fn select<'a>(
    pop: &'a [Individual],
    rule: &SelectRule,
    strategy: &dyn Strategy,
    train: &[MarketData],
    months: (f64, f64),
) -> &'a Individual {
    // NaN 지표가 섞여도 패닉하지 않도록 비교 불가는 동률로 본다
    let cmp = |a: (f64, f64), b: (f64, f64)| a.partial_cmp(&b).unwrap_or(CmpOrdering::Equal);
    let m = |i: &Individual, k: &str| i.metrics.get(k).copied().unwrap_or(f64::NEG_INFINITY);
    let mut feasible: Vec<&Individual> =
        pop.iter().filter(|i| i.rank == 0 && i.constraint_violation <= 0.0).collect();
    if feasible.is_empty() {
        return pop
            .iter()
            .min_by(|a, b| a.constraint_violation.partial_cmp(&b.constraint_violation).unwrap_or(CmpOrdering::Equal))
            .unwrap();
    }
    match *rule {
        SelectRule::Random => return feasible[rand::random::<usize>() % feasible.len()],
        SelectRule::Median => {
            let key = |i: &Individual| (m(i, "monthly_median"), m(i, "total_return"));
            return feasible.into_iter().max_by(|a, b| cmp(key(a), key(b))).unwrap();
        }
        SelectRule::WrMatch { tol, floor } => {
            // 승률이 IS·OOS에서 비슷한(일관된) 해 중 수익 최대. 허용폭 안에 해가 없으면
            // 승률 차이가 가장 작은 해 근처(+5%p)에서 고른다.
            let gap = |i: &Individual| (m(i, "win_rate") - m(i, "oos_win_rate")).abs();
            let monthly = |r: f64, mo: f64| ((1.0 + r / 100.0).max(1e-9).powf(1.0 / mo.max(1.0)) - 1.0) * 100.0;
            let score = |i: &Individual| {
                0.5 * (monthly(m(i, "total_return"), months.0) + monthly(m(i, "oos_return"), months.1))
            };
            let above: Vec<&Individual> =
                feasible.iter().copied().filter(|i| m(i, "win_rate") >= floor && m(i, "oos_win_rate") >= floor).collect();
            let feasible = if above.is_empty() { feasible } else { above };
            let min_gap = feasible.iter().map(|i| gap(i)).fold(f64::INFINITY, f64::min);
            let limit = if min_gap <= tol { tol } else { min_gap + 5.0 };
            return feasible
                .into_iter()
                .filter(|i| gap(i) <= limit)
                .max_by(|a, b| cmp((score(a), -gap(a)), (score(b), -gap(b))))
                .unwrap();
        }
        _ => {}
    }
    let key = |i: &Individual| match rule {
        SelectRule::Return => (m(i, "total_return"), m(i, "monthly_p25")),
        SelectRule::Oos => (m(i, "oos_return"), m(i, "total_return")),
        SelectRule::Balanced => (m(i, "oos_min_monthly"), m(i, "total_return")),
        _ => (m(i, "monthly_p25"), m(i, "total_return")),
    };
    feasible.sort_by(|a, b| cmp(key(b), key(a)));
    if *rule != SelectRule::Robust {
        return feasible[0];
    }
    // 이웃 평가도 그 해의 숏 설정(사용 여부 · 규모)을 그대로 둔다
    let best = &feasible[0].parameters;
    let ranges = optimizable_ranges_for(strategy, (best.v15_short >= 0.5).then_some(best.v15_short_size));
    let scores: Vec<f64> = feasible
        .iter()
        .take(10)
        .collect::<Vec<_>>()
        .par_iter()
        .enumerate()
        .map(|(i, ind)| {
            let mut rng = StdRng::seed_from_u64(i as u64);
            (0..8)
                .map(|_| strategy.run_simulation(train, &perturb(&ind.parameters, &ranges, 0.05, &mut rng)).total_return)
                .sum::<f64>()
                / 8.0
        })
        .collect();
    let best = (0..scores.len())
        .max_by(|&a, &b| scores[a].partial_cmp(&scores[b]).unwrap_or(CmpOrdering::Equal))
        .unwrap();
    feasible[best]
}

/// 운용 구간 성과. 운용 구간에 **걸친** 거래를 구간 안의 몫만 집계한다: 워밍업 중 진입해 운용 중
/// 청산된 거래는 운용 시작 직전 종가에 진입한 것으로 본다(진입 비용도 부과). 끝에 열린 포지션은
/// 마지막 종가로 평가. 왕복 비용 = (수수료 + 슬리피지) × 2.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestResult {
    /// 경계 비용 제외 수익 (경계 비용은 운용 기간을 이어 붙일 때 `chain_boundary_costs`가 적용)
    pub ret: f64,
    pub trades: usize,
    pub wins: usize,
    pub max_dd: f64,
    /// 운용 시작 시점에 이미 보유(워밍업 중 진입) / 끝 시점에 보유
    pub start_hold: bool,
    pub end_hold: bool,
}

/// `data`는 [워밍업 + 운용]이고 `test_idx`부터가 운용 구간.
pub fn evaluate_test(
    strategy: &dyn Strategy,
    params: &TradingParameters,
    data: &[MarketData],
    test_idx: usize,
    cost: f64,
) -> TestResult {
    let r = strategy.run_simulation(data, params);
    let st = crate::strategies::trend_band_v8::ShortTerms::of(params);
    let start = test_idx.saturating_sub(1);
    let base = data[start].candle.close;
    let bars_in_test = data.len() - test_idx;
    let open_spans_start = r.last_position == 1 && r.last_buy_price > 0.0 && (r.last_hold_bars as usize) >= bars_in_test;
    let start_hold =
        open_spans_start || r.trades.iter().any(|t| !t.is_short() && t.buy_index < test_idx && t.sell_index >= test_idx);
    // 숏은 fold 안에서 왕복 비용을 모두 매긴다(경계 비용 연결은 롱 보유만 다룬다). 운용 시작 전에
    // 들어간 숏은 시작 시점 종가에 진입한 것으로 본다.
    // `extra`: 강제청산 수수료(거래 기록의 청산 사유가 `liquidation`일 때)
    let short_net = |entry_idx: usize, entry_px: f64, exit_idx: usize, exit_px: f64, w: f64, extra: f64| {
        let (from, px) = if entry_idx >= test_idx { (entry_idx, entry_px) } else { (start, base) };
        let days = (data[exit_idx].candle.timestamp - data[from].candle.timestamp).num_seconds() as f64 / 86400.0;
        w * ((px - exit_px) / px - st.fee_day * days - 2.0 * cost - extra)
    };
    // 운용 기간 안의 매매 비용만 여기서 매긴다 (시작 시점 보유분의 진입, 끝 시점 보유분의 청산은 경계 비용)
    let mut nets: Vec<f64> = r
        .trades
        .iter()
        .filter(|t| t.sell_index >= test_idx)
        .map(|t| {
            if t.is_short() {
                let extra = if t.sell_signal == "liquidation" { crate::strategies::trend_band_v8::LIQUIDATION_FEE } else { 0.0 };
                short_net(t.buy_index, t.buy_price, t.sell_index, t.sell_price, t.weight, extra)
            } else if t.buy_index >= test_idx {
                (t.sell_price / t.buy_price) * (1.0 - cost).powi(2) - 1.0
            } else {
                (t.sell_price / base) * (1.0 - cost) - 1.0
            }
        })
        .collect();
    let last_idx = data.len() - 1;
    if r.last_position == 1 && r.last_buy_price > 0.0 {
        let last = data[last_idx].candle.close;
        nets.push(if open_spans_start { last / base - 1.0 } else { (last / r.last_buy_price) * (1.0 - cost) - 1.0 });
    } else if r.last_position == -1 && r.last_buy_price > 0.0 {
        let entry_idx = last_idx.saturating_sub(r.last_hold_bars.max(0) as usize);
        nets.push(short_net(entry_idx, r.last_buy_price, last_idx, data[last_idx].candle.close, st.size, 0.0));
    }
    let (mut eq, mut peak, mut max_dd) = (1.0_f64, 1.0_f64, 0.0_f64);
    for n in &nets {
        eq *= 1.0 + n;
        peak = peak.max(eq);
        max_dd = max_dd.max((peak - eq) / peak);
    }
    TestResult {
        ret: eq - 1.0,
        trades: nets.len(),
        wins: nets.iter().filter(|n| **n > 0.0).count(),
        max_dd,
        start_hold,
        end_hold: r.last_position == 1,
    }
}

/// fold 하나의 결과.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FoldOutcome {
    pub test: TestResult,
    /// 운용 구간 단순 보유 수익
    pub bh: f64,
    /// 선택된 해의 학습 수익률(%)
    pub is_return: f64,
    /// 선택된 해의 학습 월 수익률 P25(%)
    pub is_p25: f64,
    /// 선택된 해의 학습 거래 수
    pub is_trades: f64,
    /// 선택된 해의 최적화 대상 파라미터
    pub params: HashMap<String, f64>,
}

/// 운용 기간을 이어 붙일 때의 경계 비용: 직전 끝 보유 ≠ 이번 시작 보유면 편도 1회, 마지막 기간 끝 보유는 청산 1회.
pub fn chain_boundary_costs(rows: &mut [FoldOutcome], cost: f64) {
    let n = rows.len();
    for i in 0..n {
        let prev_end = i > 0 && rows[i - 1].test.end_hold;
        let mut legs = (prev_end != rows[i].test.start_hold) as i32;
        if i + 1 == n && rows[i].test.end_hold {
            legs += 1;
        }
        rows[i].test.ret = (1.0 + rows[i].test.ret) * (1.0 - cost).powi(legs) - 1.0;
    }
}

/// 한 전략의 워크포워드 1회. fold마다 최적화 → 선택 → 운용 평가, 끝에 경계 비용.
/// 최소 거래 = `min_trades_per_year` × fold 학습 개월 / 12, 최적화 슬리피지 = `cfg.slippage`,
/// 운용 평가 비용 = 0.0005 + `cfg.slippage`. `cancel`은 최적화 중에도 전달되며, 켜지면 부분 결과 없이
/// `None`. 각 fold 끝에 `on_fold(index)`.
pub fn run_repeat(
    strategy: &dyn Strategy,
    folds: &[Fold],
    data: &[FoldData],
    cfg: &WalkforwardConfig,
    cancel: &Arc<AtomicBool>,
    on_fold: &mut dyn FnMut(usize),
) -> Option<Vec<FoldOutcome>> {
    let ranges = optimizable_ranges_for(strategy, cfg.optimizer.short());
    let cost = 0.0005 + cfg.slippage;
    let mut rows = Vec::with_capacity(folds.len());
    for (i, (f, fd)) in folds.iter().zip(data).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let train_m = f.is_months();
        let opt = OptimizerConfig {
            min_trades: (cfg.min_trades_per_year as f64 * train_m as f64 / 12.0).round() as usize,
            slippage: cfg.slippage,
            ..cfg.optimizer.clone()
        };
        let pop = Nsga2Optimizer::new(opt).run_windows(
            Window { data: &fd.train.0, from: fd.train.1 },
            fd.oos.as_ref().map(|(d, from)| Window { data: d, from: *from }),
            strategy, None, 0, Some(cancel.clone()), None,
        );
        // 최적화 도중 취소되면 부분 Pareto가 돌아오므로 버린다
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let best = select(&pop, &cfg.select, strategy, &fd.train.0, (train_m as f64, cfg.oos_months as f64));
        let metric = |k: &str| best.metrics.get(k).copied().unwrap_or(0.0);
        rows.push(FoldOutcome {
            test: evaluate_test(strategy, &best.parameters, &fd.test, fd.test_idx, cost),
            bh: fd.bh,
            is_return: metric("total_return"),
            is_p25: metric("monthly_p25"),
            is_trades: metric("total_trades"),
            params: ranges.iter().map(|r| (r.name.clone(), get_parameter(&best.parameters, &r.name))).collect(),
        });
        on_fold(i);
    }
    chain_boundary_costs(&mut rows, cost);
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strategies::StrategyRegistry;

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn cfg() -> WalkforwardConfig {
        WalkforwardConfig {
            strategies: vec!["V8".into()],
            market: "ETH".into(),
            deploy_start: ymd(2022, 7, 1),
            end: ymd(2023, 1, 1),
            train_months: 24,
            anchor: None,
            oos_months: 6,
            test_months: 3,
            repeats: 1,
            optimizer: OptimizerConfig::default(),
            min_trades_per_year: 4,
            select: SelectRule::P25,
            slippage: 0.0005,
            warmup_days: 0,
        }
    }

    #[test]
    fn build_folds_rolling() {
        let f = build_folds(&cfg(), ymd(2020, 1, 1)).unwrap();
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].is_start, ymd(2020, 1, 1));
        assert_eq!(f[0].oos_start, ymd(2022, 1, 1));
        assert_eq!(f[0].test_start, ymd(2022, 7, 1));
        assert_eq!(f[1].is_start, ymd(2020, 4, 1));
        assert_eq!(f[1].test_end, ymd(2023, 1, 1));
        assert_eq!(f[1].is_months(), 24);
    }

    #[test]
    fn build_folds_anchored() {
        let c = WalkforwardConfig { anchor: Some(ymd(2020, 1, 1)), ..cfg() };
        let f = build_folds(&c, ymd(2020, 1, 1)).unwrap();
        assert_eq!(f.len(), 2);
        assert!(f.iter().all(|x| x.is_start == ymd(2020, 1, 1)));
        assert_eq!((f[0].is_months(), f[1].is_months()), (24, 27));
    }

    #[test]
    fn build_folds_rejects_start_before_data() {
        let e = build_folds(&cfg(), ymd(2021, 1, 1)).unwrap_err();
        assert!(e.contains("2020-01-01") && e.contains("2021-01-01"), "{e}");
    }

    fn outcome(ret: f64, start_hold: bool, end_hold: bool) -> FoldOutcome {
        FoldOutcome {
            test: TestResult { ret, trades: 0, wins: 0, max_dd: 0.0, start_hold, end_hold },
            bh: 0.0,
            is_return: 0.0,
            is_p25: 0.0,
            is_trades: 0.0,
            params: HashMap::new(),
        }
    }

    #[test]
    fn chain_costs_match_harness() {
        let c = 0.001;
        // 0: 첫 기간 현금 시작 → 비용 없음, 보유로 끝남
        // 1: 직전 보유 끝 → 이번 현금 시작: 상태 변경 편도 1회
        // 2: 직전 보유 끝 → 이번 보유 시작: 비용 없음, 마지막 보유분 청산 1회
        let mut rows = vec![outcome(0.10, false, true), outcome(0.0, false, true), outcome(0.05, true, true)];
        chain_boundary_costs(&mut rows, c);
        assert!((rows[0].test.ret - 0.10).abs() < 1e-12);
        assert!((rows[1].test.ret - ((1.0 - c) - 1.0)).abs() < 1e-12);
        assert!((rows[2].test.ret - (1.05 * (1.0 - c) - 1.0)).abs() < 1e-12);
    }

    fn ind(id: f64, rank: usize, cv: f64, median: f64, ret: f64) -> Individual {
        let mut i = Individual::new(TradingParameters::default());
        i.rank = rank;
        i.constraint_violation = cv;
        i.metrics = HashMap::from([("id".into(), id), ("monthly_median".into(), median), ("total_return".into(), ret)]);
        i
    }

    #[test]
    fn select_median_picks_max_monthly_median() {
        let reg = StrategyRegistry::new();
        let pop = vec![
            ind(0.0, 0, 0.0, 1.0, 50.0),
            ind(1.0, 0, 0.0, 3.0, 5.0),
            ind(2.0, 0, 0.0, 3.0, 10.0), // 동률 → total_return 큰 쪽
            ind(3.0, 1, 0.0, 99.0, 99.0), // front 밖
            ind(4.0, 0, 1.0, 99.0, 99.0), // 제약 위반
        ];
        let best = select(&pop, &SelectRule::Median, reg.get("V8").unwrap(), &[], (12.0, 0.0));
        assert_eq!(best.metrics["id"], 2.0);
    }

    #[test]
    fn select_random_stays_in_front() {
        let reg = StrategyRegistry::new();
        let pop = vec![
            ind(0.0, 0, 0.0, 0.0, 0.0),
            ind(1.0, 1, 0.0, 0.0, 0.0),
            ind(2.0, 0, 0.0, 0.0, 0.0),
            ind(3.0, 0, 2.0, 0.0, 0.0),
            ind(4.0, 0, 0.0, 0.0, 0.0),
        ];
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..200 {
            let id = select(&pop, &SelectRule::Random, reg.get("V8").unwrap(), &[], (12.0, 0.0)).metrics["id"] as i64;
            assert!([0, 2, 4].contains(&id), "front 밖 해 선택: {id}");
            seen.insert(id);
        }
        assert!(seen.len() > 1, "무작위가 아님");
    }

    /// 2023-01-01 00:00 UTC부터 시간봉 n개 (완만한 파동)
    fn market(n: usize) -> Vec<MarketData> {
        use crate::models::market::{Candle, IndicatorSet};
        let t0 = Utc.with_ymd_and_hms(2023, 1, 1, 0, 0, 0).unwrap().timestamp();
        (0..n)
            .map(|i| {
                let p = 100.0 + 30.0 * (i as f64 / 300.0).sin() + i as f64 * 0.01;
                MarketData {
                    candle: Candle {
                        timestamp: DateTime::from_timestamp(t0 + i as i64 * 3600, 0).unwrap(),
                        open: p,
                        high: p,
                        low: p,
                        close: p,
                        volume: 1.0,
                    },
                    indicators: IndicatorSet::default(),
                }
            })
            .collect()
    }

    #[test]
    fn run_repeat_reports_progress_and_cancels() {
        let reg = StrategyRegistry::new();
        let v8 = reg.get("V8").unwrap();
        let c = WalkforwardConfig {
            optimizer: OptimizerConfig { population_size: 4, generations: 1, objectives: vec!["total_return".into()], ..Default::default() },
            ..cfg()
        };
        let folds = build_folds(&c, ymd(2020, 1, 1)).unwrap();
        let data: Vec<FoldData> = folds
            .iter()
            .map(|_| FoldData { train: (market(2000), 0), oos: Some((market(500), 0)), test: market(600), test_idx: 100, bh: 0.1 })
            .collect();
        let mut seen = Vec::new();
        let rows = run_repeat(v8, &folds, &data, &c, &Arc::new(AtomicBool::new(false)), &mut |i| seen.push(i)).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(seen, vec![0, 1]);
        assert!(rows[0].is_trades >= 0.0 && rows[0].is_p25.is_finite());
        let names: Vec<String> = optimizable_ranges_for(v8, None).into_iter().map(|r| r.name).collect();
        assert!(!rows[0].params.is_empty() && rows[0].params.keys().all(|k| names.contains(k)));
        // 시작 전 취소 → None
        assert!(run_repeat(v8, &folds, &data, &c, &Arc::new(AtomicBool::new(true)), &mut |_| {}).is_none());
        // 실행 중 취소 → 부분 결과 없이 None
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        assert!(run_repeat(v8, &folds, &data, &c, &cancel, &mut |_| flag.store(true, Ordering::Relaxed)).is_none());
    }

    #[test]
    fn select_rule_parse_and_serde_roundtrip() {
        assert_eq!("median".parse::<SelectRule>().unwrap(), SelectRule::Median);
        assert_eq!("wr_match".parse::<SelectRule>().unwrap(), SelectRule::WrMatch { tol: 10.0, floor: 0.0 });
        assert!("center".parse::<SelectRule>().is_err());
        assert_eq!(serde_json::to_string(&SelectRule::P25).unwrap(), "\"p25\"");
        let w = SelectRule::WrMatch { tol: 5.0, floor: 40.0 };
        let s = serde_json::to_string(&w).unwrap();
        assert_eq!(serde_json::from_str::<SelectRule>(&s).unwrap(), w);
    }
}
