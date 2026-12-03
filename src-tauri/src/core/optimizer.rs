use crate::models::config::{OptimizerConfig, ParameterRange};
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use crate::strategies::Strategy;
use chrono::Datelike;
use rand::Rng;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Individual {
    pub objectives: Vec<f64>,
    pub rank: usize,
    pub crowding_distance: f64,
    pub domination_count: usize,
    pub dominated_solutions: Vec<usize>,
    pub constraint_violation: f64,
    pub parameters: TradingParameters,
    /// Full snapshot of every metric the SimulationResult produced — not
    /// just the ones selected as objectives. Lets the UI show all columns
    /// (total_return, win_rate, max_drawdown, profit_factor, sharpe_ratio,
    /// sortino_ratio, total_trades) even if the run only optimised two.
    pub metrics: HashMap<String, f64>,
}

impl Individual {
    pub fn new(params: TradingParameters) -> Self {
        Self {
            objectives: Vec::new(),
            rank: 0,
            crowding_distance: 0.0,
            domination_count: 0,
            dominated_solutions: Vec::new(),
            constraint_violation: 0.0,
            parameters: params,
            metrics: HashMap::new(),
        }
    }
}

/// Per-generation snapshot emitted via callback so callers (Tauri event
/// bus, DB writer, tests) can react at each step.
#[derive(Debug, Clone)]
pub struct GenerationResult<'a> {
    pub generation: usize,
    pub total_generations: usize,
    pub best_return: f64,
    pub best_win_rate: f64,
    pub front_size: usize,
    /// Reference to the current Pareto front (rank 0) for realtime
    /// rendering. Borrow is short — callback must not retain across calls.
    pub front: &'a [Individual],
    /// 이번 세대 인구 전체 (front 포함, `rank`로 구분) — UI의 전체 해 표시용.
    pub population: &'a [Individual],
}

pub struct Nsga2Optimizer {
    pub config: OptimizerConfig,
}

// ─── get/set parameter by name ───

pub fn get_parameter(params: &TradingParameters, name: &str) -> f64 {
    match name {
        "v3_urgent_buy_volume_lo" => params.v3_urgent_buy_volume_lo,
        "v3_urgent_buy_volume_hi" => params.v3_urgent_buy_volume_hi,
        "v3_urgent_buy_volume_pow" => params.v3_urgent_buy_volume_pow,
        "v3_buy_volume_lo" => params.v3_buy_volume_lo,
        "v3_buy_volume_hi" => params.v3_buy_volume_hi,
        "v3_buy_volume_pow" => params.v3_buy_volume_pow,
        "v3_buy_price_drop_lo" => params.v3_buy_price_drop_lo,
        "v3_buy_price_drop_hi" => params.v3_buy_price_drop_hi,
        "v3_buy_price_drop_pow" => params.v3_buy_price_drop_pow,
        "v3_buy_decay_lo" => params.v3_buy_decay_lo,
        "v3_buy_decay_hi" => params.v3_buy_decay_hi,
        "v3_buy_decay_pow" => params.v3_buy_decay_pow,
        "v3_buy_psy_lo" => params.v3_buy_psy_lo,
        "v3_buy_psy_hi" => params.v3_buy_psy_hi,
        "v3_buy_psy_pow" => params.v3_buy_psy_pow,
        "v3_buy_wait_lo" => params.v3_buy_wait_lo,
        "v3_buy_wait_hi" => params.v3_buy_wait_hi,
        "v3_buy_wait_pow" => params.v3_buy_wait_pow,
        "v3_sell_stop_loss_lo" => params.v3_sell_stop_loss_lo,
        "v3_sell_stop_loss_hi" => params.v3_sell_stop_loss_hi,
        "v3_sell_stop_loss_pow" => params.v3_sell_stop_loss_pow,
        "v3_sell_profit_lo" => params.v3_sell_profit_lo,
        "v3_sell_profit_hi" => params.v3_sell_profit_hi,
        "v3_sell_profit_pow" => params.v3_sell_profit_pow,
        "v3_sell_volume_lo" => params.v3_sell_volume_lo,
        "v3_sell_volume_hi" => params.v3_sell_volume_hi,
        "v3_sell_volume_pow" => params.v3_sell_volume_pow,
        "v3_sell_decay_lo" => params.v3_sell_decay_lo,
        "v3_sell_decay_hi" => params.v3_sell_decay_hi,
        "v3_sell_decay_pow" => params.v3_sell_decay_pow,
        "v3_sell_fixed_sl_lo" => params.v3_sell_fixed_sl_lo,
        "v3_sell_fixed_sl_hi" => params.v3_sell_fixed_sl_hi,
        "v3_sell_fixed_sl_pow" => params.v3_sell_fixed_sl_pow,
        "v3_sell_max_hold_lo" => params.v3_sell_max_hold_lo,
        "v3_sell_max_hold_hi" => params.v3_sell_max_hold_hi,
        "v3_sell_max_hold_pow" => params.v3_sell_max_hold_pow,
        "v3_fee_rate" => params.v3_fee_rate,
        "v3_min_hold_bars" => params.v3_min_hold_bars as f64,
        "v3_volume_lookback" => params.v3_volume_lookback as f64,
        "v5_buy_psy_hour_lo" => params.v5_buy_psy_hour_lo,
        "v5_buy_psy_hour_hi" => params.v5_buy_psy_hour_hi,
        "v5_buy_psy_hour_pow" => params.v5_buy_psy_hour_pow,
        "v5_buy_psy_day_lo" => params.v5_buy_psy_day_lo,
        "v5_buy_psy_day_hi" => params.v5_buy_psy_day_hi,
        "v5_buy_psy_day_pow" => params.v5_buy_psy_day_pow,
        "v5_sell_psy_hour_lo" => params.v5_sell_psy_hour_lo,
        "v5_sell_psy_hour_hi" => params.v5_sell_psy_hour_hi,
        "v5_sell_psy_hour_pow" => params.v5_sell_psy_hour_pow,
        "v5_sell_psy_day_lo" => params.v5_sell_psy_day_lo,
        "v5_sell_psy_day_hi" => params.v5_sell_psy_day_hi,
        "v5_sell_psy_day_pow" => params.v5_sell_psy_day_pow,
        "v31_urgent_buy_tv_lo" => params.v31_urgent_buy_tv_lo,
        "v31_urgent_buy_tv_hi" => params.v31_urgent_buy_tv_hi,
        "v31_urgent_buy_tv_pow" => params.v31_urgent_buy_tv_pow,
        "v31_buy_tv_lo" => params.v31_buy_tv_lo,
        "v31_buy_tv_hi" => params.v31_buy_tv_hi,
        "v31_buy_tv_pow" => params.v31_buy_tv_pow,
        "v31_buy_price_drop_lo" => params.v31_buy_price_drop_lo,
        "v31_buy_price_drop_hi" => params.v31_buy_price_drop_hi,
        "v31_buy_price_drop_pow" => params.v31_buy_price_drop_pow,
        "v31_buy_decay_lo" => params.v31_buy_decay_lo,
        "v31_buy_decay_hi" => params.v31_buy_decay_hi,
        "v31_buy_decay_pow" => params.v31_buy_decay_pow,
        "v31_buy_psy_lo" => params.v31_buy_psy_lo,
        "v31_buy_psy_hi" => params.v31_buy_psy_hi,
        "v31_buy_psy_pow" => params.v31_buy_psy_pow,
        "v31_buy_wait_lo" => params.v31_buy_wait_lo,
        "v31_buy_wait_hi" => params.v31_buy_wait_hi,
        "v31_buy_wait_pow" => params.v31_buy_wait_pow,
        "v31_sell_stop_loss_lo" => params.v31_sell_stop_loss_lo,
        "v31_sell_stop_loss_hi" => params.v31_sell_stop_loss_hi,
        "v31_sell_stop_loss_pow" => params.v31_sell_stop_loss_pow,
        "v31_sell_profit_lo" => params.v31_sell_profit_lo,
        "v31_sell_profit_hi" => params.v31_sell_profit_hi,
        "v31_sell_profit_pow" => params.v31_sell_profit_pow,
        "v31_sell_tv_lo" => params.v31_sell_tv_lo,
        "v31_sell_tv_hi" => params.v31_sell_tv_hi,
        "v31_sell_tv_pow" => params.v31_sell_tv_pow,
        "v31_sell_decay_lo" => params.v31_sell_decay_lo,
        "v31_sell_decay_hi" => params.v31_sell_decay_hi,
        "v31_sell_decay_pow" => params.v31_sell_decay_pow,
        "v31_sell_fixed_sl_lo" => params.v31_sell_fixed_sl_lo,
        "v31_sell_fixed_sl_hi" => params.v31_sell_fixed_sl_hi,
        "v31_sell_fixed_sl_pow" => params.v31_sell_fixed_sl_pow,
        "v31_sell_max_hold_lo" => params.v31_sell_max_hold_lo,
        "v31_sell_max_hold_hi" => params.v31_sell_max_hold_hi,
        "v31_sell_max_hold_pow" => params.v31_sell_max_hold_pow,
        "v31_fee_rate" => params.v31_fee_rate,
        "v31_min_hold_bars" => params.v31_min_hold_bars as f64,
        "v31_volume_lookback" => params.v31_volume_lookback as f64,
        "v31_cutoff_tv_mult" => params.v31_cutoff_tv_mult,
        "v31_urgent_sell_tv_mult" => params.v31_urgent_sell_tv_mult,
        "v31_sell_ready_price_rise" => params.v31_sell_ready_price_rise,
        "v31_sell_wait_max" => params.v31_sell_wait_max as f64,
        "v6_atr_stop_mult" => params.v6_atr_stop_mult,
        "v6_atr_trail_mult" => params.v6_atr_trail_mult,
        "v6_min_adx" => params.v6_min_adx,
        "v7_train_ratio" => params.v7_train_ratio,
        "v7_prob_threshold" => params.v7_prob_threshold,
        "v7_l2_reg" => params.v7_l2_reg,
        "v51_urgent_buy_vr_lo" => params.v51_urgent_buy_vr_lo,
        "v51_urgent_buy_vr_hi" => params.v51_urgent_buy_vr_hi,
        "v51_buy_vr_lo" => params.v51_buy_vr_lo,
        "v51_buy_vr_hi" => params.v51_buy_vr_hi,
        "v51_sell_vr_lo" => params.v51_sell_vr_lo,
        "v51_sell_vr_hi" => params.v51_sell_vr_hi,
        "v8_sma_days" => params.v8_sma_days,
        "v8_band" => params.v8_band,
        "v8_slope_days" => params.v8_slope_days,
        "v8_band_exit" => params.v8_band_exit,
        "v8_check_hours" => params.v8_check_hours,
        "v8_confirm_hours" => params.v8_confirm_hours,
        "v8_ema" => params.v8_ema,
        "v8_stop_loss" => params.v8_stop_loss,
        "v8_trail" => params.v8_trail,
        "v8_cooldown_hours" => params.v8_cooldown_hours,
        "v9_btc_sma_days" => params.v9_btc_sma_days,
        "v9_btc_band" => params.v9_btc_band,
        "v8_bb_k_in" => params.v8_bb_k_in,
        "v8_bb_k_out" => params.v8_bb_k_out,
        "v13_n" => params.v13_n,
        "v13_base_hours" => params.v13_base_hours,
        "v13_ratio" => params.v13_ratio,
        "v13_k" => params.v13_k,
        "v13_check_hours" => params.v13_check_hours,
        "v14_bb_hours" => params.v14_bb_hours,
        "v14_vol_lb" => params.v14_vol_lb,
        "v14_bv_k" => params.v14_bv_k,
        "v14_bv_n" => params.v14_bv_n,
        "v14_bz" => params.v14_bz,
        "v14_bz_dir" => params.v14_bz_dir,
        "v14_bz_n" => params.v14_bz_n,
        "v14_b_mode" => params.v14_b_mode,
        "v14_b_win" => params.v14_b_win,
        "v14_sv_k" => params.v14_sv_k,
        "v14_sv_n" => params.v14_sv_n,
        "v14_sz" => params.v14_sz,
        "v14_sz_n" => params.v14_sz_n,
        "v14_sz_exit" => params.v14_sz_exit,
        "v14_s_mode" => params.v14_s_mode,
        "v14_s_win" => params.v14_s_win,
        "v14_sl" => params.v14_sl,
        "v14_max_hold" => params.v14_max_hold,
        "v15_in" => params.v15_in,
        "v15_out" => params.v15_out,
        "v15_short" => params.v15_short,
        "v15_short_in" => params.v15_short_in,
        "v15_short_out" => params.v15_short_out,
        "v15_short_size" => params.v15_short_size,
        "v15_borrow_fee_day" => params.v15_borrow_fee_day,
        "v15_short_max_days" => params.v15_short_max_days,
        _ => 0.0,
    }
}

pub fn set_parameter(params: &mut TradingParameters, name: &str, value: f64) {
    match name {
        "v3_urgent_buy_volume_lo" => params.v3_urgent_buy_volume_lo = value,
        "v3_urgent_buy_volume_hi" => params.v3_urgent_buy_volume_hi = value,
        "v3_urgent_buy_volume_pow" => params.v3_urgent_buy_volume_pow = value,
        "v3_buy_volume_lo" => params.v3_buy_volume_lo = value,
        "v3_buy_volume_hi" => params.v3_buy_volume_hi = value,
        "v3_buy_volume_pow" => params.v3_buy_volume_pow = value,
        "v3_buy_price_drop_lo" => params.v3_buy_price_drop_lo = value,
        "v3_buy_price_drop_hi" => params.v3_buy_price_drop_hi = value,
        "v3_buy_price_drop_pow" => params.v3_buy_price_drop_pow = value,
        "v3_buy_decay_lo" => params.v3_buy_decay_lo = value,
        "v3_buy_decay_hi" => params.v3_buy_decay_hi = value,
        "v3_buy_decay_pow" => params.v3_buy_decay_pow = value,
        "v3_buy_psy_lo" => params.v3_buy_psy_lo = value,
        "v3_buy_psy_hi" => params.v3_buy_psy_hi = value,
        "v3_buy_psy_pow" => params.v3_buy_psy_pow = value,
        "v3_buy_wait_lo" => params.v3_buy_wait_lo = value,
        "v3_buy_wait_hi" => params.v3_buy_wait_hi = value,
        "v3_buy_wait_pow" => params.v3_buy_wait_pow = value,
        "v3_sell_stop_loss_lo" => params.v3_sell_stop_loss_lo = value,
        "v3_sell_stop_loss_hi" => params.v3_sell_stop_loss_hi = value,
        "v3_sell_stop_loss_pow" => params.v3_sell_stop_loss_pow = value,
        "v3_sell_profit_lo" => params.v3_sell_profit_lo = value,
        "v3_sell_profit_hi" => params.v3_sell_profit_hi = value,
        "v3_sell_profit_pow" => params.v3_sell_profit_pow = value,
        "v3_sell_volume_lo" => params.v3_sell_volume_lo = value,
        "v3_sell_volume_hi" => params.v3_sell_volume_hi = value,
        "v3_sell_volume_pow" => params.v3_sell_volume_pow = value,
        "v3_sell_decay_lo" => params.v3_sell_decay_lo = value,
        "v3_sell_decay_hi" => params.v3_sell_decay_hi = value,
        "v3_sell_decay_pow" => params.v3_sell_decay_pow = value,
        "v3_sell_fixed_sl_lo" => params.v3_sell_fixed_sl_lo = value,
        "v3_sell_fixed_sl_hi" => params.v3_sell_fixed_sl_hi = value,
        "v3_sell_fixed_sl_pow" => params.v3_sell_fixed_sl_pow = value,
        "v3_sell_max_hold_lo" => params.v3_sell_max_hold_lo = value,
        "v3_sell_max_hold_hi" => params.v3_sell_max_hold_hi = value,
        "v3_sell_max_hold_pow" => params.v3_sell_max_hold_pow = value,
        "v3_fee_rate" => params.v3_fee_rate = value,
        // 정수 파라미터: truncation(`as i32`) 대신 반올림. NSGA-II는 연속 공간에서
        // 섭동하므로 3.9 → 3(trunc)처럼 음의 편향이 생기는 걸 방지. 3.9 → 4(round).
        "v3_min_hold_bars" => params.v3_min_hold_bars = value.round() as i32,
        "v3_volume_lookback" => params.v3_volume_lookback = value.round() as i32,
        "v5_buy_psy_hour_lo" => params.v5_buy_psy_hour_lo = value,
        "v5_buy_psy_hour_hi" => params.v5_buy_psy_hour_hi = value,
        "v5_buy_psy_hour_pow" => params.v5_buy_psy_hour_pow = value,
        "v5_buy_psy_day_lo" => params.v5_buy_psy_day_lo = value,
        "v5_buy_psy_day_hi" => params.v5_buy_psy_day_hi = value,
        "v5_buy_psy_day_pow" => params.v5_buy_psy_day_pow = value,
        "v5_sell_psy_hour_lo" => params.v5_sell_psy_hour_lo = value,
        "v5_sell_psy_hour_hi" => params.v5_sell_psy_hour_hi = value,
        "v5_sell_psy_hour_pow" => params.v5_sell_psy_hour_pow = value,
        "v5_sell_psy_day_lo" => params.v5_sell_psy_day_lo = value,
        "v5_sell_psy_day_hi" => params.v5_sell_psy_day_hi = value,
        "v5_sell_psy_day_pow" => params.v5_sell_psy_day_pow = value,
        "v31_urgent_buy_tv_lo" => params.v31_urgent_buy_tv_lo = value,
        "v31_urgent_buy_tv_hi" => params.v31_urgent_buy_tv_hi = value,
        "v31_urgent_buy_tv_pow" => params.v31_urgent_buy_tv_pow = value,
        "v31_buy_tv_lo" => params.v31_buy_tv_lo = value,
        "v31_buy_tv_hi" => params.v31_buy_tv_hi = value,
        "v31_buy_tv_pow" => params.v31_buy_tv_pow = value,
        "v31_buy_price_drop_lo" => params.v31_buy_price_drop_lo = value,
        "v31_buy_price_drop_hi" => params.v31_buy_price_drop_hi = value,
        "v31_buy_price_drop_pow" => params.v31_buy_price_drop_pow = value,
        "v31_buy_decay_lo" => params.v31_buy_decay_lo = value,
        "v31_buy_decay_hi" => params.v31_buy_decay_hi = value,
        "v31_buy_decay_pow" => params.v31_buy_decay_pow = value,
        "v31_buy_psy_lo" => params.v31_buy_psy_lo = value,
        "v31_buy_psy_hi" => params.v31_buy_psy_hi = value,
        "v31_buy_psy_pow" => params.v31_buy_psy_pow = value,
        "v31_buy_wait_lo" => params.v31_buy_wait_lo = value,
        "v31_buy_wait_hi" => params.v31_buy_wait_hi = value,
        "v31_buy_wait_pow" => params.v31_buy_wait_pow = value,
        "v31_sell_stop_loss_lo" => params.v31_sell_stop_loss_lo = value,
        "v31_sell_stop_loss_hi" => params.v31_sell_stop_loss_hi = value,
        "v31_sell_stop_loss_pow" => params.v31_sell_stop_loss_pow = value,
        "v31_sell_profit_lo" => params.v31_sell_profit_lo = value,
        "v31_sell_profit_hi" => params.v31_sell_profit_hi = value,
        "v31_sell_profit_pow" => params.v31_sell_profit_pow = value,
        "v31_sell_tv_lo" => params.v31_sell_tv_lo = value,
        "v31_sell_tv_hi" => params.v31_sell_tv_hi = value,
        "v31_sell_tv_pow" => params.v31_sell_tv_pow = value,
        "v31_sell_decay_lo" => params.v31_sell_decay_lo = value,
        "v31_sell_decay_hi" => params.v31_sell_decay_hi = value,
        "v31_sell_decay_pow" => params.v31_sell_decay_pow = value,
        "v31_sell_fixed_sl_lo" => params.v31_sell_fixed_sl_lo = value,
        "v31_sell_fixed_sl_hi" => params.v31_sell_fixed_sl_hi = value,
        "v31_sell_fixed_sl_pow" => params.v31_sell_fixed_sl_pow = value,
        "v31_sell_max_hold_lo" => params.v31_sell_max_hold_lo = value,
        "v31_sell_max_hold_hi" => params.v31_sell_max_hold_hi = value,
        "v31_sell_max_hold_pow" => params.v31_sell_max_hold_pow = value,
        "v31_fee_rate" => params.v31_fee_rate = value,
        "v31_min_hold_bars" => params.v31_min_hold_bars = value.round() as i32,
        "v31_volume_lookback" => params.v31_volume_lookback = value.round() as i32,
        "v31_cutoff_tv_mult" => params.v31_cutoff_tv_mult = value,
        "v31_urgent_sell_tv_mult" => params.v31_urgent_sell_tv_mult = value,
        "v31_sell_ready_price_rise" => params.v31_sell_ready_price_rise = value,
        "v31_sell_wait_max" => params.v31_sell_wait_max = value.round() as i32,
        "v6_atr_stop_mult" => params.v6_atr_stop_mult = value,
        "v6_atr_trail_mult" => params.v6_atr_trail_mult = value,
        "v6_min_adx" => params.v6_min_adx = value,
        "v7_train_ratio" => params.v7_train_ratio = value,
        "v7_prob_threshold" => params.v7_prob_threshold = value,
        "v7_l2_reg" => params.v7_l2_reg = value,
        "v51_urgent_buy_vr_lo" => params.v51_urgent_buy_vr_lo = value,
        "v51_urgent_buy_vr_hi" => params.v51_urgent_buy_vr_hi = value,
        "v51_buy_vr_lo" => params.v51_buy_vr_lo = value,
        "v51_buy_vr_hi" => params.v51_buy_vr_hi = value,
        "v51_sell_vr_lo" => params.v51_sell_vr_lo = value,
        "v51_sell_vr_hi" => params.v51_sell_vr_hi = value,
        "v8_sma_days" => params.v8_sma_days = value,
        "v8_band" => params.v8_band = value,
        "v8_slope_days" => params.v8_slope_days = value,
        "v8_band_exit" => params.v8_band_exit = value,
        "v8_check_hours" => params.v8_check_hours = value,
        "v8_confirm_hours" => params.v8_confirm_hours = value,
        "v8_ema" => params.v8_ema = value,
        "v8_stop_loss" => params.v8_stop_loss = value,
        "v8_trail" => params.v8_trail = value,
        "v8_cooldown_hours" => params.v8_cooldown_hours = value,
        "v9_btc_sma_days" => params.v9_btc_sma_days = value,
        "v9_btc_band" => params.v9_btc_band = value,
        "v8_bb_k_in" => params.v8_bb_k_in = value,
        "v8_bb_k_out" => params.v8_bb_k_out = value,
        "v13_n" => params.v13_n = value,
        "v13_base_hours" => params.v13_base_hours = value,
        "v13_ratio" => params.v13_ratio = value,
        "v13_k" => params.v13_k = value,
        "v13_check_hours" => params.v13_check_hours = value,
        "v14_bb_hours" => params.v14_bb_hours = value,
        "v14_vol_lb" => params.v14_vol_lb = value,
        "v14_bv_k" => params.v14_bv_k = value,
        "v14_bv_n" => params.v14_bv_n = value,
        "v14_bz" => params.v14_bz = value,
        "v14_bz_dir" => params.v14_bz_dir = value,
        "v14_bz_n" => params.v14_bz_n = value,
        "v14_b_mode" => params.v14_b_mode = value,
        "v14_b_win" => params.v14_b_win = value,
        "v14_sv_k" => params.v14_sv_k = value,
        "v14_sv_n" => params.v14_sv_n = value,
        "v14_sz" => params.v14_sz = value,
        "v14_sz_n" => params.v14_sz_n = value,
        "v14_sz_exit" => params.v14_sz_exit = value,
        "v14_s_mode" => params.v14_s_mode = value,
        "v14_s_win" => params.v14_s_win = value,
        "v14_sl" => params.v14_sl = value,
        "v14_max_hold" => params.v14_max_hold = value,
        "v15_in" => params.v15_in = value,
        "v15_out" => params.v15_out = value,
        "v15_short" => params.v15_short = value,
        "v15_short_in" => params.v15_short_in = value,
        "v15_short_out" => params.v15_short_out = value,
        "v15_short_size" => params.v15_short_size = value,
        "v15_borrow_fee_day" => params.v15_borrow_fee_day = value,
        "v15_short_max_days" => params.v15_short_max_days = value,
        _ => {}
    }
}

// ─── NSGA-II core functions ───

/// Objective-only dominance (all maximized). Returns 1 if a dominates b,
/// -1 if b dominates a, 0 if neither. Used internally by the constrained
/// variant below.
pub fn dominates(a: &[f64], b: &[f64]) -> i32 {
    let mut a_better = false;
    let mut b_better = false;
    for (va, vb) in a.iter().zip(b.iter()) {
        if va > vb {
            a_better = true;
        } else if vb > va {
            b_better = true;
        }
    }
    if a_better && !b_better {
        1
    } else if b_better && !a_better {
        -1
    } else {
        0
    }
}

/// Deb's constrained-dominance:
///   * feasible ( violation == 0 ) always dominates infeasible
///   * among two infeasible, the lower violation dominates
///   * among two feasible, fall back to objective-only dominance
///
/// This is the fix for the NSGA-II symptom where constraints accumulated
/// via `config.min_trades` / `min_win_rate` were silently ignored —
/// infeasible solutions (e.g. 5-trade 100%-winrate) used to flood the
/// Pareto front because plain objective dominance treated them the same
/// as feasible solutions.
pub fn dominates_constrained(a: &Individual, b: &Individual) -> i32 {
    let a_feasible = a.constraint_violation <= 0.0;
    let b_feasible = b.constraint_violation <= 0.0;
    match (a_feasible, b_feasible) {
        (true, false) => 1,
        (false, true) => -1,
        (false, false) => {
            if a.constraint_violation < b.constraint_violation {
                1
            } else if a.constraint_violation > b.constraint_violation {
                -1
            } else {
                0
            }
        }
        (true, true) => dominates(&a.objectives, &b.objectives),
    }
}

/// Fast non-dominated sort using **constrained dominance**. Returns Vec of
/// fronts, each front is Vec of indices.
pub fn fast_non_dominated_sort(individuals: &[Individual]) -> Vec<Vec<usize>> {
    let n = individuals.len();
    let mut domination_count = vec![0usize; n];
    let mut dominated_by: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut fronts: Vec<Vec<usize>> = Vec::new();
    let mut front0: Vec<usize> = Vec::new();

    for i in 0..n {
        for j in (i + 1)..n {
            let d = dominates_constrained(&individuals[i], &individuals[j]);
            if d == 1 {
                dominated_by[i].push(j);
                domination_count[j] += 1;
            } else if d == -1 {
                dominated_by[j].push(i);
                domination_count[i] += 1;
            }
        }
        if domination_count[i] == 0 {
            front0.push(i);
        }
    }

    fronts.push(front0);

    let mut current_front = 0;
    while !fronts[current_front].is_empty() {
        let mut next_front: Vec<usize> = Vec::new();
        for &i in &fronts[current_front] {
            for &j in &dominated_by[i] {
                domination_count[j] -= 1;
                if domination_count[j] == 0 {
                    next_front.push(j);
                }
            }
        }
        if next_front.is_empty() {
            break;
        }
        fronts.push(next_front);
        current_front += 1;
    }

    fronts
}

/// Calculate crowding distance for a single front.
pub fn calculate_crowding_distance(
    individuals: &mut [Individual],
    front: &[usize],
    num_objectives: usize,
) {
    let n = front.len();
    if n <= 2 {
        for &idx in front {
            individuals[idx].crowding_distance = f64::INFINITY;
        }
        return;
    }

    for &idx in front {
        individuals[idx].crowding_distance = 0.0;
    }

    for m in 0..num_objectives {
        // Sort front indices by objective m
        let mut sorted: Vec<usize> = front.to_vec();
        sorted.sort_by(|&a, &b| {
            individuals[a].objectives[m]
                .partial_cmp(&individuals[b].objectives[m])
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // Boundary gets infinity
        individuals[sorted[0]].crowding_distance = f64::INFINITY;
        individuals[sorted[n - 1]].crowding_distance = f64::INFINITY;

        let obj_min = individuals[sorted[0]].objectives[m];
        let obj_max = individuals[sorted[n - 1]].objectives[m];
        let range = obj_max - obj_min;
        if range <= 0.0 {
            continue;
        }

        for k in 1..(n - 1) {
            let next_val = individuals[sorted[k + 1]].objectives[m];
            let prev_val = individuals[sorted[k - 1]].objectives[m];
            individuals[sorted[k]].crowding_distance += (next_val - prev_val) / range;
        }
    }
}

fn tournament_select(individuals: &[Individual], rng: &mut impl Rng) -> usize {
    let a = rng.gen_range(0..individuals.len());
    let b = rng.gen_range(0..individuals.len());

    // Better rank wins; tie broken by crowding distance
    if individuals[a].rank < individuals[b].rank {
        a
    } else if individuals[b].rank < individuals[a].rank {
        b
    } else if individuals[a].crowding_distance > individuals[b].crowding_distance {
        a
    } else {
        b
    }
}

/// 최적화 대상에서 제외하는 파라미터. 수수료는 시장이 정하는 비용이지 튜닝 손잡이가
/// 아니다 — 범위에 두면 NSGA-II가 0%로 끌어내려 고빈도 해의 수익을 부풀린다.
/// 시뮬레이션 편집기에는 남아야 하므로 strategy의 ranges가 아니라 여기서 거른다.
/// 숏 규모와 이용수수료도 같은 이유로 고정한다 — 규모는 클수록 학습 구간 수익이 커져 상한으로
/// 몰리는 위험 설정이고, 이용수수료는 거래소가 정한다. 숏 규모는 사용자가 지정한 값으로 고정한다(`SHORT_SIZE`).
const FIXED_PARAMS: &[&str] = &["v3_fee_rate", "v31_fee_rate", "v15_short_size", "v15_borrow_fee_day", "v15_short_max_days"];

/// 숏 스위치 파라미터. 이름이 이 접두사로 시작하는 나머지 파라미터는 숏 전용 탐색 변수다.
const SHORT_SWITCH: &str = "v15_short";
/// 숏 규모 파라미터. 숏을 포함하면 지정값 하나로 좁힌 범위로 넣는다.
const SHORT_SIZE: &str = "v15_short_size";

/// NSGA-II가 실제로 탐색하는 파라미터 범위 (`FIXED_PARAMS` 제외, 숏 미포함).
pub fn optimizable_ranges(strategy: &dyn Strategy) -> Vec<ParameterRange> {
    optimizable_ranges_for(strategy, None)
}

/// `optimizable_ranges`에 숏 설정을 반영한 것. `short`는 숏을 포함할 때의 숏 규모, `None`이면 숏 미포함.
/// 숏 스위치(포함 1 / 미포함 0)와 숏 규모는 범위를 한 값으로 좁혀 모든 해가 같은 값을 갖게 하고,
/// 미포함이면 숏 전용 변수는 탐색에서 뺀다. 두 값이 해의 파라미터에 남으므로 해를 시뮬레이션에 적용하면
/// 숏 사용 여부와 규모가 평가 때와 같게 맞춰진다.
pub fn optimizable_ranges_for(strategy: &dyn Strategy, short: Option<f64>) -> Vec<ParameterRange> {
    use crate::strategies::trend_band_v8::MAX_SHORT_SIZE;
    strategy
        .parameter_ranges()
        .into_iter()
        .filter(|r| !FIXED_PARAMS.contains(&r.name.as_str()) || (short.is_some() && r.name == SHORT_SIZE))
        .filter(|r| short.is_some() || r.name == SHORT_SWITCH || !r.name.starts_with(SHORT_SWITCH))
        .map(|mut r| {
            if r.name == SHORT_SWITCH {
                r.min = if short.is_some() { 1.0 } else { 0.0 };
                r.max = r.min;
            }
            if let (true, Some(size)) = (r.name == SHORT_SIZE, short) {
                r.min = size.clamp(r.min, MAX_SHORT_SIZE);
                r.max = r.min;
            }
            r
        })
        .collect()
}

/// 범위로 clamp 후 `step` 그리드에 반올림. 0.98731 같은 초정밀 값으로
/// 학습 구간에 미세조정되는 것을 막아, 넓고 평평한 영역의 해를 찾게 한다.
fn snap(range: &ParameterRange, v: f64) -> f64 {
    let v = v.clamp(range.min, range.max);
    if range.step <= 0.0 {
        return v;
    }
    let snapped = range.min + ((v - range.min) / range.step).round() * range.step;
    // 부동소수 잡음 제거 (0.30000000000000004 → 0.3)
    ((snapped.min(range.max)) * 1e9).round() / 1e9
}

fn random_value(range: &ParameterRange, rng: &mut impl Rng) -> f64 {
    snap(range, rng.gen::<f64>() * (range.max - range.min) + range.min)
}

/// SBX(Simulated Binary Crossover, η=15) — 변수마다 독립적으로 섞는다.
/// 이전 방식(전 변수 공통 alpha 블렌딩)은 자식이 두 부모를 잇는 선분 위에만
/// 생겨 고차원(V5 ≈ 46개)에서 다양성이 빠르게 소실되고 조기 수렴했다.
fn crossover(
    p1: &TradingParameters,
    p2: &TradingParameters,
    ranges: &[ParameterRange],
    rng: &mut impl Rng,
) -> TradingParameters {
    const ETA: f64 = 15.0;
    let mut child = p1.clone();
    for range in ranges {
        let v1 = get_parameter(p1, &range.name);
        let v2 = get_parameter(p2, &range.name);
        let v = if rng.gen::<f64>() < 0.5 || (v1 - v2).abs() < 1e-12 {
            // 이 변수는 교차하지 않고 한쪽 부모 값을 그대로 물려받는다 (uniform).
            if rng.gen::<bool>() { v1 } else { v2 }
        } else {
            let u: f64 = rng.gen();
            let beta = if u <= 0.5 {
                (2.0 * u).powf(1.0 / (ETA + 1.0))
            } else {
                (1.0 / (2.0 * (1.0 - u))).powf(1.0 / (ETA + 1.0))
            };
            let sign = if rng.gen::<bool>() { 1.0 } else { -1.0 };
            0.5 * ((v1 + v2) + sign * beta * (v1 - v2))
        };
        set_parameter(&mut child, &range.name, snap(range, v));
    }
    child
}

/// Polynomial mutation (η=20) — 변수당 `mutation_rate` 확률(0 이하면 1/n).
/// 작은 변화는 자주, 큰 변화는 가끔 일어난다 (이전 균등 섭동은 기본값 0.5에서
/// 범위 ±50% — 사실상 무작위 재추출이라 후반 미세조정이 불가능했다).
/// step 반올림으로 제자리에 돌아오면 한 칸 옮겨 결과가 같은 "헛변이"를 줄인다.
fn mutate(
    params: &mut TradingParameters,
    ranges: &[ParameterRange],
    mutation_rate: f64,
    rng: &mut impl Rng,
) {
    const ETA: f64 = 20.0;
    let prob = if mutation_rate > 0.0 { mutation_rate } else { 1.0 / ranges.len().max(1) as f64 };
    for range in ranges {
        let width = range.max - range.min;
        if width <= 0.0 || rng.gen::<f64>() >= prob {
            continue;
        }
        let x = get_parameter(params, &range.name);
        let u: f64 = rng.gen();
        let mpow = 1.0 / (ETA + 1.0);
        let dq = if u < 0.5 {
            let xy = 1.0 - ((x - range.min) / width).clamp(0.0, 1.0);
            (2.0 * u + (1.0 - 2.0 * u) * xy.powf(ETA + 1.0)).powf(mpow) - 1.0
        } else {
            let xy = 1.0 - ((range.max - x) / width).clamp(0.0, 1.0);
            1.0 - (2.0 * (1.0 - u) + 2.0 * (u - 0.5) * xy.powf(ETA + 1.0)).powf(mpow)
        };
        let mut v = snap(range, x + dq * width);
        if v == x && range.step > 0.0 {
            v = snap(range, x + dq.signum() * range.step);
        }
        set_parameter(params, &range.name, v);
    }
}

/// 모든 파라미터를 범위 폭의 ±`scale` 이내로 동시에 섭동 — 강건성 평가용.
/// 주변만 살짝 바꿔도 수익이 무너지는 "뾰족한 봉우리" 해를 가려낸다.
pub fn perturb(
    params: &TradingParameters,
    ranges: &[ParameterRange],
    scale: f64,
    rng: &mut impl Rng,
) -> TradingParameters {
    let mut p = params.clone();
    for range in ranges {
        let delta = (range.max - range.min) * scale;
        let v = get_parameter(params, &range.name) + (rng.gen::<f64>() * 2.0 - 1.0) * delta;
        set_parameter(&mut p, &range.name, snap(range, v));
    }
    p
}

/// 데이터 기간(일). 월 환산 수익률·OOS 거래 수 제약 환산에 사용.
fn span_days(data: &[MarketData]) -> f64 {
    match (data.first(), data.last()) {
        (Some(a), Some(b)) => {
            ((b.candle.timestamp - a.candle.timestamp).num_seconds() as f64 / 86400.0).max(1.0)
        }
        _ => 1.0,
    }
}

/// 기간 total return(%)을 30.44일 기준 월 복리 수익률(%)로 환산 — 길이가 다른
/// IS/OOS 구간을 같은 잣대로 비교하기 위함.
fn monthly_return(total_return_pct: f64, days: f64) -> f64 {
    let base = 1.0 + total_return_pct / 100.0;
    if base <= 0.0 {
        return -100.0;
    }
    (base.powf(30.44 / days) - 1.0) * 100.0
}

/// 월(UTC) 블록별 수익률(%) — 그 달에 청산된 거래의 순수익(왕복 수수료 차감) 복리.
/// 거래가 없는 달은 0%로 포함해 "쉬는 달"도 분포에 반영한다. 시뮬레이션 1회
/// 결과만 재집계하므로 추가 백테스트 비용이 없다.
fn monthly_block_returns(data: &[MarketData], result: &SimulationResult, fee: f64) -> Vec<f64> {
    if data.is_empty() {
        return Vec::new();
    }
    let month_of = |i: usize| {
        let t = data[i.min(data.len() - 1)].candle.timestamp;
        t.year() * 12 + t.month() as i32
    };
    let start = month_of(0);
    let mut growth = vec![1.0_f64; (month_of(data.len() - 1) - start + 1) as usize];
    for t in &result.trades {
        growth[(month_of(t.sell_index) - start) as usize] *= t.growth(fee);
    }
    growth.into_iter().map(|g| (g - 1.0) * 100.0).collect()
}

/// 정렬된 배열의 분위수 (nearest-rank).
fn quantile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[((sorted.len() - 1) as f64 * q).round() as usize]
}

/// Map objective key to a maximize-always value (invert minimization ones so
/// NSGA-II domination can stay uniform — larger is better for every entry).
/// Reads from the metrics map `evaluate` fills in, so any new metric key
/// (e.g. the `oos_*` pair) becomes selectable as an objective for free.
fn objective_value(name: &str, metrics: &HashMap<String, f64>) -> f64 {
    let raw = metrics.get(name).copied().unwrap_or(0.0);
    match name {
        // Minimization objectives: negate so "higher = better" holds uniformly.
        "max_drawdown" | "oos_max_drawdown" => -raw,
        _ => raw,
    }
}

/// Flatten a SimulationResult into the metrics map under an optional key
/// prefix (`""` for in-sample, `"oos_"` for the out-of-sample window).
/// Non-finite values are clamped to 0.0 — NaN would poison the dominance
/// comparisons, which use `partial_cmp`.
fn insert_metrics(metrics: &mut HashMap<String, f64>, prefix: &str, result: &SimulationResult) {
    let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
    metrics.insert(format!("{prefix}total_return"), finite(result.total_return));
    metrics.insert(format!("{prefix}win_rate"), finite(result.win_rate));
    metrics.insert(format!("{prefix}profit_factor"), finite(result.profit_factor));
    metrics.insert(format!("{prefix}total_trades"), result.total_trades as f64);
    metrics.insert(format!("{prefix}sharpe_ratio"), finite(result.sharpe_ratio));
    metrics.insert(format!("{prefix}sortino_ratio"), finite(result.sortino_ratio));
    // Stored as raw (positive) — only the dominance math negates it.
    metrics.insert(format!("{prefix}max_drawdown"), finite(result.max_drawdown));
}

/// Evaluate one individual. `oos_data` is the out-of-sample window: when
/// present a second simulation runs against it and its metrics land under
/// the `oos_` prefix, making `oos_return` / `oos_win_rate` selectable as
/// NSGA-II objectives. `None` keeps the original single-simulation cost.
/// 평가 구간: `data[from..]`이 성과를 매기는 구간이고 `data[..from]`은 지표 워밍업이다.
/// 워밍업이 없으면 이동평균(최대 200일) 같은 느린 지표가 구간 앞부분에서 계산되지 않아,
/// 짧은 OOS(예: 6개월)에서는 느린 파라미터가 사실상 거래할 수 없었다(2026-10-27 발견).
#[derive(Debug, Clone, Copy)]
pub struct Window<'a> {
    pub data: &'a [MarketData],
    pub from: usize,
}

impl<'a> Window<'a> {
    /// 워밍업 없는 구간 (기존 동작)
    pub fn full(data: &'a [MarketData]) -> Self {
        Self { data, from: 0 }
    }
}

/// 워밍업을 포함해 시뮬레이션한 뒤 평가 구간만의 성과를 돌려준다 (결과, 평가에 쓴 데이터 조각).
/// 거래 기록으로 봉별 보유 상태를 복원해 `[from-1..]`부터 다시 회계한다 — 평가 구간 시작 시점에
/// 이미 보유 중이면 직전 종가에 보유한 상태로 시작한다.
pub fn simulate_window<'a>(strategy: &dyn Strategy, w: Window<'a>, params: &TradingParameters) -> (SimulationResult, &'a [MarketData]) {
    let full = strategy.run_simulation(w.data, params);
    if w.from == 0 || w.from >= w.data.len() {
        return (full, w.data);
    }
    use crate::strategies::trend_band_v8::{result_from_signed, signed_positions_from_trades, ShortTerms};
    let pos = signed_positions_from_trades(w.data.len(), &full);
    let s = w.from - 1;
    let fee = params.v3_fee_rate.max(params.v31_fee_rate);
    let slice = &w.data[s..];
    (result_from_signed(slice, &pos[s..], fee, ShortTerms::of(params), "eval", "eval"), slice)
}

/// 수수료에 슬리피지(편도)를 더한 평가용 파라미터. 저장되는 해의 수수료 값은 바꾸지 않는다.
pub fn with_slippage(params: &TradingParameters, slippage: f64) -> TradingParameters {
    let mut p = params.clone();
    p.v3_fee_rate += slippage;
    p.v31_fee_rate += slippage;
    p
}

fn evaluate(
    individual: &mut Individual,
    is_w: Window,
    oos_w: Option<Window>,
    strategy: &dyn Strategy,
    config: &OptimizerConfig,
) {
    let costed = with_slippage(&individual.parameters, config.slippage);
    let (result, data) = simulate_window(strategy, is_w, &costed);

    // Full metrics map — always populated so the UI can render every
    // objective column regardless of which were selected for NSGA-II.
    insert_metrics(&mut individual.metrics, "", &result);

    // 월별 블록 분포 — "특정 달 하나에 대박을 맞춘 해"를 불리하게 만드는 균형 목적함수.
    // V3.1/V6는 v31_fee_rate를 쓰지만 둘 다 FIXED_PARAMS라 기본값(0.05%)이 같다.
    let mut months = monthly_block_returns(data, &result, costed.v3_fee_rate);
    months.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let positive = months.iter().filter(|r| **r > 0.0).count() as f64;
    individual.metrics.insert("monthly_p25".into(), quantile(&months, 0.25));
    individual.metrics.insert("monthly_median".into(), quantile(&months, 0.5));
    individual
        .metrics
        .insert("monthly_positive".into(), positive / months.len().max(1) as f64 * 100.0);

    // Constraint violation (non-negative). Deb's constrained dominance uses
    // this to treat feasible solutions as strictly better than infeasible.
    let mut violation = 0.0;

    if let Some(ow) = oos_w {
        let (oos_result, oos) = simulate_window(strategy, ow, &costed);
        insert_metrics(&mut individual.metrics, "oos_", &oos_result);
        // `oos_return` is the key the UI exposes — shorter than the
        // prefixed `oos_total_return`, which stays available in the blob.
        let v = individual.metrics["oos_total_return"];
        individual.metrics.insert("oos_return".into(), v);

        // 두 구간 중 약한 쪽의 월 환산 수익 — 이것을 키우면 양쪽이 함께 올라간다.
        let (is_days, oos_days) = (span_days(data), span_days(oos));
        let is_m = monthly_return(individual.metrics["total_return"], is_days);
        let oos_m = monthly_return(individual.metrics["oos_total_return"], oos_days);
        individual.metrics.insert("oos_min_monthly".into(), is_m.min(oos_m));

        // OOS에도 min_trades 적용 (구간 길이 비례 환산). 없으면 OOS 1~2건의
        // 우연한 대박이 그대로 우수 해가 되어 노이즈를 최적화하게 된다.
        let oos_min_trades = (config.min_trades as f64 * oos_days / is_days).ceil() as usize;
        if oos_result.total_trades < oos_min_trades {
            violation += (oos_min_trades - oos_result.total_trades) as f64 / oos_min_trades as f64;
        }
        // min_return / min_win_rate도 OOS에 동일 값으로 적용. 기본 min_return 0%는
        // "손실 금지"라 구간 길이와 무관하게 의미가 같다. 없으면 IS만 넘기면
        // OOS가 음수여도 feasible로 취급됐다.
        if oos_result.total_return < config.min_return {
            violation += (config.min_return - oos_result.total_return) / 100.0;
        }
        if oos_result.win_rate < config.min_win_rate {
            violation += (config.min_win_rate - oos_result.win_rate) / 100.0;
        }
    }

    // Objectives — respect the user-selected list; fall back to the default
    // 2-tuple (return, win_rate) when none are configured.
    if config.objectives.is_empty() {
        individual.objectives = vec![result.total_return, result.win_rate];
    } else {
        individual.objectives = config
            .objectives
            .iter()
            .map(|n| objective_value(n, &individual.metrics))
            .collect();
    }

    // 위반량은 항목별로 정규화해 합산 (거래 수는 기준 대비 비율, %값은 /100).
    // 이전에는 "거래 20건 부족"(20)이 "승률 5%p 부족"(5)보다 4배 무겁게 취급됐다.
    if result.win_rate < config.min_win_rate {
        violation += (config.min_win_rate - result.win_rate) / 100.0;
    }
    if result.total_trades < config.min_trades {
        violation += (config.min_trades - result.total_trades) as f64 / config.min_trades as f64;
    }
    if result.total_return < config.min_return {
        violation += (config.min_return - result.total_return) / 100.0;
    }
    individual.constraint_violation = violation;
}

impl Nsga2Optimizer {
    pub fn new(config: OptimizerConfig) -> Self {
        Self { config }
    }

    /// Legacy-compatible single-shot run (no cancel, no seed).
    pub fn run(
        &self,
        data: &[MarketData],
        strategy: &dyn Strategy,
        callback: Option<&dyn Fn(&GenerationResult)>,
    ) -> Vec<Individual> {
        self.run_advanced(data, None, strategy, None, 0, None, callback)
    }

    /// Full-featured run:
    ///   * `oos_data` — optional out-of-sample window; when present every
    ///     individual is simulated twice so `oos_*` metrics/objectives exist.
    ///     Doubles evaluation cost, so callers pass `None` unless an `oos_`
    ///     objective was actually selected.
    ///   * `seed_population` — optional warm start (Continue); when absent
    ///     a random population of `config.population_size` is created.
    ///   * `start_generation` — generation index to start from (for progress
    ///     reporting & for Continue to keep counting where the last run left off).
    ///   * `cancel_token` — poll between generations; partial Pareto is
    ///     returned when flipped.
    ///   * `callback` — per-generation snapshot (UI events, DB writes).
    ///
    /// Evaluation of both initial and offspring populations uses rayon for
    /// per-individual parallelism — ~4–8× speedup on modern desktop CPUs.
    pub fn run_advanced(
        &self,
        data: &[MarketData],
        oos_data: Option<&[MarketData]>,
        strategy: &dyn Strategy,
        seed_population: Option<Vec<Individual>>,
        start_generation: usize,
        cancel_token: Option<Arc<AtomicBool>>,
        callback: Option<&dyn Fn(&GenerationResult)>,
    ) -> Vec<Individual> {
        self.run_windows(Window::full(data), oos_data.map(Window::full), strategy, seed_population, start_generation, cancel_token, callback)
    }

    /// `run_advanced`와 같고, IS·OOS 구간에 지표 워밍업을 붙일 수 있다 (`Window::from`).
    #[allow(clippy::too_many_arguments)]
    pub fn run_windows(
        &self,
        is_w: Window,
        oos_w: Option<Window>,
        strategy: &dyn Strategy,
        seed_population: Option<Vec<Individual>>,
        start_generation: usize,
        cancel_token: Option<Arc<AtomicBool>>,
        callback: Option<&dyn Fn(&GenerationResult)>,
    ) -> Vec<Individual> {
        let ranges = optimizable_ranges_for(strategy, self.config.short());
        let pop_size = self.config.population_size;
        let generations = self.config.generations;
        let total_generations = start_generation + generations;

        let cancelled = || {
            cancel_token
                .as_ref()
                .map(|t| t.load(Ordering::Relaxed))
                .unwrap_or(false)
        };

        let mut rng = rand::thread_rng();

        // 1. Initial population — Continue면 이전 인구, 아니면 기본값 주변 시드 + 무작위.
        let mut population: Vec<Individual> = seed_population.unwrap_or_default();
        population.truncate(pop_size);
        if population.is_empty() {
            // 10%는 기본값(레거시 튜닝값) 주변. 완전 무작위만으로는 1세대 front가
            // 3~14개뿐이라 초반 수렴이 느렸다. 첫 개체는 기본값 그 자체(scale 0).
            let defaults = TradingParameters::default();
            for k in 0..(pop_size / 10).max(1).min(pop_size) {
                let scale = if k == 0 { 0.0 } else { 0.1 };
                population.push(Individual::new(perturb(&defaults, &ranges, scale, &mut rng)));
            }
        }
        while population.len() < pop_size {
            let mut params = TradingParameters::default();
            for range in &ranges {
                set_parameter(&mut params, &range.name, random_value(range, &mut rng));
            }
            population.push(Individual::new(params));
        }
        // 고정 범위(숏 스위치 등)는 Continue 시드에도 이번 설정을 적용한다.
        for range in ranges.iter().filter(|r| r.min == r.max) {
            for ind in population.iter_mut() {
                set_parameter(&mut ind.parameters, &range.name, range.min);
            }
        }
        // Continue 시드도 재평가 — 다른 구간에서 평가됐을 수 있다.
        population
            .par_iter_mut()
            .for_each(|ind| evaluate(ind, is_w, oos_w, strategy, &self.config));
        // 첫 토너먼트 전에 rank/crowding을 채운다 (안 하면 전부 0이라 1세대 부모 선택이 무작위).
        rank_and_crowd(&mut population);

        // 조기 종료 상태: front의 목적함수별 최고값과 정체 세대 수.
        let mut best: Vec<f64> = Vec::new();
        let mut stall = 0usize;

        for gen in start_generation..total_generations {
            if cancelled() {
                break;
            }

            // Build offspring — crossover/mutation done sequentially (uses rng
            // state) but evaluation is parallel.
            let offspring_params: Vec<TradingParameters> = (0..pop_size)
                .map(|_| {
                    let p1_idx = tournament_select(&population, &mut rng);
                    let p2_idx = tournament_select(&population, &mut rng);
                    let mut child = if rng.gen::<f64>() < self.config.crossover_rate {
                        crossover(
                            &population[p1_idx].parameters,
                            &population[p2_idx].parameters,
                            &ranges,
                            &mut rng,
                        )
                    } else {
                        population[p1_idx].parameters.clone()
                    };
                    mutate(&mut child, &ranges, self.config.mutation_rate, &mut rng);
                    child
                })
                .collect();
            let offspring: Vec<Individual> = offspring_params
                .into_par_iter()
                .map(|params| {
                    let mut ind = Individual::new(params);
                    evaluate(&mut ind, is_w, oos_w, strategy, &self.config);
                    ind
                })
                .collect();

            // Combine → 결과 중복 분리 → non-dominated sort + crowding (고유 해만)
            let combined: Vec<Individual> = population.into_iter().chain(offspring).collect();
            let (mut unique, dups) = split_duplicates(combined);
            let fronts = rank_and_crowd(&mut unique);

            // Environmental selection
            let mut next_pop: Vec<Individual> = Vec::with_capacity(pop_size);
            for front in &fronts {
                if next_pop.len() + front.len() <= pop_size {
                    for &idx in front {
                        next_pop.push(unique[idx].clone());
                    }
                } else {
                    let mut sorted_front: Vec<usize> = front.clone();
                    sorted_front.sort_by(|&a, &b| {
                        unique[b]
                            .crowding_distance
                            .partial_cmp(&unique[a].crowding_distance)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    });
                    let remaining = pop_size - next_pop.len();
                    for &idx in sorted_front.iter().take(remaining) {
                        next_pop.push(unique[idx].clone());
                    }
                    break;
                }
            }
            // 고유 해가 모자랄 때만 복제로 채운다 — 최하위 rank로 둬 부모로 덜 뽑히고
            // front(rank 0)에도 나타나지 않게.
            let remaining = pop_size - next_pop.len();
            for mut d in dups.into_iter().take(remaining) {
                d.rank = fronts.len();
                d.crowding_distance = 0.0;
                next_pop.push(d);
            }
            population = next_pop;

            let pareto: Vec<Individual> =
                population.iter().filter(|i| i.rank == 0).cloned().collect();

            // Per-generation callback — emit Pareto front + best metrics
            if let Some(cb) = callback {
                let best_return = pareto
                    .iter()
                    .map(|i| i.objectives.first().copied().unwrap_or(f64::NEG_INFINITY))
                    .fold(f64::NEG_INFINITY, f64::max);
                let best_win_rate = pareto
                    .iter()
                    .map(|i| i.objectives.get(1).copied().unwrap_or(f64::NEG_INFINITY))
                    .fold(f64::NEG_INFINITY, f64::max);
                cb(&GenerationResult {
                    generation: gen + 1,
                    total_generations,
                    best_return,
                    best_win_rate,
                    front_size: pareto.len(),
                    front: &pareto,
                    population: &population,
                });
            }

            // 조기 종료: front의 목적함수별 최고값이 `patience` 세대 동안 하나도 오르지
            // 않으면 중단. 경계 해는 crowding ∞로 항상 살아남아 최고값은 단조 증가한다.
            if self.config.patience > 0 {
                let m = pareto.first().map(|i| i.objectives.len()).unwrap_or(0);
                let cur: Vec<f64> = (0..m)
                    .map(|k| pareto.iter().map(|i| i.objectives[k]).fold(f64::NEG_INFINITY, f64::max))
                    .collect();
                let improved = best.len() != cur.len()
                    || cur.iter().zip(&best).any(|(c, b)| *c > b + 1e-9 * b.abs().max(1.0));
                if improved {
                    best = cur;
                    stall = 0;
                } else {
                    stall += 1;
                    if stall >= self.config.patience {
                        break;
                    }
                }
            }
        }

        population
    }
}

/// fast non-dominated sort + crowding을 개체에 기록하고 front 목록을 돌려준다.
fn rank_and_crowd(pop: &mut [Individual]) -> Vec<Vec<usize>> {
    let fronts = fast_non_dominated_sort(pop);
    let m = pop.first().map(|i| i.objectives.len()).unwrap_or(0);
    for (rank, front) in fronts.iter().enumerate() {
        for &idx in front {
            pop[idx].rank = rank;
        }
        calculate_crowding_distance(pop, front, m);
    }
    fronts
}

/// 목적함수·제약 위반이 완전히 같은 개체(결과 복제)를 분리 → (고유, 복제).
/// 임계값 전략은 파라미터가 달라도 같은 거래를 내는 경우가 많아, 그대로 두면
/// 인구의 30~66%가 복제로 채워졌다 (2026-10 run 111 실측).
fn split_duplicates(pop: Vec<Individual>) -> (Vec<Individual>, Vec<Individual>) {
    let mut seen: HashSet<Vec<u64>> = HashSet::new();
    pop.into_iter().partition(|ind| {
        let key: Vec<u64> = ind
            .objectives
            .iter()
            .chain(std::iter::once(&ind.constraint_violation))
            .map(|v| v.to_bits())
            .collect();
        seen.insert(key)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dominates() {
        // A(10, 80) vs B(5, 40) -> A dominates
        assert_eq!(dominates(&[10.0, 80.0], &[5.0, 40.0]), 1);
        // B vs A -> B is dominated
        assert_eq!(dominates(&[5.0, 40.0], &[10.0, 80.0]), -1);
        // A(10, 80) vs C(8, 90) -> neither dominates
        assert_eq!(dominates(&[10.0, 80.0], &[8.0, 90.0]), 0);
    }

    #[test]
    fn test_non_dominated_sort() {
        let individuals = vec![
            Individual {
                objectives: vec![10.0, 80.0],
                rank: 0,
                crowding_distance: 0.0,
                domination_count: 0,
                dominated_solutions: Vec::new(),
                constraint_violation: 0.0,
                parameters: TradingParameters::default(),
                metrics: HashMap::new(),
            },
            Individual {
                objectives: vec![5.0, 40.0],
                rank: 0,
                crowding_distance: 0.0,
                domination_count: 0,
                dominated_solutions: Vec::new(),
                constraint_violation: 0.0,
                parameters: TradingParameters::default(),
                metrics: HashMap::new(),
            },
            Individual {
                objectives: vec![8.0, 90.0],
                rank: 0,
                crowding_distance: 0.0,
                domination_count: 0,
                dominated_solutions: Vec::new(),
                constraint_violation: 0.0,
                parameters: TradingParameters::default(),
                metrics: HashMap::new(),
            },
        ];

        let fronts = fast_non_dominated_sort(&individuals);
        // Front 0: A(10,80) and C(8,90) are non-dominated
        assert_eq!(fronts[0].len(), 2);
        // Front 1: B(5,40) is dominated by both
        assert_eq!(fronts[1].len(), 1);
        assert!(fronts[0].contains(&0)); // A
        assert!(fronts[0].contains(&2)); // C
        assert!(fronts[1].contains(&1)); // B
    }

    #[test]
    fn test_crowding_distance_boundary() {
        let mut individuals = vec![
            Individual {
                objectives: vec![1.0, 10.0],
                rank: 0,
                crowding_distance: 0.0,
                domination_count: 0,
                dominated_solutions: Vec::new(),
                constraint_violation: 0.0,
                parameters: TradingParameters::default(),
                metrics: HashMap::new(),
            },
            Individual {
                objectives: vec![5.0, 5.0],
                rank: 0,
                crowding_distance: 0.0,
                domination_count: 0,
                dominated_solutions: Vec::new(),
                constraint_violation: 0.0,
                parameters: TradingParameters::default(),
                metrics: HashMap::new(),
            },
            Individual {
                objectives: vec![10.0, 1.0],
                rank: 0,
                crowding_distance: 0.0,
                domination_count: 0,
                dominated_solutions: Vec::new(),
                constraint_violation: 0.0,
                parameters: TradingParameters::default(),
                metrics: HashMap::new(),
            },
        ];

        let front: Vec<usize> = vec![0, 1, 2];
        calculate_crowding_distance(&mut individuals, &front, 2);

        // Boundary individuals should have infinity
        assert!(individuals[0].crowding_distance.is_infinite());
        assert!(individuals[2].crowding_distance.is_infinite());
        // Middle individual should have finite distance
        assert!(individuals[1].crowding_distance.is_finite());
        assert!(individuals[1].crowding_distance > 0.0);
    }

    #[test]
    fn test_get_set_parameter_roundtrip() {
        let mut params = TradingParameters::default();
        set_parameter(&mut params, "v3_fee_rate", 0.123);
        assert!((get_parameter(&params, "v3_fee_rate") - 0.123).abs() < 1e-10);

        set_parameter(&mut params, "v3_min_hold_bars", 42.0);
        assert_eq!(params.v3_min_hold_bars, 42);

        set_parameter(&mut params, "v5_buy_psy_hour_lo", -0.25);
        assert!((get_parameter(&params, "v5_buy_psy_hour_lo") + 0.25).abs() < 1e-10);

        set_parameter(&mut params, "v6_atr_stop_mult", 2.75);
        assert!((get_parameter(&params, "v6_atr_stop_mult") - 2.75).abs() < 1e-10);
    }

    #[test]
    fn snap_rounds_to_step_grid_and_clamps() {
        let r = ParameterRange { name: "x".into(), min: 0.9, max: 1.1, step: 0.005 };
        assert_eq!(snap(&r, 0.98731), 0.985);
        assert_eq!(snap(&r, 2.0), 1.1);
        assert_eq!(snap(&r, 0.0), 0.9);
    }

    #[test]
    fn fee_is_never_optimized() {
        let reg = crate::strategies::StrategyRegistry::new();
        for key in ["V3", "V3.1", "V5", "V5.1", "V6"] {
            let names: Vec<String> =
                optimizable_ranges(reg.get(key).unwrap()).into_iter().map(|r| r.name).collect();
            assert!(!names.iter().any(|n| n.ends_with("fee_rate")), "{key} optimizes fee");
        }
    }

    #[test]
    fn short_size_is_a_fixed_value_only_when_short_is_included() {
        let reg = crate::strategies::StrategyRegistry::new();
        let s = reg.get("V15-ML").unwrap();
        let find = |short: Option<f64>, name: &str| optimizable_ranges_for(s, short).into_iter().find(|r| r.name == name).map(|r| (r.min, r.max));
        // 숏 미포함: 스위치 0 고정, 숏 규모 · 숏 기준은 범위에 없다
        assert_eq!(find(None, "v15_short"), Some((0.0, 0.0)));
        assert_eq!(find(None, "v15_short_size"), None);
        assert_eq!(find(None, "v15_short_in"), None);
        // 숏 포함: 스위치 1 고정, 숏 규모는 지정값 고정, 숏 기준은 탐색
        assert_eq!(find(Some(0.3), "v15_short"), Some((1.0, 1.0)));
        assert_eq!(find(Some(0.3), "v15_short_size"), Some((0.3, 0.3)));
        assert_eq!(find(Some(0.3), "v15_short_in"), Some((0.2, 1.0)));
        // 상한(0.8372925)을 넘는 지정값은 상한으로, 하한 미만은 0.1로
        assert_eq!(find(Some(1.0), "v15_short_size"), Some((0.8372925, 0.8372925)));
        assert_eq!(find(Some(0.0), "v15_short_size"), Some((0.1, 0.1)));
        // 수수료 · 이용수수료 · 최대 보유일은 숏을 포함해도 탐색하지 않는다
        assert_eq!(find(Some(0.3), "v15_borrow_fee_day"), None);
        assert_eq!(find(Some(0.3), "v15_short_max_days"), None);
    }

    #[test]
    fn every_individual_carries_the_configured_short_size() {
        use crate::models::market::{Candle, IndicatorSet, MarketData};
        let data: Vec<MarketData> = (0..200)
            .map(|i| MarketData {
                candle: Candle {
                    timestamp: chrono::DateTime::from_timestamp(1_600_000_000 + i as i64 * 3600, 0).unwrap(),
                    open: 100.0, high: 101.0, low: 99.0, close: 100.0 + (i % 7) as f64, volume: 1.0,
                },
                indicators: IndicatorSet { ml_signal: (i % 5) as f64 / 4.0, ml_short_signal: ((i + 2) % 5) as f64 / 4.0, ..Default::default() },
            })
            .collect();
        let reg = crate::strategies::StrategyRegistry::new();
        let cfg = OptimizerConfig {
            population_size: 12, generations: 3, objectives: vec!["total_return".into()], allow_short: true, short_size: 0.3,
            ..Default::default()
        };
        let pop = Nsga2Optimizer::new(cfg).run_windows(Window::full(&data), None, reg.get("V15-ML").unwrap(), None, 0, None, None);
        assert!(!pop.is_empty());
        assert!(pop.iter().all(|i| i.parameters.v15_short == 1.0 && i.parameters.v15_short_size == 0.3));
    }

    #[test]
    fn quantile_nearest_rank() {
        let v = [-3.0, -1.0, 0.0, 2.0, 5.0];
        assert_eq!(quantile(&v, 0.25), -1.0);
        assert_eq!(quantile(&v, 0.5), 0.0);
        assert_eq!(quantile(&[], 0.5), 0.0);
    }

    #[test]
    fn monthly_return_normalizes_window_length() {
        // 60일 +21% ≈ 월 +10%
        assert!((monthly_return(21.0, 60.88) - 10.0).abs() < 0.1);
    }

    #[test]
    fn slippage_lowers_evaluated_return_but_keeps_saved_fee() {
        use crate::models::market::{Candle, IndicatorSet};
        // 잦은 매매가 나오는 톱니 가격 — 비용이 클수록 수익이 낮아야 한다
        let data: Vec<MarketData> = (0..60 * 24)
            .map(|i| {
                let p = 100.0 + (i % 48) as f64 * 0.2 + i as f64 * 0.002;
                MarketData {
                    candle: Candle { timestamp: chrono::DateTime::from_timestamp(1_600_000_000 + i as i64 * 3600, 0).unwrap(), open: p, high: p, low: p, close: p, volume: 1.0 },
                    indicators: IndicatorSet::default(),
                }
            })
            .collect();
        let s = crate::strategies::trend_band_v8::TrendBandV8Strategy::new();
        let params = TradingParameters { v8_sma_days: 1.0, v8_band: 0.0, ..Default::default() };
        let eval = |slippage: f64| {
            let mut ind = Individual::new(params.clone());
            let cfg = OptimizerConfig { objectives: vec!["total_return".into()], slippage, ..Default::default() };
            evaluate(&mut ind, Window::full(&data), None, &s, &cfg);
            (ind.metrics["total_return"], ind.parameters.v3_fee_rate)
        };
        let (r0, f0) = eval(0.0);
        let (r1, f1) = eval(0.001);
        assert!(r1 < r0, "슬리피지 반영 시 수익 감소: {r0} → {r1}");
        assert_eq!(f0, f1, "저장되는 수수료는 그대로");
    }

    #[test]
    fn warmup_window_lets_slow_indicators_trade_from_window_start() {
        use crate::models::market::{Candle, IndicatorSet};
        // 120일 상승 → 30일 평가 구간. SMA 100일은 워밍업 없이 30일 구간에서는 계산조차 안 된다.
        let data: Vec<MarketData> = (0..150 * 24)
            .map(|i| {
                let p = 100.0 + i as f64 * 0.01;
                MarketData {
                    candle: Candle { timestamp: chrono::DateTime::from_timestamp(1_600_000_000 + i as i64 * 3600, 0).unwrap(), open: p, high: p, low: p, close: p, volume: 1.0 },
                    indicators: IndicatorSet::default(),
                }
            })
            .collect();
        let s = crate::strategies::trend_band_v8::TrendBandV8Strategy::new();
        let p = TradingParameters { v8_sma_days: 100.0, v8_band: 0.01, ..Default::default() };
        let from = 120 * 24;
        let (no_warm, _) = simulate_window(&s, Window::full(&data[from..]), &p);
        let (warm, slice) = simulate_window(&s, Window { data: &data, from }, &p);
        assert_eq!(no_warm.last_position, 0, "워밍업 없으면 SMA 100일 미계산 → 미보유");
        assert_eq!(warm.last_position, 1, "워밍업 있으면 구간 시작부터 보유");
        assert!(warm.total_return > 0.0);
        assert_eq!(slice.len(), data.len() - from + 1);
        // from = 0이면 기존 결과와 완전히 같다
        let (a, _) = simulate_window(&s, Window::full(&data), &p);
        assert_eq!(a.total_return, s.run_simulation(&data, &p).total_return);
    }

    #[test]
    fn split_duplicates_keeps_one_per_objective_vector() {
        let ind = |o: Vec<f64>| Individual { objectives: o, ..Individual::new(TradingParameters::default()) };
        let (unique, dups) =
            split_duplicates(vec![ind(vec![1.0, 2.0]), ind(vec![1.0, 2.0]), ind(vec![3.0, 0.0])]);
        assert_eq!(unique.len(), 2);
        assert_eq!(dups.len(), 1);
    }

    #[test]
    fn polynomial_mutation_stays_on_grid_and_moves() {
        let ranges = vec![ParameterRange { name: "v3_buy_decay_lo".into(), min: 0.01, max: 0.5, step: 0.005 }];
        let mut rng = rand::thread_rng();
        let start = TradingParameters::default();
        for _ in 0..200 {
            let mut p = start.clone();
            mutate(&mut p, &ranges, 1.0, &mut rng);
            let v = p.v3_buy_decay_lo;
            assert!((0.01..=0.5).contains(&v));
            assert_ne!(v, start.v3_buy_decay_lo, "헛변이 없이 최소 한 칸은 이동");
            let k = (v - 0.01) / 0.005;
            assert!((k - k.round()).abs() < 1e-6, "step 그리드 위: {v}");
        }
    }

    #[test]
    fn v7_params_roundtrip() {
        let mut p = TradingParameters::default();
        for (name, v) in [
            ("v7_train_ratio", 0.7),
            ("v7_prob_threshold", 0.62),
            ("v7_l2_reg", 0.25),
        ] {
            set_parameter(&mut p, name, v);
            assert_eq!(get_parameter(&p, name), v, "roundtrip failed for {name}");
        }
    }
}
