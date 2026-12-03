use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use std::collections::HashMap;

use super::enhanced_adaptive::EnhancedAdaptiveStrategy;
use super::trend_band_v8::{latest_by_position, positions_from_trades, result_from_positions, TrendBandV8Strategy};
use super::Strategy;

/// V5와 V8의 보유 신호를 결합하는 방식.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombineMode {
    /// V8 추세가 상승일 때만 V5 포지션 허용 (V5 AND V8) — V5의 하락장 손실 차단.
    Gate,
    /// 둘 중 하나라도 보유면 보유 (V5 OR V8) — 추세는 V8, 짧은 반등·투매 받기는 V5.
    Union,
}

/// V5+8 — V5(듀얼 PSY 상태머신)와 V8(밴드 추세)을 각각 시뮬레이션한 뒤 봉별 보유 신호를
/// 결합해 단일 포지션으로 운용한다. 파라미터는 V5 + V8 전부(동시 최적화).
pub struct CombinedV58Strategy {
    pub mode: CombineMode,
}

impl CombinedV58Strategy {
    fn positions(&self, data: &[MarketData], params: &TradingParameters) -> Vec<bool> {
        let v5 = positions_from_trades(data.len(), &EnhancedAdaptiveStrategy.run_simulation(data, params));
        let v8 = TrendBandV8Strategy::new().positions(data, params);
        v5.iter()
            .zip(&v8)
            .map(|(&a, &b)| match self.mode {
                CombineMode::Gate => a && b,
                CombineMode::Union => a || b,
            })
            .collect()
    }
}

impl Strategy for CombinedV58Strategy {
    fn name(&self) -> &str {
        match self.mode {
            CombineMode::Gate => "V5+8 Gate (V5 AND trend)",
            CombineMode::Union => "V5+8 Union (V5 OR trend)",
        }
    }

    fn description(&self) -> &str {
        "V5 dual-PSY entries combined with V8 trend-band position (gate or union)"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        result_from_positions(data, &self.positions(data, params), params.v3_fee_rate, "v58_buy", "v58_sell")
    }

    fn get_latest_signal(
        &self,
        data: &[MarketData],
        params: &TradingParameters,
        position: &PositionState,
    ) -> TradingSignal {
        if data.len() < 3 {
            return TradingSignal { signal_type: SignalType::Hold, confidence: None, metadata: HashMap::new() };
        }
        let prev = self.run_simulation(&data[..data.len() - 1], params);
        let full = self.run_simulation(data, params);
        latest_by_position(&prev, &full, position)
    }

    fn parameter_ranges(&self) -> Vec<ParameterRange> {
        let mut r = EnhancedAdaptiveStrategy.parameter_ranges();
        r.extend(TrendBandV8Strategy::new().parameter_ranges().into_iter().filter(|x| x.name != "v3_fee_rate"));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::trading::TradeRecord;

    #[test]
    fn positions_from_trades_marks_held_bars_and_open_tail() {
        let mut r = SimulationResult::default();
        r.trades.push(TradeRecord {
            buy_index: 2, sell_index: 5, buy_price: 1.0, sell_price: 1.0, pnl_pct: 0.0, hold_bars: 3,
            buy_signal: String::new(), sell_signal: String::new(), buy_timestamp: String::new(), sell_timestamp: String::new(),
            side: "long".into(),
            weight: 1.0,
        });
        r.last_position = 1;
        r.last_hold_bars = 1; // 끝에서 두 번째 봉(8)에 매수
        let p = positions_from_trades(10, &r);
        assert_eq!(p, vec![false, false, true, true, true, false, false, false, true, true]);
    }
}
