use crate::core::signals::{PositionState, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};

use super::enhanced_adaptive::{latest_signal, simulate, EnhancedAdaptiveStrategy, V5Opts};
use super::Strategy;

/// V5.1 EnhancedAdaptive 계열 — V5 상태머신에 과적합 완화 수정을 적용한 버전.
///
///   * 거래량 임계값 = `vol / SMA(vol, v3_volume_lookback)` 배수 (`v51_*_vr_lo/hi`).
///     절대량 임계값은 기간마다 거래량 수준이 달라 IS/OOS에서 의미가 바뀐다.
///   * urgent buy도 `set_volume` 갱신, 고정 손절·최대 보유는 min_hold 이전에도 판정.
///   * RSI 보간을 선형으로 고정(pow 제거) → 탐색 차원 V5 46 → 31.
///
/// 같은 구조체가 V8 후보(ATR 청산 / 느린 국면 RSI)도 표현한다 — 로직 본체는 V5와
/// 공유(`enhanced_adaptive::simulate`)하고 `V5Opts`만 다르다.
pub struct EnhancedAdaptiveV51Strategy {
    name: &'static str,
    description: &'static str,
    opts: V5Opts,
}

impl EnhancedAdaptiveV51Strategy {
    pub fn v51() -> Self {
        Self {
            name: "Enhanced Adaptive (V5.1)",
            description: "V5 + relative volume, linear RSI interpolation, urgent-buy set_volume fix, early hard exits",
            opts: Self::V51_OPTS,
        }
    }

    /// V5.1의 본체 옵션 (상대 거래량 + urgent set_volume 수정 + 조기 손절).
    pub const V51_OPTS: V5Opts = V5Opts {
        relative: true,
        fix_urgent_set_volume: true,
        early_exits: true,
        atr_exits: false,
        regime_period: 0,
    };

    /// V5.1 파라미터 공간(배수·선형) + 임의 본체 옵션. 워크포워드 후보 생성용.
    pub fn variant(name: &'static str, opts: V5Opts) -> Self {
        Self { name, description: "V5.1 parameter space with custom body options", opts }
    }
}

/// V5.1 파라미터를 V5 본체가 읽는 필드에 매핑: 배수 임계값을 v3 거래량 자리에
/// 넣고, 모든 pow를 1.0(선형)으로 고정한다.
fn to_v5_params(p: &TradingParameters) -> TradingParameters {
    let mut q = p.clone();
    q.v3_urgent_buy_volume_lo = p.v51_urgent_buy_vr_lo;
    q.v3_urgent_buy_volume_hi = p.v51_urgent_buy_vr_hi;
    q.v3_buy_volume_lo = p.v51_buy_vr_lo;
    q.v3_buy_volume_hi = p.v51_buy_vr_hi;
    q.v3_sell_volume_lo = p.v51_sell_vr_lo;
    q.v3_sell_volume_hi = p.v51_sell_vr_hi;
    for pow in [
        &mut q.v3_urgent_buy_volume_pow, &mut q.v3_buy_volume_pow, &mut q.v3_buy_price_drop_pow,
        &mut q.v3_buy_decay_pow, &mut q.v3_buy_wait_pow, &mut q.v3_sell_stop_loss_pow,
        &mut q.v3_sell_profit_pow, &mut q.v3_sell_volume_pow, &mut q.v3_sell_decay_pow,
        &mut q.v3_sell_fixed_sl_pow, &mut q.v3_sell_max_hold_pow, &mut q.v5_buy_psy_hour_pow,
        &mut q.v5_buy_psy_day_pow, &mut q.v5_sell_psy_hour_pow, &mut q.v5_sell_psy_day_pow,
    ] {
        *pow = 1.0;
    }
    q
}

impl Strategy for EnhancedAdaptiveV51Strategy {
    fn name(&self) -> &str {
        self.name
    }

    fn description(&self) -> &str {
        self.description
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        simulate(data, &to_v5_params(params), &self.opts)
    }

    fn get_latest_signal(
        &self,
        data: &[MarketData],
        params: &TradingParameters,
        position: &PositionState,
    ) -> TradingSignal {
        latest_signal(data, &to_v5_params(params), position, &self.opts)
    }

    fn parameter_ranges(&self) -> Vec<ParameterRange> {
        let mut ranges: Vec<ParameterRange> = vec![
            ParameterRange { name: "v51_urgent_buy_vr_lo".into(), min: 1.5, max: 20.0, step: 0.25 },
            ParameterRange { name: "v51_urgent_buy_vr_hi".into(), min: 1.5, max: 20.0, step: 0.25 },
            ParameterRange { name: "v51_buy_vr_lo".into(), min: 1.0, max: 10.0, step: 0.1 },
            ParameterRange { name: "v51_buy_vr_hi".into(), min: 1.0, max: 10.0, step: 0.1 },
            ParameterRange { name: "v51_sell_vr_lo".into(), min: 1.0, max: 10.0, step: 0.1 },
            ParameterRange { name: "v51_sell_vr_hi".into(), min: 1.0, max: 10.0, step: 0.1 },
            ParameterRange { name: "v3_volume_lookback".into(), min: 12.0, max: 240.0, step: 12.0 },
        ];
        ranges.extend(EnhancedAdaptiveStrategy.parameter_ranges().into_iter().filter(|r| {
            !r.name.ends_with("_pow")
                && !matches!(
                    r.name.as_str(),
                    "v3_urgent_buy_volume_lo" | "v3_urgent_buy_volume_hi"
                        | "v3_buy_volume_lo" | "v3_buy_volume_hi"
                        | "v3_sell_volume_lo" | "v3_sell_volume_hi"
                )
        }));
        if self.opts.atr_exits {
            ranges.push(ParameterRange { name: "v6_atr_stop_mult".into(), min: 0.0, max: 8.0, step: 0.1 });
            ranges.push(ParameterRange { name: "v6_atr_trail_mult".into(), min: 0.0, max: 12.0, step: 0.1 });
        }
        ranges
    }
}
