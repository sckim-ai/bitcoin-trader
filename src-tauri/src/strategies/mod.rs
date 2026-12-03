pub mod enhanced_adaptive;
pub mod combined_v58;
pub mod enhanced_adaptive_v51;
pub mod hybrid_adaptive_v6;
pub mod predictive_v7;
pub mod regime_adaptive;
pub mod regime_adaptive_v31;
pub mod trend_band_v8;
pub mod trend_btc_v9;
pub mod trend_bollinger;
pub mod trend_multi_sma;
pub mod trend_bbvol;
pub mod ml_signal;

use crate::core::signals::{PositionState, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use std::collections::HashMap;

pub trait Strategy: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult;
    fn get_latest_signal(
        &self,
        data: &[MarketData],
        params: &TradingParameters,
        position: &PositionState,
    ) -> TradingSignal;
    fn parameter_ranges(&self) -> Vec<ParameterRange>;
}

pub struct StrategyRegistry {
    strategies: HashMap<String, Box<dyn Strategy>>,
}

impl StrategyRegistry {
    pub fn new() -> Self {
        let mut registry = Self {
            strategies: HashMap::new(),
        };
        registry.register("V3", Box::new(regime_adaptive::RegimeAdaptiveStrategy));
        registry.register(
            "V3.1",
            Box::new(regime_adaptive_v31::RegimeAdaptiveV31Strategy),
        );
        registry.register("V5", Box::new(enhanced_adaptive::EnhancedAdaptiveStrategy));
        registry.register(
            "V5.1",
            Box::new(enhanced_adaptive_v51::EnhancedAdaptiveV51Strategy::v51()),
        );
        registry.register("V6", Box::new(hybrid_adaptive_v6::HybridAdaptiveV6Strategy));
        registry.register("V7", Box::new(predictive_v7::PredictiveV7Strategy));
        registry.register("V8", Box::new(trend_band_v8::TrendBandV8Strategy::new()));
        registry.register("V9", Box::new(trend_btc_v9::TrendBtcV9Strategy::optimized()));
        registry.register("V9-BB", Box::new(trend_bollinger::TrendBollingerStrategy));
        registry.register("V13-Vote", Box::new(trend_multi_sma::TrendMultiSmaVoteStrategy));
        registry.register("V14", Box::new(trend_bbvol::TrendBbVolStrategy));
        registry.register("V15-ML", Box::new(ml_signal::MlSignalStrategy));
        registry
    }

    pub fn register(&mut self, key: &str, strategy: Box<dyn Strategy>) {
        self.strategies.insert(key.to_string(), strategy);
    }

    pub fn get(&self, key: &str) -> Option<&dyn Strategy> {
        self.strategies.get(key).map(|s| s.as_ref())
    }

    pub fn list(&self) -> Vec<(&str, &str, Vec<ParameterRange>)> {
        let mut items: Vec<(&str, &str, Vec<ParameterRange>)> = self
            .strategies
            .iter()
            .map(|(k, v)| (k.as_str(), v.name(), v.parameter_ranges()))
            .collect();
        items.sort_by_key(|(k, _, _)| k.to_string());
        items
    }
}

impl Default for StrategyRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod registry_v7_tests {
    use super::StrategyRegistry;

    #[test]
    fn v7_registered_and_listed() {
        let reg = StrategyRegistry::new();
        assert!(reg.get("V7").is_some(), "V7 not registered");
        let names: Vec<&str> = reg.list().iter().map(|(k, _, _)| *k).collect();
        assert!(names.contains(&"V7"));
        let ranges = reg.get("V7").unwrap().parameter_ranges();
        let pnames: Vec<&str> = ranges.iter().map(|r| r.name.as_str()).collect();
        assert!(pnames.contains(&"v7_train_ratio"));
        assert!(pnames.contains(&"v7_prob_threshold"));
        assert!(pnames.contains(&"v7_l2_reg"));
    }
}
