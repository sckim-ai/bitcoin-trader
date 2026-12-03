use crate::core::optimizer::{get_parameter, set_parameter};
use crate::core::signals::{PositionState, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};

use super::enhanced_adaptive::EnhancedAdaptiveStrategy;
use super::Strategy;

/// V5.2 — V5에서 설계변수를 줄인 버전 (매매 로직은 V5 그대로).
///
/// 2026-10-27 변수 진단(tests/v5_param_study.rs): `v3_buy_wait_*`는 결과를 전혀 바꾸지 않았고
/// (`buy_po`가 다른 판단에 쓰이지 않음), 나머지 임계값의 RSI 보간(lo/hi/pow)은 학습 수익만 올리고
/// 다음 구간에는 도움이 안 됐다.
///   * `flat = true`  — RSI 적응 제거: 임계값마다 `*_lo` 하나만 최적화, `*_hi = *_lo` (46 → 15개)
///   * `flat = false` — 곡선 제거: `*_pow = 1` 고정, lo/hi는 최적화 (46 → 29개)
pub struct EnhancedAdaptiveV52Strategy {
    pub flat: bool,
}

const DEAD: &[&str] = &["v3_buy_wait_lo", "v3_buy_wait_hi", "v3_buy_wait_pow"];

fn groups() -> Vec<String> {
    EnhancedAdaptiveStrategy
        .parameter_ranges()
        .into_iter()
        .filter_map(|r| r.name.strip_suffix("_lo").map(str::to_string))
        .filter(|g| g != "v3_buy_wait")
        .collect()
}

impl EnhancedAdaptiveV52Strategy {
    fn reduce(&self, params: &TradingParameters) -> TradingParameters {
        let mut p = params.clone();
        for g in groups() {
            if self.flat {
                let lo = get_parameter(&p, &format!("{g}_lo"));
                set_parameter(&mut p, &format!("{g}_hi"), lo);
            } else {
                set_parameter(&mut p, &format!("{g}_pow"), 1.0);
            }
        }
        p
    }
}

impl Strategy for EnhancedAdaptiveV52Strategy {
    fn name(&self) -> &str {
        if self.flat { "Enhanced Adaptive V5.2 (flat)" } else { "Enhanced Adaptive V5.2 (linear)" }
    }

    fn description(&self) -> &str {
        "V5 logic with fewer design variables (no RSI interpolation, or linear interpolation)"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        EnhancedAdaptiveStrategy.run_simulation(data, &self.reduce(params))
    }

    fn get_latest_signal(&self, data: &[MarketData], params: &TradingParameters, position: &PositionState) -> TradingSignal {
        EnhancedAdaptiveStrategy.get_latest_signal(data, &self.reduce(params), position)
    }

    fn parameter_ranges(&self) -> Vec<ParameterRange> {
        let all = EnhancedAdaptiveStrategy.parameter_ranges();
        let find = |n: &str| all.iter().find(|r| r.name == n).cloned();
        all.iter()
            .filter(|r| !DEAD.contains(&r.name.as_str()))
            .filter_map(|r| {
                let g = r.name.strip_suffix("_lo").or_else(|| r.name.strip_suffix("_hi")).or_else(|| r.name.strip_suffix("_pow"));
                match (g, self.flat) {
                    (None, _) => Some(r.clone()),
                    // 단일 값: lo·hi 범위의 합집합
                    (Some(g), true) if r.name.ends_with("_lo") => {
                        let hi = find(&format!("{g}_hi")).unwrap_or_else(|| r.clone());
                        Some(ParameterRange { name: r.name.clone(), min: r.min.min(hi.min), max: r.max.max(hi.max), step: r.step })
                    }
                    (Some(_), true) => None,
                    (Some(_), false) if r.name.ends_with("_pow") => None,
                    (Some(_), false) => Some(r.clone()),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_counts() {
        let v5 = EnhancedAdaptiveStrategy.parameter_ranges().len();
        let flat = EnhancedAdaptiveV52Strategy { flat: true }.parameter_ranges();
        let lin = EnhancedAdaptiveV52Strategy { flat: false }.parameter_ranges();
        assert_eq!(v5, 47); // fee 포함
        assert_eq!(flat.len(), 16, "임계값 14 + min_hold + fee");
        assert_eq!(lin.len(), 30, "lo/hi 28 + min_hold + fee");
        assert!(flat.iter().all(|r| !r.name.ends_with("_hi") && !r.name.contains("buy_wait")));
    }

    #[test]
    fn flat_sets_hi_to_lo_and_linear_sets_pow_one() {
        let p = TradingParameters::default();
        let f = EnhancedAdaptiveV52Strategy { flat: true }.reduce(&p);
        assert_eq!(f.v3_sell_profit_hi, p.v3_sell_profit_lo);
        let l = EnhancedAdaptiveV52Strategy { flat: false }.reduce(&p);
        assert_eq!(l.v3_sell_profit_pow, 1.0);
        assert_eq!(l.v3_sell_profit_hi, p.v3_sell_profit_hi);
    }
}
