use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use std::collections::HashMap;

use super::trend_band_v8::{latest_by_position, result_from_positions, sma};
use super::trend_btc_v9::{btc_filter, TrendBtcV9Strategy};
use super::Strategy;

/// 실험용(미등록) — 이평선 + 거래량 ETH 추세 조건 + V9 BTC 필터.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolMode {
    /// 이평선을 거래량가중이평(VWMA)으로 바꾼 V9 — 변수 수는 V9와 같다.
    Vwma,
    /// V9 + 거래량 확인 진입: 최근 24시간 거래량이 `v8_vol_days`일 평균의 `v8_vol_mult`배 이상일 때만 매수.
    Confirm,
}

pub struct TrendVolumeStrategy {
    pub mode: VolMode,
}

const BARS_PER_DAY: f64 = 24.0;

fn bars(days: f64) -> usize {
    ((days * BARS_PER_DAY).round() as usize).max(2)
}

/// 거래량가중이동평균 (거래량 합이 0이면 NaN).
fn vwma(close: &[f64], vol: &[f64], n: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; close.len()];
    let (mut pv, mut v) = (0.0, 0.0);
    for i in 0..close.len() {
        pv += close[i] * vol[i];
        v += vol[i];
        if i >= n {
            pv -= close[i - n] * vol[i - n];
            v -= vol[i - n];
        }
        if i + 1 >= n && v > 0.0 {
            out[i] = pv / v;
        }
    }
    out
}

impl TrendVolumeStrategy {
    fn positions(&self, data: &[MarketData], p: &TradingParameters) -> Vec<bool> {
        let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
        let vol: Vec<f64> = data.iter().map(|d| d.candle.volume.max(0.0)).collect();
        let n = bars(p.v8_sma_days);
        let m = if self.mode == VolMode::Vwma { vwma(&close, &vol, n) } else { sma(&close, n) };
        // 24시간 거래량 ÷ N일 평균 거래량 (같은 시간당 단위)
        let ratio: Vec<f64> = if self.mode == VolMode::Confirm {
            let (short, long) = (sma(&vol, 24), sma(&vol, bars(p.v8_vol_days)));
            short.iter().zip(&long).map(|(s, l)| if *l > 0.0 { s / l } else { f64::NAN }).collect()
        } else {
            Vec::new()
        };
        let b = p.v8_band.max(0.0);
        let btc = btc_filter(data, p.v9_btc_sma_days, p.v9_btc_band);
        let mut held = false;
        (0..close.len())
            .map(|i| {
                if m[i].is_finite() {
                    held = if held {
                        close[i] >= m[i] * (1.0 - b)
                    } else {
                        close[i] > m[i] * (1.0 + b) && (self.mode != VolMode::Confirm || ratio[i] >= p.v8_vol_mult)
                    };
                }
                held && btc[i]
            })
            .collect()
    }
}

impl Strategy for TrendVolumeStrategy {
    fn name(&self) -> &str {
        match self.mode {
            VolMode::Vwma => "V9-VWMA",
            VolMode::Confirm => "V9-VolConfirm",
        }
    }

    fn description(&self) -> &str {
        "V9 with volume: VWMA trend line, or breakout entries confirmed by above-average volume (experimental)"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        result_from_positions(data, &self.positions(data, params), params.v3_fee_rate, "vol_up", "vol_down")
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
        if self.mode == VolMode::Confirm {
            let fee = r.pop().expect("v3_fee_rate 마지막");
            r.push(ParameterRange { name: "v8_vol_mult".into(), min: 0.5, max: 3.0, step: 0.1 });
            r.push(ParameterRange { name: "v8_vol_days".into(), min: 5.0, max: 60.0, step: 5.0 });
            r.push(fee);
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::market::{Candle, IndicatorSet};

    fn market(p: &[f64], v: &[f64]) -> Vec<MarketData> {
        p.iter()
            .zip(v)
            .enumerate()
            .map(|(i, (&e, &vol))| MarketData {
                candle: Candle { timestamp: chrono::DateTime::from_timestamp(1_600_000_000 + i as i64 * 3600, 0).unwrap(), open: e, high: e, low: e, close: e, volume: vol },
                indicators: IndicatorSet { ref_close: 100.0 + i as f64, ..Default::default() },
            })
            .collect()
    }

    fn rising() -> Vec<f64> {
        let mut p = vec![100.0; 480];
        p.extend((1..=240).map(|i| 100.0 + i as f64 * 0.2));
        p
    }

    fn params(mult: f64) -> TradingParameters {
        TradingParameters { v8_sma_days: 5.0, v8_band: 0.01, v8_vol_mult: mult, v8_vol_days: 10.0, v9_btc_sma_days: 2.0, v9_btc_band: 0.0, ..Default::default() }
    }

    #[test]
    fn confirm_requires_volume_on_breakout() {
        let p = rising();
        let flat_vol = vec![1.0; p.len()];
        let mut surge = flat_vol.clone();
        for v in surge.iter_mut().skip(480) {
            *v = 3.0;
        }
        let s = TrendVolumeStrategy { mode: VolMode::Confirm };
        assert_eq!(s.run_simulation(&market(&p, &flat_vol), &params(1.5)).last_position, 0, "거래량 평이 → 미진입");
        assert_eq!(s.run_simulation(&market(&p, &surge), &params(1.5)).last_position, 1, "거래량 급증 돌파 → 진입");
    }

    #[test]
    fn vwma_equals_sma_with_constant_volume() {
        let p = rising();
        let v = vec![2.0; p.len()];
        let a = vwma(&p, &v, 48);
        let b = sma(&p, 48);
        assert!(a.iter().zip(&b).all(|(x, y)| (x.is_nan() && y.is_nan()) || (x - y).abs() < 1e-9));
    }
}
