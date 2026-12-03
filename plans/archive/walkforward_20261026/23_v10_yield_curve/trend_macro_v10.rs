use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use std::collections::HashMap;

use super::trend_band_v8::{latest_by_position, result_from_positions, sma};
use super::trend_btc_v9::{btc_filter, TrendBtcV9Strategy};
use super::Strategy;

/// V10 — V9(ETH 밴드 + BTC 추세 필터) + **미 장단기 금리차 국면별 ETH 밴드**.
///
/// 금리차(10Y−2Y)가 자기 이동평균(`v10_macro_days`) 위면(확대 = 위험선호) ETH 밴드 `v8_band`,
/// 아래면(축소) `v10_band_off`를 쓴다. 보유를 막는 필터가 아니라 진입·청산 밴드 폭만 바꾼다 —
/// 2026-10-27 일봉 연구(plans/archive/walkforward_20261026/22_macro_ml)에서 매크로를 차단 필터로
/// 쓰면 수익이 줄었고, 밴드 조절로 쓰면 수익·승률이 함께 올랐다.
///
/// 금리차는 `indicators.macro_spread`(하루 전 확정값)에서 읽는다. 값이나 이동평균이 없는 봉은
/// 확대 국면으로 본다 — 매크로 데이터가 없으면 `v8_band`를 쓰는 V9와 같다.
pub struct TrendMacroV10Strategy;

const BARS_PER_DAY: f64 = 24.0;

/// 봉별 금리차 확대 국면 여부.
fn spread_rising(data: &[MarketData], days: f64) -> Vec<bool> {
    let Some(first) = data.iter().position(|d| d.indicators.macro_spread.is_some()) else {
        return vec![true; data.len()];
    };
    // 첫 값 이후 결측은 직전 값으로 채운다 (로더가 이미 채우지만 방어적으로)
    let mut last = 0.0;
    let x: Vec<f64> = data[first..]
        .iter()
        .map(|d| {
            last = d.indicators.macro_spread.unwrap_or(last);
            last
        })
        .collect();
    let m = sma(&x, ((days * BARS_PER_DAY).round() as usize).max(2));
    let mut out = vec![true; first];
    out.extend(x.iter().zip(&m).map(|(v, a)| !a.is_finite() || v > a));
    out
}

impl TrendMacroV10Strategy {
    fn positions(&self, data: &[MarketData], params: &TradingParameters) -> Vec<bool> {
        let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
        let m = sma(&close, ((params.v8_sma_days * BARS_PER_DAY).round() as usize).max(2));
        let on = spread_rising(data, params.v10_macro_days);
        let btc = btc_filter(data, params.v9_btc_sma_days, params.v9_btc_band);
        let mut held = false;
        (0..close.len())
            .map(|i| {
                if m[i].is_finite() {
                    let b = if on[i] { params.v8_band } else { params.v10_band_off }.max(0.0);
                    held = if held { close[i] >= m[i] * (1.0 - b) } else { close[i] > m[i] * (1.0 + b) };
                }
                held && btc[i]
            })
            .collect()
    }
}

impl Strategy for TrendMacroV10Strategy {
    fn name(&self) -> &str {
        "Trend Band + BTC + Yield Curve (V10)"
    }

    fn description(&self) -> &str {
        "V9 with the ETH band switched by the US 10Y-2Y yield spread regime"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        result_from_positions(data, &self.positions(data, params), params.v3_fee_rate, "v10_trend_up", "v10_trend_down")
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
        let mut r = TrendBtcV9Strategy::optimized().parameter_ranges();
        let fee = r.pop().expect("v3_fee_rate 마지막");
        r.push(ParameterRange { name: "v10_band_off".into(), min: 0.0, max: 0.10, step: 0.005 });
        r.push(ParameterRange { name: "v10_macro_days".into(), min: 20.0, max: 200.0, step: 10.0 });
        r.push(fee);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::market::{Candle, IndicatorSet};

    fn market(eth: &[f64], spread: impl Fn(usize) -> Option<f64>) -> Vec<MarketData> {
        eth.iter()
            .enumerate()
            .map(|(i, &e)| MarketData {
                candle: Candle {
                    timestamp: chrono::DateTime::from_timestamp(1_600_000_000 + i as i64 * 3600, 0).unwrap(),
                    open: e,
                    high: e,
                    low: e,
                    close: e,
                    volume: 1.0,
                },
                indicators: IndicatorSet { ref_close: e, macro_spread: spread(i), ..Default::default() },
            })
            .collect()
    }

    fn params() -> TradingParameters {
        TradingParameters {
            v8_sma_days: 3.0,
            v8_band: 0.0,
            v10_band_off: 0.05,
            v10_macro_days: 3.0,
            v9_btc_sma_days: 3.0,
            v9_btc_band: 0.0,
            ..Default::default()
        }
    }

    /// 평탄 240봉 → 완만한 상승 (3일선 위로 약 2% — 0% 밴드는 진입, 5% 밴드는 미진입)
    fn rising() -> Vec<f64> {
        let mut p = vec![100.0; 240];
        p.extend((1..=240).map(|i| 100.0 + i as f64 * 0.03));
        p
    }

    #[test]
    fn spread_regime_switches_band() {
        let eth = rising();
        let s = TrendMacroV10Strategy;
        let widening = market(&eth, |i| Some(i as f64 * 0.01));
        let narrowing = market(&eth, |i| Some(-(i as f64) * 0.01));
        assert_eq!(s.run_simulation(&widening, &params()).last_position, 1, "확대 국면: 좁은 밴드 → 진입");
        assert_eq!(s.run_simulation(&narrowing, &params()).last_position, 0, "축소 국면: 넓은 밴드 → 미진입");
    }

    #[test]
    fn missing_macro_behaves_like_v9() {
        let eth = rising();
        let data = market(&eth, |_| None);
        let p = TradingParameters { v8_band: 0.01, v9_btc_band: 0.01, ..params() };
        let v10 = TrendMacroV10Strategy.run_simulation(&data, &p);
        let v9 = TrendBtcV9Strategy::optimized().run_simulation(&data, &p);
        assert_eq!(v10.total_trades, v9.total_trades);
        assert_eq!(v10.total_return, v9.total_return);
        assert_eq!(v10.last_position, v9.last_position);
    }
}
