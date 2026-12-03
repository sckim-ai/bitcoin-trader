use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use std::collections::HashMap;

use super::trend_band_v8::{latest_by_position, result_from_signed, ShortTerms};
use super::Strategy;

/// V15-ML [실험적] — 외부 학습 모델 신호를 따르는 전략. 신호는 `tools/ml_signal/ml_signal.py`가
/// 만든다(가격·체결 흐름·김치 프리미엄 특징 + 그래디언트 부스팅, 분기마다 직전 12개월 상위 5개
/// 설정의 평균). 롱 목표 비중은 `indicators.ml_signal`, 숏 목표 비중은 `ml_short_signal`(둘 다 0 ~ 1).
///   * 매수: 롱 신호 ≥ `v15_in` / 매도: 롱 신호 < `v15_out`
///   * 숏(`v15_short` = 1일 때만): 미보유 중 숏 신호 ≥ `v15_short_in`이면 자금의 `v15_short_size`만큼
///     빌려서 매도, 숏 신호 < `v15_short_out`이면 되사서 상환. 롱과 같은 방식으로, 반대쪽 신호가 잠깐
///     닿는다고 끊지 않는다(끊고 한 봉 뒤 같은 가격에 다시 들어가는 헛거래가 생기기 때문)
///   * 숏 한 건은 `v15_short_max_days`(기본 28일)를 넘겨 들고 있지 않는다. 대여 기간이 30일이라 만기 전에
///     청산하고, 다음 봉에 숏 진입 조건이 여전하면 새로 들어간다(실거래에서는 새 대여).
///   * 롱 ↔ 숏은 한 봉에 바로 바뀌지 않는다. 청산한 다음 봉에 반대쪽 진입을 다시 본다
///     (실거래에서 상환과 신규 진입이 별도 단계라서).
///   * 청산 기준이 진입 기준보다 높게 설정되면 진입 기준과 같은 값으로 쓴다(사자마자 파는 반복 방지).
///   * 신호가 없거나 3시간 넘게 갱신되지 않으면 0으로 들어오므로 미보유가 된다
///
/// 검증: Manual/strategy-v15-ml.md. ETH 외 코인에서는 재현되지 않았다.
pub struct MlSignalStrategy;

impl MlSignalStrategy {
    /// 봉별 포지션: +1 롱, −1 숏, 0 미보유.
    fn positions(&self, data: &[MarketData], p: &TradingParameters) -> Vec<i8> {
        let (long_in, long_out) = (p.v15_in, p.v15_out.min(p.v15_in));
        let (short_in, short_out) = (p.v15_short_in, p.v15_short_out.min(p.v15_short_in));
        let short_on = p.v15_short >= 0.5 && p.v15_short_size > 0.0;
        let max_secs = p.v15_short_max_days * 86_400.0;
        let mut state = 0i8;
        let mut short_since: Option<chrono::DateTime<chrono::Utc>> = None;
        data.iter()
            .map(|d| {
                let (l, s) = (d.indicators.ml_signal, d.indicators.ml_short_signal);
                let expired = max_secs > 0.0
                    && short_since.is_some_and(|t| (d.candle.timestamp - t).num_seconds() as f64 >= max_secs);
                state = match state {
                    1 if l >= long_out => 1,
                    -1 if s >= short_out && !expired => -1,
                    0 if l >= long_in => 1,
                    0 if short_on && s > 0.0 && s >= short_in => -1,
                    _ => 0,
                };
                short_since = if state == -1 { short_since.or(Some(d.candle.timestamp)) } else { None };
                state
            })
            .collect()
    }
}

impl Strategy for MlSignalStrategy {
    fn name(&self) -> &str {
        "[실험적] ML Signal (V15-ML)"
    }

    fn description(&self) -> &str {
        "Follows the external ML model's target weights (ml_signals table): long at >= v15_in / out below v15_out; optional short (v15_short = 1) at short weight >= v15_short_in with v15_short_size of capital; flat when the signal is missing or stale"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        result_from_signed(data, &self.positions(data, params), params.v3_fee_rate, ShortTerms::of(params), "ml_in", "ml_out")
    }

    fn get_latest_signal(&self, data: &[MarketData], params: &TradingParameters, position: &PositionState) -> TradingSignal {
        if data.len() < 3 {
            return TradingSignal { signal_type: SignalType::Hold, confidence: None, metadata: HashMap::new() };
        }
        let prev = self.run_simulation(&data[..data.len() - 1], params);
        let full = self.run_simulation(data, params);
        latest_by_position(&prev, &full, position)
    }

    fn parameter_ranges(&self) -> Vec<ParameterRange> {
        vec![
            ParameterRange { name: "v15_in".into(), min: 0.2, max: 1.0, step: 0.2 },
            ParameterRange { name: "v15_out".into(), min: 0.2, max: 1.0, step: 0.2 },
            ParameterRange { name: "v15_short".into(), min: 0.0, max: 1.0, step: 1.0 },
            ParameterRange { name: "v15_short_in".into(), min: 0.2, max: 1.0, step: 0.2 },
            ParameterRange { name: "v15_short_out".into(), min: 0.2, max: 1.0, step: 0.2 },
            // 0.837(`MAX_SHORT_SIZE`)을 넘는 값은 0.837로 계산한다
            ParameterRange { name: "v15_short_size".into(), min: 0.1, max: 0.85, step: 0.05 },
            ParameterRange { name: "v15_borrow_fee_day".into(), min: 0.0, max: 0.002, step: 0.0001 },
            ParameterRange { name: "v15_short_max_days".into(), min: 0.0, max: 29.0, step: 1.0 },
            ParameterRange { name: "v3_fee_rate".into(), min: 0.0001, max: 0.002, step: 0.0001 },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::market::{Candle, IndicatorSet};

    fn market2(sig: &[(f64, f64)], close: impl Fn(usize) -> f64) -> Vec<MarketData> {
        sig.iter()
            .enumerate()
            .map(|(i, &(l, s))| MarketData {
                candle: Candle {
                    timestamp: chrono::DateTime::from_timestamp(1_600_000_000 + i as i64 * 3600, 0).unwrap(),
                    open: 100.0,
                    high: 100.0,
                    low: 100.0,
                    close: close(i),
                    volume: 1.0,
                },
                indicators: IndicatorSet { ml_signal: l, ml_short_signal: s, ..Default::default() },
            })
            .collect()
    }

    fn market(sig: &[f64]) -> Vec<MarketData> {
        market2(&sig.iter().map(|&l| (l, 0.0)).collect::<Vec<_>>(), |i| 100.0 + i as f64)
    }

    #[test]
    fn hysteresis_between_in_and_out() {
        let p = TradingParameters { v15_in: 0.6, v15_out: 0.4, ..Default::default() };
        // 0.4는 진입 기준 미만 → 미보유, 0.6 진입, 0.4는 청산 기준 이상 → 유지, 0.2 청산
        let pos = MlSignalStrategy.positions(&market(&[0.4, 0.6, 0.4, 0.2, 0.4]), &p);
        assert_eq!(pos, vec![0, 1, 1, 0, 0]);
    }

    #[test]
    fn missing_signal_means_flat() {
        let p = TradingParameters::default();
        let mut sig = vec![1.0; 40];
        sig.extend(vec![0.0; 5]); // 신호 끊김(0으로 들어옴)
        let data = market(&sig);
        assert_eq!(MlSignalStrategy.run_simulation(&data[..40], &p).last_position, 1);
        assert_eq!(MlSignalStrategy.run_simulation(&data, &p).last_position, 0);
    }

    #[test]
    fn out_above_in_does_not_churn() {
        // 청산 기준이 진입 기준보다 높으면 진입 기준과 같게 쓴다 → 신호 0.6이 이어지면 계속 보유
        let p = TradingParameters { v15_in: 0.6, v15_out: 1.0, ..Default::default() };
        assert_eq!(MlSignalStrategy.positions(&market(&[0.6, 0.6, 0.6, 0.4]), &p), vec![1, 1, 1, 0]);
    }

    #[test]
    fn short_is_off_by_default_and_never_flips_in_one_bar() {
        let sig = [(0.0, 1.0), (0.0, 1.0), (1.0, 0.0), (1.0, 0.0), (0.0, 1.0), (0.0, 1.0)];
        let data = market2(&sig, |_| 100.0);
        let off = TradingParameters { v15_in: 1.0, v15_out: 0.8, ..Default::default() };
        assert_eq!(MlSignalStrategy.positions(&data, &off), vec![0, 0, 1, 1, 0, 0]);
        let on = TradingParameters { v15_short: 1.0, v15_short_in: 1.0, v15_short_out: 0.8, ..off };
        // 숏 신호가 꺼지면 청산만(롱 조건이어도 같은 봉에는 안 들어감) → 다음 봉에 롱 → 롱 청산 → 다음 봉에 숏
        assert_eq!(MlSignalStrategy.positions(&data, &on), vec![-1, -1, 0, 1, 0, -1]);
    }

    #[test]
    fn brief_long_signal_does_not_cut_a_short() {
        // 2026-11-11 21 ~ 23시 실제 신호 모양: 숏 신호는 계속 청산 기준 이상인데 롱 신호가 한 봉만 진입 기준에 닿는다.
        // 숏을 끊고 한 봉 뒤 같은 가격에 다시 들어가면 수수료만 나가므로, 숏은 자기 청산 기준으로만 나온다.
        let sig = [(0.0, 0.8), (0.0, 0.6), (0.2, 0.6), (0.4, 0.6), (0.2, 0.8), (0.0, 0.8)];
        let p = TradingParameters {
            v15_in: 0.4, v15_out: 0.2, v15_short: 1.0, v15_short_in: 0.2, v15_short_out: 0.2, ..Default::default()
        };
        assert_eq!(MlSignalStrategy.positions(&market2(&sig, |_| 100.0), &p), vec![-1; 6]);
    }

    #[test]
    fn short_is_covered_before_the_loan_term_and_reentered() {
        // 숏 신호가 40일 내내 켜져 있다. 대여 기간이 30일이라 28일째에 청산하고, 한 봉 쉰 뒤 다시 들어간다.
        let data = market2(&vec![(0.0, 1.0); 40 * 24], |_| 100.0);
        let p = TradingParameters { v15_short: 1.0, ..Default::default() };
        assert_eq!(p.v15_short_max_days, 28.0);
        let pos = MlSignalStrategy.positions(&data, &p);
        let cover = 28 * 24; // 진입 봉(0)에서 정확히 28일 뒤
        assert!(pos[..cover].iter().all(|&x| x == -1));
        assert_eq!((pos[cover], pos[cover + 1]), (0, -1));
        // 0이면 제한 없음
        let unlimited = TradingParameters { v15_short_max_days: 0.0, ..p };
        assert!(MlSignalStrategy.positions(&data, &unlimited).iter().all(|&x| x == -1));
    }

    #[test]
    fn short_accounting_matches_fixed_quantity_borrow() {
        // 40봉 대기 → 숏 진입(봉 40, 가격 100) → 24봉 뒤 청산(가격 90). 규모 0.5, 수수료 0.1%, 이용수수료 하루 0.05%.
        let mut sig = vec![(0.0, 0.0); 40];
        sig.extend(vec![(0.0, 1.0); 24]);
        sig.extend(vec![(0.0, 0.0); 6]);
        let data = market2(&sig, |i| if i < 64 { 100.0 } else { 90.0 });
        let p = TradingParameters {
            v15_short: 1.0, v15_short_in: 1.0, v15_short_out: 0.8, v15_short_size: 0.5,
            v15_borrow_fee_day: 0.0005, v3_fee_rate: 0.001, ..Default::default()
        };
        let r = MlSignalStrategy.run_simulation(&data, &p);
        assert_eq!(r.total_trades, 1);
        let t = &r.trades[0];
        assert_eq!((t.side.as_str(), t.buy_index, t.sell_index, t.weight), ("short", 40, 64, 0.5));
        assert!((t.pnl_pct - (0.10 - 0.0005)).abs() < 1e-12, "가격 −10% − 하루 이용수수료 = {}", t.pnl_pct);
        // 자산: (1 − 0.5 × 0.1%) 진입 수수료 × (1 + 0.5 × (10% − 0.05%)) × 청산 수수료
        let want = (1.0 - 0.0005) * (1.0 + 0.5 * (0.10 - 0.0005) - 0.0005) - 1.0;
        assert!((r.total_return / 100.0 - want).abs() < 1e-6, "{} vs {}", r.total_return / 100.0, want);
        assert_eq!(r.win_rate, 100.0);
        assert_eq!(r.signal_log.iter().map(|e| e.signal_type.as_str()).collect::<Vec<_>>(), vec!["short", "short hold", "cover", "ready"]);
        // 거래 기록의 규모 반영 배수가 봉별 회계와 맞는다
        assert!((t.growth(0.001) - 1.0 - want).abs() < 2e-4);
    }

    /// 40봉 대기(가격 100) 뒤 봉 40에 숏 진입(종가 100). `after`는 봉 41부터의 (종가, 고가, 숏 신호).
    fn short_then(after: &[(f64, f64, f64)]) -> Vec<MarketData> {
        let mut sig = vec![(0.0, 0.0); 40];
        sig.push((0.0, 1.0));
        sig.extend(after.iter().map(|&(_, _, s)| (0.0, s)));
        let mut data = market2(&sig, |_| 100.0);
        for (k, &(close, high, _)) in after.iter().enumerate() {
            let open = data[40 + k].candle.close;
            let c = &mut data[41 + k].candle;
            (c.open, c.high, c.low, c.close) = (open, high, open.min(close), close);
        }
        data
    }

    fn short_params(size: f64) -> TradingParameters {
        TradingParameters {
            v15_short: 1.0, v15_short_in: 1.0, v15_short_out: 0.8, v15_short_size: size,
            v15_borrow_fee_day: 0.0005, v3_fee_rate: 0.001, ..Default::default()
        }
    }

    /// 봉별 자산 곡선(기간 분석)의 끝값이 엔진 누적 수익과 같은지 — 두 회계가 같은 청산 규칙을 쓴다.
    fn assert_equity_matches(data: &[MarketData], p: &TradingParameters, r: &SimulationResult) {
        use crate::strategies::trend_band_v8::signed_positions_from_trades;
        let pos = signed_positions_from_trades(data.len(), r);
        let eq = crate::core::period_analysis::bar_equity(data, &pos, p.v3_fee_rate, ShortTerms::of(p));
        assert!((eq.last().unwrap() - 1.0 - r.total_return / 100.0).abs() < 1e-9, "{} vs {}", eq.last().unwrap() - 1.0, r.total_return / 100.0);
    }

    #[test]
    fn short_size_is_capped_at_the_exchange_maximum() {
        use crate::strategies::trend_band_v8::{cover_ltv, entry_ltv, MAX_SHORT_SIZE};
        // 최대 LTV 0.85 × 담보 비율 0.99 × 가격 여유 0.995
        assert!((MAX_SHORT_SIZE - 0.8372925).abs() < 1e-12);
        assert_eq!(ShortTerms::of(&short_params(1.0)).size, MAX_SHORT_SIZE);
        assert_eq!(ShortTerms::of(&short_params(0.5)).size, 0.5);
        // 규모 0.594 이하는 진입 LTV 0.60 · 자체 청산 0.80 (기존 동작)
        assert_eq!((entry_ltv(0.5), cover_ltv(entry_ltv(0.5))), (0.60, 0.80));
        assert!((entry_ltv(0.594) - 0.60).abs() < 1e-12);
        // 최대 규모: 진입 0.84575, 자체 청산 0.89575
        assert!((entry_ltv(MAX_SHORT_SIZE) - 0.84575).abs() < 1e-12);
        assert!((cover_ltv(entry_ltv(MAX_SHORT_SIZE)) - 0.89575).abs() < 1e-12);
    }

    #[test]
    fn short_is_liquidated_when_the_bar_high_reaches_ltv_95() {
        // 규모 1.0 → 0.8372925로 계산. 진입 100, LTV 0.84575 → 강제청산가 100 × 0.95 ÷ 0.84575 = 112.33
        let liq = 100.0 * 0.95 / (0.85 * 0.995);
        // 봉 41: 종가 103(유지) → 봉 42: 고가 113으로 청산가를 지남(종가는 104) → 이후 신호가 켜져 있어도 미보유
        let data = short_then(&[(103.0, 104.0, 1.0), (104.0, 113.0, 1.0), (104.0, 104.0, 1.0), (90.0, 104.0, 1.0)]);
        let p = short_params(1.0);
        let r = MlSignalStrategy.run_simulation(&data, &p);
        assert_eq!(r.total_trades, 1);
        let t = &r.trades[0];
        assert_eq!((t.sell_signal.as_str(), t.buy_index, t.sell_index), ("liquidation", 40, 42));
        assert!((t.sell_price - liq).abs() < 1e-9, "{} vs {liq}", t.sell_price);
        // 손익 = 가격 손실 − 이용수수료(2시간) − 강제청산 수수료 1%
        let want = -(liq / 100.0 - 1.0) - 0.0005 * 2.0 / 24.0 - 0.01;
        assert!((t.pnl_pct - want).abs() < 1e-12, "{} vs {want}", t.pnl_pct);
        // 청산 뒤 가격이 90으로 내려도 이익이 없다 (이미 미보유)
        assert_eq!((r.last_position, r.last_signal_type.as_str()), (0, "idle"));
        let s = 0.85 * 0.99 * 0.995;
        let approx = (1.0 - 0.001 * s) * (1.0 + s * want) - 0.001 * s - 1.0;
        assert!((r.total_return / 100.0 - approx).abs() < 1e-4, "{} vs {approx}", r.total_return / 100.0);
        assert_equity_matches(&data, &p, &r);
    }

    #[test]
    fn gap_above_the_liquidation_price_is_filled_at_the_open() {
        // 봉 41 종가 105(자체 청산 105.91 미만) → 봉 42 시가가 105에서 시작하지만 고가 120: 청산가 112.33에 체결.
        // 봉 41 종가가 이미 청산가 위(갭)면 시가에 체결된다: 봉 41을 고가 · 종가 115로 두면 자체 청산이 아니라 강제청산.
        let data = short_then(&[(115.0, 115.0, 1.0), (115.0, 115.0, 1.0)]);
        let r = MlSignalStrategy.run_simulation(&data, &short_params(1.0));
        let t = &r.trades[0];
        // 봉 41의 시가는 100(직전 종가)이라 청산가 112.33에 체결
        assert_eq!(t.sell_signal, "liquidation");
        assert!((t.sell_price - 100.0 * 0.95 / (0.85 * 0.995)).abs() < 1e-9);
        // 시가부터 청산가 위인 봉: 시가에 체결
        let mut gap = short_then(&[(103.0, 103.0, 1.0), (120.0, 121.0, 1.0)]);
        gap[42].candle.open = 118.0;
        let r = MlSignalStrategy.run_simulation(&gap, &short_params(1.0));
        assert_eq!((r.trades[0].sell_signal.as_str(), r.trades[0].sell_price), ("liquidation", 118.0));
    }

    #[test]
    fn short_is_covered_when_the_close_reaches_the_cover_ltv() {
        // 최대 규모: 자체 청산 LTV 0.89575 → 100 × 0.89575 ÷ 0.84575 = 105.91. 종가 106에서 청산(고가는 청산가 112.33 미만).
        let data = short_then(&[(105.0, 105.5, 1.0), (106.0, 106.5, 1.0), (106.0, 106.0, 1.0)]);
        let p = short_params(1.0);
        let r = MlSignalStrategy.run_simulation(&data, &p);
        assert_eq!(r.total_trades, 1);
        let t = &r.trades[0];
        assert_eq!((t.sell_signal.as_str(), t.sell_index, t.sell_price), ("ltv_cover", 42, 106.0));
        assert!((t.pnl_pct - (-0.06 - 0.0005 * 2.0 / 24.0)).abs() < 1e-12);
        assert_eq!(r.last_position, 0);
        assert_equity_matches(&data, &p, &r);
    }

    #[test]
    fn half_size_short_is_not_stopped_by_a_30_percent_rise() {
        // 규모 0.5: 진입 LTV 0.60 → 자체 청산은 +33.3%, 강제청산은 +58.3%. +30%에서는 유지, +34%에서 자체 청산.
        let p = short_params(0.5);
        let held = short_then(&[(130.0, 132.0, 1.0), (130.0, 130.0, 1.0)]);
        let r = MlSignalStrategy.run_simulation(&held, &p);
        assert_eq!((r.total_trades, r.last_position), (0, -1));
        let covered = short_then(&[(130.0, 132.0, 1.0), (134.0, 134.0, 1.0), (134.0, 134.0, 1.0)]);
        let r = MlSignalStrategy.run_simulation(&covered, &p);
        assert_eq!((r.trades[0].sell_signal.as_str(), r.trades[0].sell_price, r.last_position), ("ltv_cover", 134.0, 0));
        assert_equity_matches(&covered, &p, &r);
    }

    #[test]
    fn stopped_short_waits_for_a_new_entry_signal() {
        // 자체 청산(봉 42) 뒤 숏 신호가 켜진 동안은 쉬고, 신호가 꺼졌다 다시 켜지면(봉 46) 새로 들어간다.
        let data = short_then(&[
            (105.0, 105.0, 1.0), (106.0, 106.0, 1.0), (106.0, 106.0, 1.0),
            (106.0, 106.0, 0.0), (106.0, 106.0, 0.0), (106.0, 106.0, 1.0), (106.0, 106.0, 1.0),
        ]);
        let p = short_params(1.0);
        let r = MlSignalStrategy.run_simulation(&data, &p);
        assert_eq!(r.total_trades, 1);
        assert_eq!((r.last_position, r.last_buy_price, r.last_hold_bars), (-1, 106.0, 1));
        assert_equity_matches(&data, &p, &r);
    }

    #[test]
    fn open_short_is_reported_as_last_position() {
        let mut sig = vec![(0.0, 0.0); 40];
        sig.extend(vec![(0.0, 1.0); 5]);
        let p = TradingParameters { v15_short: 1.0, ..Default::default() };
        let r = MlSignalStrategy.run_simulation(&market2(&sig, |_| 100.0), &p);
        assert_eq!((r.last_position, r.last_signal_type.as_str(), r.last_hold_bars), (-1, "short", 4));
        assert_eq!(r.last_buy_price, 100.0);
    }
}
