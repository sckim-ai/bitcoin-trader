use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use std::collections::{HashMap, VecDeque};

use super::trend_band_v8::{latest_by_position, result_from_positions, TrendBandV8Strategy};
use super::trend_btc_v9::{btc_filter, TrendBtcV9Strategy};
use super::Strategy;

/// 실험용(미등록) — 승률·거래 빈도를 목표로 한 **추세 속 눌림 매수 + 짧은 익절** (V12 후보).
///
///   * 추세(`trend`면): V9 조건(ETH 밴드 보유 상태 AND BTC 밴드) — 꺼지면 신규 매수 금지 + 보유 청산
///   * 매수: 추세 중 종가가 직전 `v12_pb_hours`시간 최고 종가 × (1 − `v12_pb_depth`) 이하
///   * 매도: +`v12_tp` 익절 / −`v12_sl` 손절 / `v12_max_hold`시간 경과 / 추세 꺼짐 중 먼저
pub struct TrendPullbackStrategy {
    pub trend: bool,
}

/// 직전 k봉(현재 제외) 최고 종가. 앞부분은 NaN.
fn prior_max(close: &[f64], k: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; close.len()];
    let mut dq: VecDeque<usize> = VecDeque::new();
    for i in 0..close.len() {
        if i >= k {
            out[i] = close[dq[0]];
        }
        // i를 넣기 전에 창 밖 제거 → 다음 봉(i+1)의 창은 [i+1−k, i]
        while dq.back().is_some_and(|&j| close[j] <= close[i]) {
            dq.pop_back();
        }
        dq.push_back(i);
        while dq.front().is_some_and(|&j| j + k <= i) {
            dq.pop_front();
        }
    }
    out
}

impl TrendPullbackStrategy {
    fn positions(&self, data: &[MarketData], p: &TradingParameters) -> Vec<bool> {
        let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
        let trend: Vec<bool> = if self.trend {
            let eth = TrendBandV8Strategy::new().positions(data, p);
            let btc = btc_filter(data, p.v9_btc_sma_days, p.v9_btc_band);
            eth.iter().zip(&btc).map(|(a, b)| *a && *b).collect()
        } else {
            vec![true; close.len()]
        };
        let hi = prior_max(&close, (p.v12_pb_hours.round() as usize).max(1));
        let max_hold = p.v12_max_hold.round().max(1.0) as usize;
        let (mut held, mut entry, mut bars) = (false, 0.0, 0usize);
        (0..close.len())
            .map(|i| {
                let c = close[i];
                if held {
                    bars += 1;
                    if c >= entry * (1.0 + p.v12_tp) || c <= entry * (1.0 - p.v12_sl) || bars >= max_hold || !trend[i] {
                        held = false;
                    }
                } else if trend[i] && hi[i].is_finite() && c <= hi[i] * (1.0 - p.v12_pb_depth) {
                    held = true;
                    entry = c;
                    bars = 0;
                }
                held
            })
            .collect()
    }
}

impl Strategy for TrendPullbackStrategy {
    fn name(&self) -> &str {
        if self.trend { "V12-Pullback (trend filtered)" } else { "V12-Pullback (no trend filter)" }
    }

    fn description(&self) -> &str {
        "Buy pullbacks inside a V9 uptrend, exit on take-profit / stop / time / trend-off (experimental)"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        result_from_positions(data, &self.positions(data, params), params.v3_fee_rate, "pb_buy", "pb_sell")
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
        let mut r = if self.trend { TrendBtcV9Strategy::optimized().parameter_ranges() } else { vec![ParameterRange { name: "v3_fee_rate".into(), min: 0.0, max: 0.005, step: 0.0001 }] };
        let fee = r.pop().expect("v3_fee_rate 마지막");
        r.push(ParameterRange { name: "v12_pb_hours".into(), min: 6.0, max: 168.0, step: 6.0 });
        r.push(ParameterRange { name: "v12_pb_depth".into(), min: 0.005, max: 0.15, step: 0.005 });
        r.push(ParameterRange { name: "v12_tp".into(), min: 0.005, max: 0.15, step: 0.005 });
        r.push(ParameterRange { name: "v12_sl".into(), min: 0.005, max: 0.20, step: 0.005 });
        r.push(ParameterRange { name: "v12_max_hold".into(), min: 6.0, max: 720.0, step: 6.0 });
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
                indicators: IndicatorSet { ref_close: 100.0 + i as f64, ..Default::default() },
            })
            .collect()
    }

    #[test]
    fn prior_max_excludes_current_bar() {
        let m = prior_max(&[1.0, 3.0, 2.0, 5.0, 4.0], 2);
        assert!(m[0].is_nan() && m[1].is_nan());
        assert_eq!(&m[2..], &[3.0, 3.0, 5.0]);
    }

    #[test]
    fn buys_pullback_and_takes_profit() {
        // 상승 추세 속 −3% 눌림 → +2% 반등
        let mut p: Vec<f64> = (0..480).map(|i| 100.0 + i as f64 * 0.05).collect(); // 100 → 124
        let top = *p.last().unwrap();
        p.extend([top * 0.985, top * 0.97, top * 0.975, top * 0.99, top * 0.995]);
        let params = TradingParameters {
            v8_sma_days: 15.0, v8_band: 0.0, v9_btc_sma_days: 2.0, v9_btc_band: 0.0,
            v12_pb_hours: 12.0, v12_pb_depth: 0.025, v12_tp: 0.02, v12_sl: 0.05, v12_max_hold: 48.0,
            ..Default::default()
        };
        let r = TrendPullbackStrategy { trend: true }.run_simulation(&market(&p), &params);
        assert_eq!(r.total_trades, 1);
        assert!(r.win_rate > 99.0, "익절 1건: {}", r.win_rate);
        assert_eq!(r.last_position, 0);
    }
}
