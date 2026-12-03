use crate::core::optimizer::get_parameter;
use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use std::collections::HashMap;

use super::trend_band_v8::{latest_by_position, result_from_positions, sma};
use super::trend_btc_v9::{btc_filter, TrendBtcV9Strategy};
use super::Strategy;

/// 실험용(미등록) — **이평선 시나리오 엔진** + V9 BTC 필터.
///
/// 시나리오 = 순서대로 충족해야 하는 단계 목록. 예: "5일선 상향 돌파 → (W일 안에) 10일선 위 → 매수",
/// "5일선 아래 → (W일 안에) 10일선 아래 → 매도".
///   * 매수 1단계: 가격이 이평선 × (1+밴드)를 **아래에서 위로 새로 돌파** (매도 직후 재매수 반복 방지)
///   * 매수 2단계 이후: 가격이 그 이평선 × (1+밴드) **위** (이미 위면 즉시 충족)
///   * 매도 단계: 가격이 이평선 × (1−밴드) **아래** (이미 아래면 즉시 충족 — 보유 중 무방비 방지)
///   * 2단계 이후는 1단계 충족 후 `v8_scn_window_days` 안에 충족해야 하고, 넘기면 처음부터 다시
/// 단계의 이평선 기간은 파라미터 이름으로 지정한다 (최적화 대상).
pub struct TrendScenarioStrategy {
    pub name: &'static str,
    pub buy: &'static [&'static str],
    pub sell: &'static [&'static str],
}

/// 매수 1단계 → 매도 1단계 (매수선·매도선 분리)
pub const B1S1: TrendScenarioStrategy = TrendScenarioStrategy { name: "V9-Scn B1S1", buy: &["v8_sma_days"], sell: &["v8_sma2_days"] };
/// 2단계 매수 → 1단계 매도
pub const B2S1: TrendScenarioStrategy = TrendScenarioStrategy { name: "V9-Scn B2S1", buy: &["v8_sma_days", "v8_sma3_days"], sell: &["v8_sma2_days"] };
/// 1단계 매수 → 2단계 매도
pub const B1S2: TrendScenarioStrategy = TrendScenarioStrategy { name: "V9-Scn B1S2", buy: &["v8_sma_days"], sell: &["v8_sma2_days", "v8_sma4_days"] };
/// 2단계 매수 → 2단계 매도
pub const B2S2: TrendScenarioStrategy = TrendScenarioStrategy { name: "V9-Scn B2S2", buy: &["v8_sma_days", "v8_sma3_days"], sell: &["v8_sma2_days", "v8_sma4_days"] };

const BARS_PER_DAY: f64 = 24.0;

fn bars(days: f64) -> usize {
    ((days * BARS_PER_DAY).round() as usize).max(2)
}

/// 진행 중인 시나리오: 다음에 충족할 단계, 1단계 충족 시각.
#[derive(Default)]
struct Progress {
    step: usize,
    started: usize,
}

impl TrendScenarioStrategy {
    fn positions(&self, data: &[MarketData], p: &TradingParameters) -> Vec<bool> {
        let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
        let lines = |names: &[&str]| -> Vec<Vec<f64>> { names.iter().map(|n| sma(&close, bars(get_parameter(p, n)))).collect() };
        let (buy, sell) = (lines(self.buy), lines(self.sell));
        let b = p.v8_band.max(0.0);
        let window = (p.v8_scn_window_days * BARS_PER_DAY).round().max(1.0) as usize;
        let btc = btc_filter(data, p.v9_btc_sma_days, p.v9_btc_band);

        let above = |m: &[f64], i: usize| m[i].is_finite() && close[i] > m[i] * (1.0 + b);
        let below = |m: &[f64], i: usize| m[i].is_finite() && close[i] < m[i] * (1.0 - b);
        let (mut held, mut pr) = (false, Progress::default());
        (0..close.len())
            .map(|i| {
                if pr.step > 0 && i - pr.started > window {
                    pr = Progress::default();
                }
                if !held {
                    // 1단계: 새로 돌파 / 이후: 위
                    if pr.step == 0 && i > 0 && above(&buy[0], i) && !above(&buy[0], i - 1) {
                        pr = Progress { step: 1, started: i };
                    }
                    while pr.step > 0 && pr.step < buy.len() && above(&buy[pr.step], i) {
                        pr.step += 1;
                    }
                    if pr.step == buy.len() && pr.step > 0 {
                        held = true;
                        pr = Progress::default();
                    }
                } else {
                    if pr.step == 0 && below(&sell[0], i) {
                        pr = Progress { step: 1, started: i };
                    }
                    while pr.step > 0 && pr.step < sell.len() && below(&sell[pr.step], i) {
                        pr.step += 1;
                    }
                    if pr.step == sell.len() && pr.step > 0 {
                        held = false;
                        pr = Progress::default();
                    }
                }
                held && btc[i]
            })
            .collect()
    }
}

impl Strategy for TrendScenarioStrategy {
    fn name(&self) -> &str {
        self.name
    }

    fn description(&self) -> &str {
        "Moving-average scenario (ordered entry/exit steps) with V9 BTC filter (experimental)"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        result_from_positions(data, &self.positions(data, params), params.v3_fee_rate, "scn_buy", "scn_sell")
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
        // V9의 밴드·BTC 범위 + 시나리오에 쓰인 이평선(1~200일, 1일 간격) + 2단계가 있으면 창
        let mut r: Vec<ParameterRange> = TrendBtcV9Strategy::optimized()
            .parameter_ranges()
            .into_iter()
            .filter(|x| x.name != "v8_sma_days")
            .collect();
        let fee = r.pop().expect("v3_fee_rate 마지막");
        for n in self.buy.iter().chain(self.sell) {
            r.push(ParameterRange { name: n.to_string(), min: 1.0, max: 200.0, step: 1.0 });
        }
        if self.buy.len() > 1 || self.sell.len() > 1 {
            r.push(ParameterRange { name: "v8_scn_window_days".into(), min: 0.5, max: 30.0, step: 0.5 });
        }
        r.push(fee);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::market::{Candle, IndicatorSet};

    fn market(p: &[f64]) -> Vec<MarketData> {
        p.iter()
            .enumerate()
            .map(|(i, &e)| MarketData {
                candle: Candle { timestamp: chrono::DateTime::from_timestamp(1_600_000_000 + i as i64 * 3600, 0).unwrap(), open: e, high: e, low: e, close: e, volume: 1.0 },
                indicators: IndicatorSet { ref_close: 100.0 + i as f64, ..Default::default() }, // BTC 상승 → 필터 통과
            })
            .collect()
    }

    fn params() -> TradingParameters {
        TradingParameters {
            v8_sma_days: 2.0,
            v8_sma3_days: 5.0,
            v8_sma2_days: 2.0,
            v8_sma4_days: 5.0,
            v8_scn_window_days: 10.0,
            v8_band: 0.0,
            v9_btc_sma_days: 2.0,
            v9_btc_band: 0.0,
            ..Default::default()
        }
    }

    fn up_then_down() -> (Vec<MarketData>, Vec<MarketData>) {
        let mut p: Vec<f64> = vec![100.0; 480];
        p.extend((1..=240).map(|i| 100.0 + i as f64 * 0.2));
        let up = market(&p);
        p.extend((1..=480).map(|i| 148.0 - i as f64 * 0.1));
        (up, market(&p))
    }

    #[test]
    fn all_templates_buy_in_uptrend_and_sell_in_downtrend() {
        let (up, down) = up_then_down();
        for s in [B1S1, B2S1, B1S2, B2S2] {
            assert_eq!(s.run_simulation(&up, &params()).last_position, 1, "{} 상승 보유", s.name);
            let r = s.run_simulation(&down, &params());
            assert_eq!(r.last_position, 0, "{} 하락 청산", s.name);
            assert_eq!(r.total_trades, 1, "{} 거래 1회", s.name);
        }
    }

    #[test]
    fn second_buy_step_must_happen_within_window() {
        // 2일선은 넘지만 5일선은 계속 위에 있는 하락 반등 — 2단계 미충족 → 미매수
        let mut p: Vec<f64> = (0..480).map(|i| 200.0 - i as f64 * 0.2).collect(); // 하락 (5일선 > 가격)
        p.extend((1..=30).map(|i| 104.0 + i as f64 * 0.1)); // 짧은 반등: 2일선 위, 5일선 아래
        let r = B2S1.run_simulation(&market(&p), &params());
        assert_eq!(r.total_trades, 0);
        assert_eq!(r.last_position, 0);
    }

    #[test]
    fn b1s1_equals_split_entry_exit_lines() {
        // 1단계·1단계는 창 변수를 쓰지 않는다
        assert!(!B1S1.parameter_ranges().iter().any(|r| r.name == "v8_scn_window_days"));
        assert!(B2S2.parameter_ranges().iter().any(|r| r.name == "v8_scn_window_days"));
    }
}
