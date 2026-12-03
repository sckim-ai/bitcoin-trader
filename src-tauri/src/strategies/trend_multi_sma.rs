use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use std::collections::HashMap;

use super::trend_band_v8::{latest_by_position, result_from_positions, sma};
use super::trend_btc_v9::btc_filter;
use super::Strategy;

/// V13-Vote — **다중 이평선 투표** + V9 BTC 추세 필터.
///
///   * 이평선 `v13_n`개(1 ~ 4): 기간 = `v13_base_hours` × `v13_ratio`^j 시간 (최대 4,800시간 = 200일)
///   * 이평선마다 V8과 같은 밴드 히스테리시스(`v8_band`)로 "가격이 그 선 위" 상태를 추적
///   * 위인 선이 `v13_k`개 이상이면 보유 (k는 1 ~ n으로 자름)
///   * `v13_check_hours`마다 판정 (1 = 매시간, 24 = 하루 한 번)
///   * BTC 필터 `v9_btc_sma_days` · `v9_btc_band`
/// n = 1 · 매시간 판정이면 V9와 같다(기간만 시간 단위).
///
/// 2026-10-30 검증(Manual/strategy-v13-vote.md): 누적 학습 + TR·MDD·Monthly Median에서 4개 조건
/// +220 ~ +433%로 수익은 최상위권이지만 거래가 많아(161 ~ 241회) 비용 2배에서 순위가 내려간다.
pub struct TrendMultiSmaVoteStrategy;

const MAX_BARS: usize = 4800;

impl TrendMultiSmaVoteStrategy {
    fn periods(p: &TradingParameters) -> Vec<usize> {
        let n = (p.v13_n.round() as usize).clamp(1, 4);
        (0..n)
            .map(|j| ((p.v13_base_hours * p.v13_ratio.max(1.0).powi(j as i32)).round() as usize).clamp(2, MAX_BARS))
            .collect()
    }

    fn positions(&self, data: &[MarketData], p: &TradingParameters) -> Vec<bool> {
        let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
        let lines: Vec<Vec<f64>> = Self::periods(p).iter().map(|&n| sma(&close, n)).collect();
        let b = p.v8_band.max(0.0);
        let k = (p.v13_k.round() as usize).clamp(1, lines.len());
        let check = (p.v13_check_hours.round() as i64).max(1);
        let is_check = |i: usize| check == 1 || (data[i].candle.timestamp.timestamp() / 3600 + 1) % check == 0;
        let btc = btc_filter(data, p.v9_btc_sma_days, p.v9_btc_band);

        let mut votes = vec![false; lines.len()];
        let mut held = false;
        (0..close.len())
            .map(|i| {
                let c = close[i];
                // 이평선별 밴드 상태는 매 봉 갱신, 보유 판정만 주기적으로
                for (j, m) in lines.iter().enumerate() {
                    votes[j] = m[i].is_finite() && if votes[j] { c >= m[i] * (1.0 - b) } else { c > m[i] * (1.0 + b) };
                }
                if is_check(i) && lines.iter().all(|m| m[i].is_finite()) {
                    held = votes.iter().filter(|v| **v).count() >= k;
                }
                held && btc[i]
            })
            .collect()
    }
}

impl Strategy for TrendMultiSmaVoteStrategy {
    fn name(&self) -> &str {
        "Multi-SMA Vote + BTC Filter (V13-Vote)"
    }

    fn description(&self) -> &str {
        "Hold while at least k of n SMAs (hourly periods, geometric spacing) are below price, with BTC trend filter"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        result_from_positions(data, &self.positions(data, params), params.v3_fee_rate, "vote_up", "vote_down")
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
        vec![
            range("v13_n", 1.0, 4.0, 1.0),
            range("v13_base_hours", 24.0, 2400.0, 6.0),
            range("v13_ratio", 1.2, 4.0, 0.1),
            range("v13_k", 1.0, 4.0, 1.0),
            range("v8_band", 0.0, 0.08, 0.005),
            range("v13_check_hours", 1.0, 24.0, 1.0),
            range("v9_btc_sma_days", 20.0, 200.0, 10.0),
            range("v9_btc_band", 0.0, 0.08, 0.005),
            range("v3_fee_rate", 0.0, 0.005, 0.0001),
        ]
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
                candle: Candle {
                    timestamp: chrono::DateTime::from_timestamp(1_600_000_000 + i as i64 * 3600, 0).unwrap(),
                    open: e,
                    high: e,
                    low: e,
                    close: e,
                    volume: 1.0,
                },
                indicators: IndicatorSet { ref_close: btc(i), ..Default::default() },
            })
            .collect()
    }

    fn wave() -> Vec<f64> {
        (0..2000).map(|i| 100.0 + (i as f64 / 90.0).sin() * 10.0 + i as f64 * 0.01).collect()
    }

    #[test]
    fn single_sma_hourly_equals_v9() {
        let data = market(&wave(), |i| 100.0 + (i as f64 / 200.0).sin() * 5.0);
        let p = TradingParameters {
            v13_n: 1.0, v13_k: 1.0, v13_base_hours: 72.0, v13_check_hours: 1.0,
            v8_sma_days: 3.0, v8_band: 0.01, v9_btc_sma_days: 2.0, v9_btc_band: 0.005,
            ..Default::default()
        };
        let a = TrendMultiSmaVoteStrategy.run_simulation(&data, &p);
        let b = TrendBtcV9Strategy::optimized().run_simulation(&data, &p);
        assert_eq!(a.total_trades, b.total_trades);
        assert!((a.total_return - b.total_return).abs() < 1e-9);
    }

    #[test]
    fn vote_holds_in_uptrend_and_exits_in_downtrend() {
        let mut p: Vec<f64> = vec![100.0; 600];
        p.extend((1..=600).map(|i| 100.0 + i as f64 * 0.1));
        let up = market(&p, |i| 100.0 + i as f64);
        p.extend((1..=1200).map(|i| 160.0 - i as f64 * 0.1));
        let down = market(&p, |i| 100.0 + i as f64);
        let params = TradingParameters {
            v13_n: 3.0, v13_base_hours: 24.0, v13_ratio: 2.0, v13_k: 2.0, v13_check_hours: 1.0,
            v8_band: 0.0, v9_btc_sma_days: 2.0, v9_btc_band: 0.0,
            ..Default::default()
        };
        assert_eq!(TrendMultiSmaVoteStrategy.run_simulation(&up, &params).last_position, 1);
        assert_eq!(TrendMultiSmaVoteStrategy.run_simulation(&down, &params).last_position, 0);
    }

    #[test]
    fn check_interval_reduces_trades() {
        let data = market(&wave(), |i| 100.0 + i as f64);
        let base = TradingParameters { v13_n: 1.0, v13_k: 1.0, v13_base_hours: 24.0, v8_band: 0.0, v9_btc_sma_days: 2.0, v9_btc_band: 0.0, ..Default::default() };
        let hourly = TrendMultiSmaVoteStrategy.run_simulation(&data, &TradingParameters { v13_check_hours: 1.0, ..base.clone() });
        let daily = TrendMultiSmaVoteStrategy.run_simulation(&data, &TradingParameters { v13_check_hours: 24.0, ..base });
        assert!(daily.total_trades <= hourly.total_trades);
    }
}
