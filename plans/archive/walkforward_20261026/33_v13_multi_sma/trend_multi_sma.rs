use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use std::collections::HashMap;

use super::trend_band_v8::{latest_by_position, result_from_positions, sma};
use super::trend_btc_v9::btc_filter;
use super::Strategy;

/// 실험용(미등록) — **다중 이평선 추세(V13 후보)** + V9 BTC 필터.
///
/// 설계변수
///   * `v13_n` 이평선 개수(1 ~ 4), `v13_base_hours` 가장 짧은 이평선 기간(시간), `v13_ratio` 간격 배율
///     → 기간 = base × ratio^j (j = 0..n, 최대 4,800시간 = 200일 — 워밍업 240일 안)
///   * 규칙 `v13_rule` < 0.5 = **투표**: 가격이 각 이평선 밴드 위(히스테리시스)인 개수 ≥ `v13_k`
///                     ≥ 0.5 = **정배열**: 가격 > 최단기선(1+b) 이고 단기 > 장기 순서로 진입,
///                             가격 < 최단기선(1−b) 또는 순서가 b 이상 역전되면 청산
///   * `v13_check_hours` 판정 주기(시간) — 판정 봉에서만 상태를 바꾼다
///   * 밴드 `v8_band`, BTC 필터 `v9_btc_sma_days` · `v9_btc_band`
/// n = 1이면 규칙과 무관하게 V9와 같은 단일 이평선 밴드(기간만 시간 단위).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MultiMode {
    /// n = 1 고정 (시간 단위 기간 + 판정 주기)
    Single,
    /// 투표 규칙 고정
    Vote,
    /// 정배열 규칙 고정
    Align,
    /// 규칙까지 최적화
    Auto,
}

pub struct TrendMultiSmaStrategy {
    pub mode: MultiMode,
}

const MAX_BARS: usize = 4800;

impl TrendMultiSmaStrategy {
    fn periods(&self, p: &TradingParameters) -> Vec<usize> {
        let n = if self.mode == MultiMode::Single { 1 } else { (p.v13_n.round() as usize).clamp(1, 4) };
        (0..n)
            .map(|j| ((p.v13_base_hours * p.v13_ratio.max(1.0).powi(j as i32)).round() as usize).clamp(2, MAX_BARS))
            .collect()
    }

    fn align(&self, p: &TradingParameters) -> bool {
        match self.mode {
            MultiMode::Align => true,
            MultiMode::Auto => p.v13_rule >= 0.5,
            _ => false,
        }
    }

    pub(crate) fn positions(&self, data: &[MarketData], p: &TradingParameters) -> Vec<bool> {
        let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
        let lines: Vec<Vec<f64>> = self.periods(p).iter().map(|&n| sma(&close, n)).collect();
        let n = lines.len();
        let b = p.v8_band.max(0.0);
        let k = (p.v13_k.round() as usize).clamp(1, n);
        let align = self.align(p);
        let check = (p.v13_check_hours.round() as i64).max(1);
        let is_check = |i: usize| check == 1 || (data[i].candle.timestamp.timestamp() / 3600 + 1) % check == 0;
        let btc = btc_filter(data, p.v9_btc_sma_days, p.v9_btc_band);

        let mut votes = vec![false; n];
        let mut held = false;
        (0..close.len())
            .map(|i| {
                let c = close[i];
                // 투표용 이평선별 밴드 상태는 매 봉 갱신 (판정만 주기적으로)
                for (j, m) in lines.iter().enumerate() {
                    if m[i].is_finite() {
                        votes[j] = if votes[j] { c >= m[i] * (1.0 - b) } else { c > m[i] * (1.0 + b) };
                    } else {
                        votes[j] = false;
                    }
                }
                if is_check(i) && lines.iter().all(|m| m[i].is_finite()) {
                    held = if align {
                        let ordered = |tol: f64| (0..n - 1).all(|j| lines[j][i] > lines[j + 1][i] * (1.0 - tol));
                        if held { c >= lines[0][i] * (1.0 - b) && ordered(b) } else { c > lines[0][i] * (1.0 + b) && ordered(0.0) }
                    } else {
                        votes.iter().filter(|v| **v).count() >= k
                    };
                }
                held && btc[i]
            })
            .collect()
    }
}

impl Strategy for TrendMultiSmaStrategy {
    fn name(&self) -> &str {
        match self.mode {
            MultiMode::Single => "V13-Single",
            MultiMode::Vote => "V13-Vote",
            MultiMode::Align => "V13-Align",
            MultiMode::Auto => "V13-Auto",
        }
    }

    fn description(&self) -> &str {
        "Multi-SMA trend (count, hourly periods, spacing, vote/alignment rule, check interval) with BTC filter (experimental)"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        result_from_positions(data, &self.positions(data, params), params.v3_fee_rate, "msma_up", "msma_down")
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
        let range = |name: &str, min: f64, max: f64, step: f64| ParameterRange { name: name.into(), min, max, step };
        let mut r = vec![
            range("v13_base_hours", 24.0, 2400.0, 6.0),
            range("v8_band", 0.0, 0.08, 0.005),
            range("v13_check_hours", 1.0, 24.0, 1.0),
            range("v9_btc_sma_days", 20.0, 200.0, 10.0),
            range("v9_btc_band", 0.0, 0.08, 0.005),
        ];
        if self.mode != MultiMode::Single {
            r.push(range("v13_n", 1.0, 4.0, 1.0));
            r.push(range("v13_ratio", 1.2, 4.0, 0.1));
        }
        if matches!(self.mode, MultiMode::Vote | MultiMode::Auto) {
            r.push(range("v13_k", 1.0, 4.0, 1.0));
        }
        if self.mode == MultiMode::Auto {
            r.push(range("v13_rule", 0.0, 1.0, 1.0));
        }
        r.push(range("v3_fee_rate", 0.0, 0.005, 0.0001));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::market::{Candle, IndicatorSet};
    use crate::strategies::trend_btc_v9::TrendBtcV9Strategy;

    fn market(p: &[f64], btc: impl Fn(usize) -> f64) -> Vec<MarketData> {
        p.iter()
            .enumerate()
            .map(|(i, &e)| MarketData {
                candle: Candle { timestamp: chrono::DateTime::from_timestamp(1_600_000_000 + i as i64 * 3600, 0).unwrap(), open: e, high: e, low: e, close: e, volume: 1.0 },
                indicators: IndicatorSet { ref_close: btc(i), ..Default::default() },
            })
            .collect()
    }

    fn wave() -> Vec<f64> {
        (0..2000).map(|i| 100.0 + (i as f64 / 90.0).sin() * 10.0 + i as f64 * 0.01).collect()
    }

    #[test]
    fn single_with_hourly_check_equals_v9() {
        let data = market(&wave(), |i| 100.0 + (i as f64 / 200.0).sin() * 5.0);
        let p = TradingParameters { v13_base_hours: 72.0, v13_check_hours: 1.0, v8_sma_days: 3.0, v8_band: 0.01, v9_btc_sma_days: 2.0, v9_btc_band: 0.005, ..Default::default() };
        let a = TrendMultiSmaStrategy { mode: MultiMode::Single }.run_simulation(&data, &p);
        let b = TrendBtcV9Strategy::optimized().run_simulation(&data, &p);
        assert_eq!(a.total_trades, b.total_trades);
        assert!((a.total_return - b.total_return).abs() < 1e-9);
    }

    #[test]
    fn vote_and_align_hold_in_uptrend_exit_in_downtrend() {
        let mut p: Vec<f64> = vec![100.0; 600];
        p.extend((1..=600).map(|i| 100.0 + i as f64 * 0.1));
        let up = market(&p, |i| 100.0 + i as f64);
        p.extend((1..=1200).map(|i| 160.0 - i as f64 * 0.1));
        let down = market(&p, |i| 100.0 + i as f64);
        for mode in [MultiMode::Vote, MultiMode::Align, MultiMode::Auto] {
            let params = TradingParameters { v13_n: 3.0, v13_base_hours: 24.0, v13_ratio: 2.0, v13_k: 2.0, v13_rule: 1.0, v13_check_hours: 1.0, v8_band: 0.0, v9_btc_sma_days: 2.0, v9_btc_band: 0.0, ..Default::default() };
            let s = TrendMultiSmaStrategy { mode };
            assert_eq!(s.run_simulation(&up, &params).last_position, 1, "{mode:?} 상승 보유");
            assert_eq!(s.run_simulation(&down, &params).last_position, 0, "{mode:?} 하락 청산");
        }
    }

    #[test]
    fn check_interval_reduces_trades() {
        let data = market(&wave(), |i| 100.0 + i as f64);
        let base = TradingParameters { v13_base_hours: 24.0, v8_band: 0.0, v9_btc_sma_days: 2.0, v9_btc_band: 0.0, ..Default::default() };
        let s = TrendMultiSmaStrategy { mode: MultiMode::Single };
        let hourly = s.run_simulation(&data, &TradingParameters { v13_check_hours: 1.0, ..base.clone() });
        let daily = s.run_simulation(&data, &TradingParameters { v13_check_hours: 24.0, ..base });
        assert!(daily.total_trades <= hourly.total_trades);
    }
}
