use crate::core::signals::{PositionState, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};

use super::Strategy;

/// 실험용 — 전략 시뮬레이션의 수수료를 고정값으로 덮어쓴다.
/// 옵티마이저는 `v3_fee_rate`를 고정 파라미터(0.05%)로 두므로, 평가 비용(수수료 + 슬리피지 = 편도 0.1%)과
/// 최적화 비용이 어긋나 잦은 매매 전략이 과도한 거래로 쏠린다(2026-10-28 발견). 이를 맞추기 위한 래퍼.
pub struct FeeOverride<S: Strategy> {
    pub inner: S,
    pub fee: f64,
    pub name: &'static str,
}

impl<S: Strategy> FeeOverride<S> {
    fn with_fee(&self, p: &TradingParameters) -> TradingParameters {
        TradingParameters { v3_fee_rate: self.fee, v31_fee_rate: self.fee, ..p.clone() }
    }
}

impl<S: Strategy> Strategy for FeeOverride<S> {
    fn name(&self) -> &str {
        self.name
    }

    fn description(&self) -> &str {
        self.inner.description()
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        self.inner.run_simulation(data, &self.with_fee(params))
    }

    fn get_latest_signal(&self, data: &[MarketData], params: &TradingParameters, position: &PositionState) -> TradingSignal {
        self.inner.get_latest_signal(data, &self.with_fee(params), position)
    }

    fn parameter_ranges(&self) -> Vec<ParameterRange> {
        self.inner.parameter_ranges()
    }
}
