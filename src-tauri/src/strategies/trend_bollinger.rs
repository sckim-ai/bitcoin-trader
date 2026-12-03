use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use std::collections::HashMap;

use super::trend_band_v8::{latest_by_position, result_from_positions, sma};
use super::trend_btc_v9::{btc_filter, TrendBtcV9Strategy};
use super::Strategy;

/// V9-BB — 볼린저 밴드 돌파(SMA ± k·σ) ETH 추세 + V9 BTC 추세 필터.
///
/// V9의 고정 % 밴드를 **변동성 비례 밴드**로 바꾼 것.
///   * 매수: 종가 > SMA + `v8_bb_k_in`·σ
///   * 매도: 종가 < SMA + `v8_bb_k_out`·σ (k_out < 0이면 하단 쪽, 0이면 중심선)
///   * SMA·σ 기간은 `v8_sma_days`(시간봉 × 24), BTC 필터는 `v9_btc_sma_days` · `v9_btc_band`
///
/// 2026-10-30 검증(Manual/strategy-v9-bb.md): 누적 학습 + 목적함수 TR·MDD·Monthly Median에서
/// 4개 조건 +258 ~ +410%, 최악 구간 −2 ~ −18%로 후보 20개 중 가장 견고.
pub struct TrendBollingerStrategy;

const BARS_PER_DAY: f64 = 24.0;

/// 이동 표준편차 (모집단). 큰 가격 수준의 상쇄 오차를 줄이려 첫 값 기준으로 옮겨 계산한다.
fn rolling_std(x: &[f64], n: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; x.len()];
    let Some(&x0) = x.first() else { return out };
    let (mut s, mut s2) = (0.0, 0.0);
    for i in 0..x.len() {
        let d = x[i] - x0;
        s += d;
        s2 += d * d;
        if i >= n {
            let o = x[i - n] - x0;
            s -= o;
            s2 -= o * o;
        }
        if i + 1 >= n {
            let m = s / n as f64;
            out[i] = (s2 / n as f64 - m * m).max(0.0).sqrt();
        }
    }
    out
}

impl TrendBollingerStrategy {
    fn positions(&self, data: &[MarketData], p: &TradingParameters) -> Vec<bool> {
        let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
        let n = ((p.v8_sma_days * BARS_PER_DAY).round() as usize).max(2);
        let (m, sd) = (sma(&close, n), rolling_std(&close, n));
        let btc = btc_filter(data, p.v9_btc_sma_days, p.v9_btc_band);
        let mut held = false;
        (0..close.len())
            .map(|i| {
                if m[i].is_finite() && sd[i].is_finite() {
                    held = if held {
                        close[i] >= m[i] + p.v8_bb_k_out * sd[i]
                    } else {
                        close[i] > m[i] + p.v8_bb_k_in * sd[i]
                    };
                }
                held && btc[i]
            })
            .collect()
    }
}

impl Strategy for TrendBollingerStrategy {
    fn name(&self) -> &str {
        "Bollinger Breakout + BTC Filter (V9-BB)"
    }

    fn description(&self) -> &str {
        "Volatility-scaled band breakout (SMA ± k·σ) on ETH, held only while BTC is above its own trend band"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        result_from_positions(data, &self.positions(data, params), params.v3_fee_rate, "bb_up", "bb_down")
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
        // V9 범위에서 % 밴드(v8_band)를 k·σ 두 개로 교체
        let mut r: Vec<ParameterRange> =
            TrendBtcV9Strategy::optimized().parameter_ranges().into_iter().filter(|x| x.name != "v8_band").collect();
        let fee = r.pop().expect("v3_fee_rate 마지막");
        r.push(ParameterRange { name: "v8_bb_k_in".into(), min: 0.0, max: 3.0, step: 0.1 });
        r.push(ParameterRange { name: "v8_bb_k_out".into(), min: -3.0, max: 1.0, step: 0.1 });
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
                candle: Candle {
                    timestamp: chrono::DateTime::from_timestamp(1_600_000_000 + i as i64 * 3600, 0).unwrap(),
                    open: e,
                    high: e,
                    low: e,
                    close: e,
                    volume: 1.0,
                },
                indicators: IndicatorSet { ref_close: 100.0 + i as f64, ..Default::default() }, // BTC 상승 → 필터 통과
            })
            .collect()
    }

    #[test]
    fn rolling_std_matches_direct() {
        let x: Vec<f64> = (0..200).map(|i| 5_000_000.0 + ((i * 37) % 11) as f64 * 1000.0).collect();
        let s = rolling_std(&x, 50);
        let w = &x[150..200];
        let m = w.iter().sum::<f64>() / 50.0;
        let direct = (w.iter().map(|v| (v - m).powi(2)).sum::<f64>() / 50.0).sqrt();
        assert!((s[199] - direct).abs() < 1e-6 * direct.max(1.0));
    }

    #[test]
    fn breakout_buys_and_midline_exit_sells() {
        // 잡음 있는 평탄 → 상승 → 하락
        let mut p: Vec<f64> = (0..480).map(|i| 100.0 + if i % 2 == 0 { 0.5 } else { -0.5 }).collect();
        p.extend((1..=240).map(|i| 100.0 + i as f64 * 0.2));
        let up = market(&p);
        p.extend((1..=480).map(|i| 148.0 - i as f64 * 0.2));
        let down = market(&p);
        let params = TradingParameters { v8_sma_days: 5.0, v8_bb_k_in: 1.0, v8_bb_k_out: 0.0, v9_btc_sma_days: 2.0, v9_btc_band: 0.0, ..Default::default() };
        let s = TrendBollingerStrategy;
        assert_eq!(s.run_simulation(&up, &params).last_position, 1);
        assert_eq!(s.run_simulation(&down, &params).last_position, 0);
    }

    #[test]
    fn btc_downtrend_blocks_entry() {
        let mut p: Vec<f64> = (0..480).map(|i| 100.0 + if i % 2 == 0 { 0.5 } else { -0.5 }).collect();
        p.extend((1..=240).map(|i| 100.0 + i as f64 * 0.2));
        let mut data = market(&p);
        for (i, d) in data.iter_mut().enumerate() {
            d.indicators.ref_close = 1000.0 - i as f64; // BTC 하락 추세
        }
        let params = TradingParameters { v8_sma_days: 5.0, v8_bb_k_in: 1.0, v8_bb_k_out: 0.0, v9_btc_sma_days: 2.0, v9_btc_band: 0.0, ..Default::default() };
        assert_eq!(TrendBollingerStrategy.run_simulation(&data, &params).last_position, 0);
    }
}
