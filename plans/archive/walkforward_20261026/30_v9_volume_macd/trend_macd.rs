use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use std::collections::HashMap;

use super::trend_band_v8::{ema, latest_by_position, result_from_positions, sma};
use super::trend_btc_v9::{btc_filter, TrendBtcV9Strategy};
use super::Strategy;

/// 실험용(미등록) — MACD ETH 조건 + V9 BTC 필터. MACD = EMA(빠름) − EMA(느림), 시그널 = EMA(MACD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacdMode {
    /// 0선 기준 추세: 진입 MACD > b·EMA(느림), 청산 MACD < −b·EMA(느림). V9의 ETH 밴드를 대체.
    Zero,
    /// V9 + MACD 확인 진입: V9 밴드 돌파이면서 MACD가 시그널 위(히스토그램 > 0)일 때만 매수. 청산은 V9.
    Confirm,
}

pub struct TrendMacdStrategy {
    pub mode: MacdMode,
}

const BARS_PER_DAY: f64 = 24.0;

fn bars(days: f64) -> usize {
    ((days * BARS_PER_DAY).round() as usize).max(2)
}

/// (MACD, 히스토그램). 앞부분 NaN.
fn macd(close: &[f64], p: &TradingParameters) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let (f, s) = (p.v8_macd_fast.min(p.v8_macd_slow), p.v8_macd_fast.max(p.v8_macd_slow));
    let (ef, es) = (ema(close, bars(f)), ema(close, bars(s)));
    let line: Vec<f64> = ef.iter().zip(&es).map(|(a, b)| a - b).collect();
    // 시그널: 유효한 MACD 구간에만 EMA
    let first = line.iter().position(|x| x.is_finite()).unwrap_or(line.len());
    let mut sig = vec![f64::NAN; first];
    sig.extend(ema(&line[first..], bars(p.v8_macd_signal)));
    let hist = line.iter().zip(&sig).map(|(a, b)| a - b).collect();
    (line, hist, es)
}

impl TrendMacdStrategy {
    fn positions(&self, data: &[MarketData], p: &TradingParameters) -> Vec<bool> {
        let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
        let (line, hist, slow) = macd(&close, p);
        let b = p.v8_band.max(0.0);
        let m = if self.mode == MacdMode::Confirm { sma(&close, bars(p.v8_sma_days)) } else { Vec::new() };
        let btc = btc_filter(data, p.v9_btc_sma_days, p.v9_btc_band);
        let mut held = false;
        (0..close.len())
            .map(|i| {
                match self.mode {
                    MacdMode::Zero => {
                        if line[i].is_finite() {
                            held = if held { line[i] >= -b * slow[i] } else { line[i] > b * slow[i] };
                        }
                    }
                    MacdMode::Confirm => {
                        if m[i].is_finite() {
                            held = if held {
                                close[i] >= m[i] * (1.0 - b)
                            } else {
                                close[i] > m[i] * (1.0 + b) && hist[i].is_finite() && hist[i] > 0.0
                            };
                        }
                    }
                }
                held && btc[i]
            })
            .collect()
    }
}

impl Strategy for TrendMacdStrategy {
    fn name(&self) -> &str {
        match self.mode {
            MacdMode::Zero => "V9-MACD",
            MacdMode::Confirm => "V9-MACDConfirm",
        }
    }

    fn description(&self) -> &str {
        "MACD zero-line trend, or V9 entries confirmed by MACD above signal, with BTC filter (experimental)"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        result_from_positions(data, &self.positions(data, params), params.v3_fee_rate, "macd_up", "macd_down")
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
        r.push(ParameterRange { name: "v8_macd_fast".into(), min: 1.0, max: 50.0, step: 1.0 });
        r.push(ParameterRange { name: "v8_macd_slow".into(), min: 5.0, max: 200.0, step: 5.0 });
        match self.mode {
            // 0선 모드는 ETH 이평선을 쓰지 않는다
            MacdMode::Zero => r.retain(|x| x.name != "v8_sma_days"),
            MacdMode::Confirm => r.push(ParameterRange { name: "v8_macd_signal".into(), min: 1.0, max: 30.0, step: 1.0 }),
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
                indicators: IndicatorSet { ref_close: 100.0 + i as f64, ..Default::default() },
            })
            .collect()
    }

    #[test]
    fn zero_line_holds_in_uptrend_and_exits_in_downtrend() {
        let mut p: Vec<f64> = vec![100.0; 480];
        p.extend((1..=480).map(|i| 100.0 + i as f64 * 0.2));
        let up = market(&p);
        p.extend((1..=960).map(|i| 196.0 - i as f64 * 0.2));
        let down = market(&p);
        let params = TradingParameters { v8_macd_fast: 2.0, v8_macd_slow: 6.0, v8_macd_signal: 2.0, v8_sma_days: 4.0, v8_band: 0.0, v9_btc_sma_days: 2.0, v9_btc_band: 0.0, ..Default::default() };
        for mode in [MacdMode::Zero, MacdMode::Confirm] {
            let s = TrendMacdStrategy { mode };
            assert_eq!(s.run_simulation(&up, &params).last_position, 1, "{mode:?} 상승 보유");
            assert_eq!(s.run_simulation(&down, &params).last_position, 0, "{mode:?} 하락 청산");
        }
    }
}
