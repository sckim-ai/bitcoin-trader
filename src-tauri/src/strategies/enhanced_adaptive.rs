use crate::core::engine::push_signal;
use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradeRecord, TradingParameters};
use std::collections::HashMap;

use super::Strategy;

/// V5 EnhancedAdaptive — verbatim port of legacy C#
/// `EnhancedAdaptiveStrategy.cs::RunSimulation`.
///
/// V5 = V3 RegimeAdaptive + PsyHour AND PsyDay dual confirmation:
///   * Buy confirm: `vol < set_volume*buy_decay && psy_hour < bph && psy_day < bpd`
///   * Sell confirm: `vol < set_volume*sell_decay && psy_hour > sph && psy_day > spd`
///   * All other logic (urgent buy, fixed SL, max hold, volume cutoff, urgent
///     sell, bar-by-bar returns) is identical to V3.
///
/// V5 does NOT use `v3_buy_psy_*` — those are replaced by `v5_buy_psy_hour_*`
/// and `v5_buy_psy_day_*`. V3 sell-side had no PSY filter; V5 adds one.
pub struct EnhancedAdaptiveStrategy;

fn rsi_param(rsi: f64, lo: f64, hi: f64, pow: f64) -> f64 {
    let t = ((rsi - 20.0) / 60.0).clamp(0.0, 1.0);
    let t_pow = if pow > 0.0 { t.powf(pow) } else { t };
    lo + (hi - lo) * t_pow
}

fn safe_rsi(rsi: f64) -> f64 {
    if rsi > 0.0 { rsi } else { 50.0 }
}

impl Strategy for EnhancedAdaptiveStrategy {
    fn name(&self) -> &str {
        "Enhanced Adaptive (V5)"
    }

    fn description(&self) -> &str {
        "V3 RSI-adaptive state machine + PsyHour AND PsyDay dual confirmation (legacy C# parity)"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        simulate(data, params, &V5Opts::default())
    }

    fn get_latest_signal(
        &self,
        data: &[MarketData],
        params: &TradingParameters,
        position: &PositionState,
    ) -> TradingSignal {
        latest_signal(data, params, position, &V5Opts::default())
    }

    fn parameter_ranges(&self) -> Vec<ParameterRange> {
        // V5 shares all V3 buy/sell/misc ranges EXCEPT v3_buy_psy_* (replaced
        // by v5_buy_psy_hour/day_*). Adds 12 dual-PSY ranges.
        vec![
            ParameterRange { name: "v3_urgent_buy_volume_lo".into(), min: 500.0, max: 100000.0, step: 500.0 },
            ParameterRange { name: "v3_urgent_buy_volume_hi".into(), min: 1000.0, max: 200000.0, step: 1000.0 },
            ParameterRange { name: "v3_urgent_buy_volume_pow".into(), min: 0.1, max: 5.0, step: 0.1 },
            ParameterRange { name: "v3_buy_volume_lo".into(), min: 100.0, max: 50000.0, step: 100.0 },
            ParameterRange { name: "v3_buy_volume_hi".into(), min: 500.0, max: 100000.0, step: 500.0 },
            ParameterRange { name: "v3_buy_volume_pow".into(), min: 0.1, max: 5.0, step: 0.1 },
            ParameterRange { name: "v3_buy_price_drop_lo".into(), min: 0.9, max: 1.1, step: 0.005 },
            ParameterRange { name: "v3_buy_price_drop_hi".into(), min: 0.9, max: 1.1, step: 0.005 },
            ParameterRange { name: "v3_buy_price_drop_pow".into(), min: 0.1, max: 5.0, step: 0.1 },
            ParameterRange { name: "v3_buy_decay_lo".into(), min: 0.01, max: 0.5, step: 0.005 },
            ParameterRange { name: "v3_buy_decay_hi".into(), min: 0.01, max: 0.5, step: 0.005 },
            ParameterRange { name: "v3_buy_decay_pow".into(), min: 0.1, max: 5.0, step: 0.1 },
            ParameterRange { name: "v3_buy_wait_lo".into(), min: 10.0, max: 1000.0, step: 10.0 },
            ParameterRange { name: "v3_buy_wait_hi".into(), min: 10.0, max: 1000.0, step: 10.0 },
            ParameterRange { name: "v3_buy_wait_pow".into(), min: 0.1, max: 5.0, step: 0.1 },
            ParameterRange { name: "v3_sell_stop_loss_lo".into(), min: 0.5, max: 1.0, step: 0.005 },
            ParameterRange { name: "v3_sell_stop_loss_hi".into(), min: 0.5, max: 1.0, step: 0.005 },
            ParameterRange { name: "v3_sell_stop_loss_pow".into(), min: 0.1, max: 5.0, step: 0.1 },
            ParameterRange { name: "v3_sell_profit_lo".into(), min: 1.0, max: 2.0, step: 0.005 },
            ParameterRange { name: "v3_sell_profit_hi".into(), min: 1.0, max: 2.0, step: 0.005 },
            ParameterRange { name: "v3_sell_profit_pow".into(), min: 0.1, max: 5.0, step: 0.1 },
            ParameterRange { name: "v3_sell_volume_lo".into(), min: 100.0, max: 50000.0, step: 100.0 },
            ParameterRange { name: "v3_sell_volume_hi".into(), min: 500.0, max: 100000.0, step: 500.0 },
            ParameterRange { name: "v3_sell_volume_pow".into(), min: 0.1, max: 5.0, step: 0.1 },
            ParameterRange { name: "v3_sell_decay_lo".into(), min: 0.01, max: 0.5, step: 0.005 },
            ParameterRange { name: "v3_sell_decay_hi".into(), min: 0.01, max: 0.5, step: 0.005 },
            ParameterRange { name: "v3_sell_decay_pow".into(), min: 0.1, max: 5.0, step: 0.1 },
            ParameterRange { name: "v3_sell_fixed_sl_lo".into(), min: 0.01, max: 0.3, step: 0.005 },
            ParameterRange { name: "v3_sell_fixed_sl_hi".into(), min: 0.01, max: 0.3, step: 0.005 },
            ParameterRange { name: "v3_sell_fixed_sl_pow".into(), min: 0.1, max: 5.0, step: 0.1 },
            ParameterRange { name: "v3_sell_max_hold_lo".into(), min: 10.0, max: 1000.0, step: 10.0 },
            ParameterRange { name: "v3_sell_max_hold_hi".into(), min: 10.0, max: 1000.0, step: 10.0 },
            ParameterRange { name: "v3_sell_max_hold_pow".into(), min: 0.1, max: 5.0, step: 0.1 },
            ParameterRange { name: "v3_fee_rate".into(), min: 0.0, max: 0.005, step: 0.0001 },
            ParameterRange { name: "v3_min_hold_bars".into(), min: 1.0, max: 48.0, step: 1.0 },
            // V5 dual-PSY
            ParameterRange { name: "v5_buy_psy_hour_lo".into(), min: -0.3, max: 0.3, step: 0.01 },
            ParameterRange { name: "v5_buy_psy_hour_hi".into(), min: -0.4, max: 0.2, step: 0.01 },
            ParameterRange { name: "v5_buy_psy_hour_pow".into(), min: 0.2, max: 5.0, step: 0.1 },
            ParameterRange { name: "v5_buy_psy_day_lo".into(), min: -0.3, max: 0.4, step: 0.01 },
            ParameterRange { name: "v5_buy_psy_day_hi".into(), min: -0.4, max: 0.3, step: 0.01 },
            ParameterRange { name: "v5_buy_psy_day_pow".into(), min: 0.2, max: 5.0, step: 0.1 },
            ParameterRange { name: "v5_sell_psy_hour_lo".into(), min: -0.3, max: 0.3, step: 0.01 },
            ParameterRange { name: "v5_sell_psy_hour_hi".into(), min: -0.2, max: 0.4, step: 0.01 },
            ParameterRange { name: "v5_sell_psy_hour_pow".into(), min: 0.2, max: 5.0, step: 0.1 },
            ParameterRange { name: "v5_sell_psy_day_lo".into(), min: -0.3, max: 0.3, step: 0.01 },
            ParameterRange { name: "v5_sell_psy_day_hi".into(), min: -0.2, max: 0.4, step: 0.01 },
            ParameterRange { name: "v5_sell_psy_day_pow".into(), min: 0.2, max: 5.0, step: 0.1 },
        ]
    }
}

/// V5 본체 동작 옵션 — 부품별 독립 플래그. 기본값(전부 끔)이 레거시 V5와 동일한 결과를 낸다.
/// 워크포워드 벤치마크가 부품 하나씩 켜고 끄며 기여도를 측정할 수 있게 공개한다.
#[derive(Debug, Clone, Copy, Default)]
pub struct V5Opts {
    /// 거래량 임계값 비교에 절대량 대신 `vol / SMA(vol, v3_volume_lookback)` 배수 사용
    /// (호출자가 v3_*_volume_lo/hi 자리에 배수 임계값을 넣어 넘긴다 — V5.1).
    pub relative: bool,
    /// urgent buy도 `set_volume`을 갱신 (V5는 이전 거래의 낡은 값을 손절·decay에 사용).
    pub fix_urgent_set_volume: bool,
    /// 고정 손절·최대 보유를 `min_hold_bars` 이전에도 판정.
    pub early_exits: bool,
    /// ATR 손절(`v6_atr_stop_mult`)·트레일링(`v6_atr_trail_mult`)을 매 봉 판정 (0 = 그 항목 끔).
    pub atr_exits: bool,
    /// 임계값 보간에 쓰는 RSI 기간(시간봉). 0이면 지표 RSI(14) — 시간봉 14개는 국면보다
    /// 단기 노이즈에 가까워, 느린 RSI(예: 336 = 14일)로 국면을 판단하는 후보.
    pub regime_period: usize,
}

/// V5 파라미터 공간(절대 거래량·pow 포함) 그대로 본체 옵션만 바꾼 V5 변형.
/// 워크포워드 실험과 V8 정의에 쓴다. ATR 청산을 켜면 `v6_atr_*_mult` 범위가 추가된다.
pub struct EnhancedAdaptiveVariant {
    name: &'static str,
    opts: V5Opts,
}

impl EnhancedAdaptiveVariant {
    pub const fn new(name: &'static str, opts: V5Opts) -> Self {
        Self { name, opts }
    }
}

impl Strategy for EnhancedAdaptiveVariant {
    fn name(&self) -> &str {
        self.name
    }

    fn description(&self) -> &str {
        "V5 dual-PSY state machine with optional regime RSI / fixes / ATR exits"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        simulate(data, params, &self.opts)
    }

    fn get_latest_signal(
        &self,
        data: &[MarketData],
        params: &TradingParameters,
        position: &PositionState,
    ) -> TradingSignal {
        latest_signal(data, params, position, &self.opts)
    }

    fn parameter_ranges(&self) -> Vec<ParameterRange> {
        let mut ranges = EnhancedAdaptiveStrategy.parameter_ranges();
        if self.opts.atr_exits {
            ranges.push(ParameterRange { name: "v6_atr_stop_mult".into(), min: 0.0, max: 8.0, step: 0.1 });
            ranges.push(ParameterRange { name: "v6_atr_trail_mult".into(), min: 0.0, max: 12.0, step: 0.1 });
        }
        ranges
    }
}

/// V5 본체 (V5 / V5.1 / V5 변형이 `opts`만 바꿔 공유).
pub(crate) fn simulate(data: &[MarketData], params: &TradingParameters, opts: &V5Opts) -> SimulationResult {
    let relative = opts.relative;
    let mut result = SimulationResult::default();
    if data.len() < 30 {
        return result;
    }

    let mut position: i32 = 0;
    let mut previous_position: i32 = 0;
    let mut buy_price: f64 = 0.0;
    let mut set_volume: f64 = 0.0;
    let mut buy_sign: i32 = 0;
    let mut sell_sign: i32 = 0;
    let mut buy_po: i32 = 0;
    let mut sell_po: i32 = 0;
    let mut highest_since_buy: f64 = 0.0;
    let mut hold_bars: i32 = 0;
    let mut entry_rsi: f64 = 50.0;

    let mut market_returns: Vec<f64> = Vec::new();
    let mut strategy_returns: Vec<f64> = Vec::new();

    let mut buy_index: usize = 0;
    let mut buy_signal_str = String::new();
    let mut wins: usize = 0;
    let mut sum_wins: f64 = 0.0;
    let mut sum_losses: f64 = 0.0;
    let mut consecutive_losses: usize = 0;
    let mut max_consecutive_losses: usize = 0;
    let mut trade_returns: Vec<f64> = Vec::new();

    let mut prev_signal_type = String::from("ready");

    // V5.1: 직전 lookback봉 평균 대비 거래량 배수. 평균이 쌓이기 전 초반 봉은 0(신호 없음).
    let vol_ratio: Vec<f64> = if relative {
        let lb = params.v3_volume_lookback.max(1) as usize;
        let mut sum = 0.0;
        (0..data.len())
            .map(|i| {
                let r = if i >= lb && sum > 0.0 { data[i].candle.volume / (sum / lb as f64) } else { 0.0 };
                sum += data[i].candle.volume;
                if i >= lb {
                    sum -= data[i - lb].candle.volume;
                }
                r
            })
            .collect()
    } else {
        Vec::new()
    };

    let regime_rsi: Vec<f64> = if opts.regime_period > 0 {
        let closes: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
        crate::core::indicators::calc_rsi(&closes, opts.regime_period)
    } else {
        Vec::new()
    };

    for i in 1..data.len() {
        let current = &data[i];
        let previous = &data[i - 1];
        let current_rsi = safe_rsi(if opts.regime_period > 0 { regime_rsi[i] } else { current.indicators.rsi });
        let mut skip_exec = false;

        if position == 0 {
            let urgent_buy_vol = rsi_param(
                current_rsi, params.v3_urgent_buy_volume_lo,
                params.v3_urgent_buy_volume_hi, params.v3_urgent_buy_volume_pow,
            );
            let buy_ready_vol = rsi_param(
                current_rsi, params.v3_buy_volume_lo,
                params.v3_buy_volume_hi, params.v3_buy_volume_pow,
            );
            let buy_price_drop = rsi_param(
                current_rsi, params.v3_buy_price_drop_lo,
                params.v3_buy_price_drop_hi, params.v3_buy_price_drop_pow,
            );
            let buy_decay = rsi_param(
                current_rsi, params.v3_buy_decay_lo,
                params.v3_buy_decay_hi, params.v3_buy_decay_pow,
            );
            // V5 diff: dual PSY thresholds instead of V3's single buy_psy
            let buy_psy_hour = rsi_param(
                current_rsi, params.v5_buy_psy_hour_lo,
                params.v5_buy_psy_hour_hi, params.v5_buy_psy_hour_pow,
            );
            let buy_psy_day = rsi_param(
                current_rsi, params.v5_buy_psy_day_lo,
                params.v5_buy_psy_day_hi, params.v5_buy_psy_day_pow,
            );
            let buy_wait_max = rsi_param(
                current_rsi, params.v3_buy_wait_lo,
                params.v3_buy_wait_hi, params.v3_buy_wait_pow,
            ) as i32;

            let vol = current.candle.volume;
            // 임계값과 비교할 거래량 — V5는 절대량, V5.1은 평균 대비 배수.
            let sig = if relative { vol_ratio[i] } else { vol };
            let cls = current.candle.close;
            let prev_close = previous.candle.close;
            let psy_hour = current.indicators.psy_hour;
            let psy_day = current.indicators.psy_day;

            if sig > urgent_buy_vol && prev_close * buy_price_drop > cls {
                buy_sign = 3;
                buy_signal_str = "v5_urgent_buy".into();
                result.buy_signals += 1;
                if opts.fix_urgent_set_volume {
                    set_volume = vol;
                }
            } else {
                if sig > buy_ready_vol && prev_close * buy_price_drop > cls {
                    buy_sign = 1;
                    buy_po = 0;
                    set_volume = vol;
                    result.buy_signals += 1;
                    skip_exec = true;
                } else if buy_sign == 1 {
                    buy_po += 1;
                    if buy_po < buy_wait_max && sig > buy_ready_vol {
                        buy_po = 0;
                    } else if vol < set_volume * buy_decay
                        && psy_hour < buy_psy_hour
                        && psy_day < buy_psy_day
                    {
                        buy_sign = 2;
                        buy_signal_str = "v5_dual_psy_buy".into();
                    }
                }
            }

            if !skip_exec && (buy_sign == 2 || buy_sign == 3) {
                buy_price = cls;
                position = 1;
                buy_sign = 0;
                highest_since_buy = cls;
                hold_bars = 0;
                entry_rsi = current_rsi;
                buy_index = i;
            }
        } else if position == 1 {
            hold_bars += 1;
            if current.candle.close > highest_since_buy {
                highest_since_buy = current.candle.close;
            }

            let fixed_sl = rsi_param(
                entry_rsi, params.v3_sell_fixed_sl_lo,
                params.v3_sell_fixed_sl_hi, params.v3_sell_fixed_sl_pow,
            );
            let max_hold = rsi_param(
                entry_rsi, params.v3_sell_max_hold_lo,
                params.v3_sell_max_hold_hi, params.v3_sell_max_hold_pow,
            ) as i32;
            // V5.1: 고정 손절·최대 보유는 min_hold 이전에도 판정 (V5는 min_hold 동안 무방비).
            let atr = current.indicators.atr;
            let atr_exit = opts.atr_exits
                && atr > 0.0
                && ((params.v6_atr_stop_mult > 0.0
                    && current.candle.close < buy_price - atr * params.v6_atr_stop_mult)
                    || (params.v6_atr_trail_mult > 0.0
                        && current.candle.close < highest_since_buy - atr * params.v6_atr_trail_mult));
            let early_exit = atr_exit
                || (opts.early_exits
                    && ((fixed_sl > 0.0 && current.candle.close < buy_price * (1.0 - fixed_sl))
                        || (max_hold > 0 && hold_bars > max_hold)));

            if hold_bars >= params.v3_min_hold_bars || early_exit {
                let stop_loss_price = rsi_param(
                    entry_rsi, params.v3_sell_stop_loss_lo,
                    params.v3_sell_stop_loss_hi, params.v3_sell_stop_loss_pow,
                );
                let sell_profit = rsi_param(
                    entry_rsi, params.v3_sell_profit_lo,
                    params.v3_sell_profit_hi, params.v3_sell_profit_pow,
                );
                let sell_ready_vol = rsi_param(
                    entry_rsi, params.v3_sell_volume_lo,
                    params.v3_sell_volume_hi, params.v3_sell_volume_pow,
                );
                let sell_decay = rsi_param(
                    entry_rsi, params.v3_sell_decay_lo,
                    params.v3_sell_decay_hi, params.v3_sell_decay_pow,
                );
                // V5 diff: dual PSY thresholds for sell confirm
                let sell_psy_hour = rsi_param(
                    entry_rsi, params.v5_sell_psy_hour_lo,
                    params.v5_sell_psy_hour_hi, params.v5_sell_psy_hour_pow,
                );
                let sell_psy_day = rsi_param(
                    entry_rsi, params.v5_sell_psy_day_lo,
                    params.v5_sell_psy_day_hi, params.v5_sell_psy_day_pow,
                );

                let vol = current.candle.volume;
                let sig = if relative { vol_ratio[i] } else { vol };
                let cls = current.candle.close;
                let prev_close = previous.candle.close;
                let psy_hour = current.indicators.psy_hour;
                let psy_day = current.indicators.psy_day;

                if fixed_sl > 0.0 && cls < buy_price * (1.0 - fixed_sl) {
                    sell_sign = 2;
                }
                if max_hold > 0 && hold_bars > max_hold {
                    sell_sign = 2;
                }
                if atr_exit {
                    sell_sign = 2;
                }
                if vol > set_volume * 1.0 && cls < buy_price * stop_loss_price {
                    sell_sign = 2;
                }
                if sig > sell_ready_vol * 2.0 && cls > buy_price * sell_profit {
                    sell_sign = 3;
                    skip_exec = true;
                }

                if !skip_exec {
                    if sell_sign == 3 && sig > sell_ready_vol {
                        sell_sign = 2;
                    }
                    if sell_sign == 0 && sig > sell_ready_vol && prev_close * 1.0 < cls {
                        sell_sign = 1;
                        sell_po = 0;
                        skip_exec = true;
                    }
                    if !skip_exec && sell_sign == 1 {
                        sell_po += 1;
                        if sell_po < 168 && sig > sell_ready_vol {
                            sell_po = 0;
                        } else if vol < set_volume * sell_decay
                            && psy_hour > sell_psy_hour
                            && psy_day > sell_psy_day
                        {
                            sell_sign = 2;
                        }
                    }
                }

                if !skip_exec && sell_sign == 2 {
                    let sell_price = cls;
                    let pnl_pct = (sell_price - buy_price) / buy_price;
                    trade_returns.push(pnl_pct);
                    if pnl_pct > 0.0 {
                        wins += 1;
                        sum_wins += pnl_pct;
                        consecutive_losses = 0;
                    } else {
                        sum_losses += pnl_pct.abs();
                        consecutive_losses += 1;
                        if consecutive_losses > max_consecutive_losses {
                            max_consecutive_losses = consecutive_losses;
                        }
                    }
                    result.trades.push(TradeRecord {
                        buy_index,
                        sell_index: i,
                        buy_price,
                        sell_price,
                        pnl_pct,
                        hold_bars,
                        buy_signal: buy_signal_str.clone(),
                        sell_signal: "v5_sell".into(),
                        buy_timestamp: data[buy_index].candle.timestamp.to_rfc3339(),
                        sell_timestamp: current.candle.timestamp.to_rfc3339(),
                        side: "long".into(),
                        weight: 1.0,
                    });
                    result.sell_signals += 1;

                    position = 0;
                    sell_sign = 0;
                    highest_since_buy = 0.0;
                    hold_bars = 0;
                }
            }
        }

        if i > 10 {
            let daily_return = (current.candle.close - previous.candle.close)
                / previous.candle.close;
            market_returns.push(daily_return);

            let mut bar_return = previous_position as f64 * daily_return;
            if previous_position == 0 && position == 1 {
                bar_return -= params.v3_fee_rate;
            }
            if previous_position == 1 && position == 0 {
                bar_return -= params.v3_fee_rate;
            }
            strategy_returns.push(bar_return);
        }

        push_signal(
            &mut result.signal_log,
            &mut prev_signal_type,
            i, data, position, buy_sign, sell_sign, previous_position,
        );

        previous_position = position;
    }

    let cumulative_product: f64 = strategy_returns.iter().map(|r| 1.0 + r).product();
    let total_return = cumulative_product - 1.0;
    let market_product: f64 = market_returns.iter().map(|r| 1.0 + r).product();
    let market_return = market_product - 1.0;

    let days = {
        let first = data[0].candle.timestamp;
        let last = data[data.len() - 1].candle.timestamp;
        let d = (last - first).num_seconds() as f64 / 86400.0;
        if d <= 0.0 { 1.0 } else { d }
    };
    let annual_return = (1.0 + total_return).powf(365.0 / days) - 1.0;

    let sharpe = if strategy_returns.len() > 1 {
        let mean: f64 = strategy_returns.iter().sum::<f64>() / strategy_returns.len() as f64;
        let variance = strategy_returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>()
            / strategy_returns.len() as f64;
        let std = variance.sqrt();
        if std > 0.0 { mean / std * (365.0_f64 * 24.0).sqrt() } else { 0.0 }
    } else { 0.0 };

    let downside: Vec<f64> = strategy_returns.iter().copied().filter(|r| *r < 0.0).collect();
    let sortino = if downside.len() > 1 {
        let mean: f64 = strategy_returns.iter().sum::<f64>() / strategy_returns.len() as f64;
        let downside_std = (downside.iter().map(|r| r * r).sum::<f64>() / downside.len() as f64).sqrt();
        if downside_std > 0.0 { mean / downside_std * (365.0_f64 * 24.0).sqrt() } else { 0.0 }
    } else { 0.0 };

    let mut peak = 1.0_f64;
    let mut max_dd = 0.0_f64;
    let mut cum = 1.0_f64;
    for r in &strategy_returns {
        cum *= 1.0 + r;
        if cum > peak { peak = cum; }
        let dd = (peak - cum) / peak;
        if dd > max_dd { max_dd = dd; }
    }

    let total_trades = result.trades.len();
    result.total_trades = total_trades;
    result.total_return = total_return * 100.0;
    result.market_return = market_return * 100.0;
    result.annual_return = annual_return * 100.0;
    result.max_drawdown = max_dd * 100.0;
    result.max_consecutive_losses = max_consecutive_losses;
    if total_trades > 0 {
        result.win_rate = wins as f64 / total_trades as f64 * 100.0;
        result.avg_trade_return = trade_returns.iter().sum::<f64>() / total_trades as f64 * 100.0;
    }
    result.profit_factor = if sum_losses > 0.0 {
        sum_wins / sum_losses
    } else if sum_wins > 0.0 { f64::INFINITY } else { 0.0 };
    result.sharpe_ratio = sharpe;
    result.sortino_ratio = sortino;
    result.calmar_ratio = if max_dd > 0.0 { annual_return / max_dd } else { 0.0 };

    result.last_position = position;
    result.last_buy_price = buy_price;
    result.last_set_volume = set_volume;
    result.last_hold_bars = hold_bars;
    result.last_entry_rsi = entry_rsi;
    result.last_highest_since_buy = highest_since_buy;
    result.last_signal_type = if position == 1 { "holding".into() } else { "idle".into() };

    result
}

/// 마지막 봉 포함/제외 두 번 시뮬레이션해 최신 매수·매도 전환을 판정 (V5/V5.1 공용).
pub(crate) fn latest_signal(
    data: &[MarketData],
    params: &TradingParameters,
    position: &PositionState,
    opts: &V5Opts,
) -> TradingSignal {
    if data.len() < 3 {
        return TradingSignal {
            signal_type: SignalType::Hold,
            confidence: None,
            metadata: HashMap::new(),
        };
    }
    let prev = simulate(&data[..data.len() - 1], params, opts);
    let full = simulate(data, params, opts);

    let signal_type = if position.position == 0 {
        if full.last_position == 1 && prev.last_position == 0 {
            SignalType::Buy
        } else if full.total_trades > prev.total_trades && full.last_position == 1 {
            SignalType::Buy
        } else {
            SignalType::Hold
        }
    } else if full.total_trades > prev.total_trades && full.last_position == 0 {
        SignalType::Sell
    } else {
        SignalType::Hold
    };

    TradingSignal {
        signal_type,
        confidence: None,
        metadata: HashMap::new(),
    }
}
