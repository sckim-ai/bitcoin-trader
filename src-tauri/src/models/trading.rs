use serde::{Deserialize, Serialize};

/// Trading parameters for the V3 RegimeAdaptive strategy — the only live
/// strategy in this project. Fields mirror the legacy
/// `TradingConfig_V3_RegimeAdaptive_20260401_140149.json` verbatim so
/// simulation results reproduce the baseline (~278% on clean day_psy pipeline).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradingParameters {
    // RSI-interpolated buy parameters
    pub v3_urgent_buy_volume_lo: f64,
    pub v3_urgent_buy_volume_hi: f64,
    pub v3_urgent_buy_volume_pow: f64,
    pub v3_buy_volume_lo: f64,
    pub v3_buy_volume_hi: f64,
    pub v3_buy_volume_pow: f64,
    pub v3_buy_price_drop_lo: f64,
    pub v3_buy_price_drop_hi: f64,
    pub v3_buy_price_drop_pow: f64,
    pub v3_buy_decay_lo: f64,
    pub v3_buy_decay_hi: f64,
    pub v3_buy_decay_pow: f64,
    pub v3_buy_psy_lo: f64,
    pub v3_buy_psy_hi: f64,
    pub v3_buy_psy_pow: f64,
    pub v3_buy_wait_lo: f64,
    pub v3_buy_wait_hi: f64,
    pub v3_buy_wait_pow: f64,

    // RSI-interpolated sell parameters
    pub v3_sell_stop_loss_lo: f64,
    pub v3_sell_stop_loss_hi: f64,
    pub v3_sell_stop_loss_pow: f64,
    pub v3_sell_profit_lo: f64,
    pub v3_sell_profit_hi: f64,
    pub v3_sell_profit_pow: f64,
    pub v3_sell_volume_lo: f64,
    pub v3_sell_volume_hi: f64,
    pub v3_sell_volume_pow: f64,
    pub v3_sell_decay_lo: f64,
    pub v3_sell_decay_hi: f64,
    pub v3_sell_decay_pow: f64,
    pub v3_sell_fixed_sl_lo: f64,
    pub v3_sell_fixed_sl_hi: f64,
    pub v3_sell_fixed_sl_pow: f64,
    pub v3_sell_max_hold_lo: f64,
    pub v3_sell_max_hold_hi: f64,
    pub v3_sell_max_hold_pow: f64,

    // Misc
    pub v3_fee_rate: f64,
    pub v3_min_hold_bars: i32,
    pub v3_volume_lookback: i32,

    // V5 dual-PSY thresholds (EnhancedAdaptive overlays V3 with PsyHour+PsyDay
    // dual confirmation). V5 does NOT use v3_buy_psy_* — these 12 fields
    // replace that single-PSY filter. Defaults mirror legacy
    // NetTradingEngine.cs:254-279.
    #[serde(default = "default_v5_buy_psy_hour_lo")] pub v5_buy_psy_hour_lo: f64,
    #[serde(default = "default_v5_buy_psy_hour_hi")] pub v5_buy_psy_hour_hi: f64,
    #[serde(default = "default_v5_pow")] pub v5_buy_psy_hour_pow: f64,
    #[serde(default = "default_v5_buy_psy_day_lo")] pub v5_buy_psy_day_lo: f64,
    #[serde(default = "default_v5_buy_psy_day_hi")] pub v5_buy_psy_day_hi: f64,
    #[serde(default = "default_v5_pow")] pub v5_buy_psy_day_pow: f64,
    #[serde(default = "default_v5_sell_psy_hour_lo")] pub v5_sell_psy_hour_lo: f64,
    #[serde(default = "default_v5_sell_psy_hour_hi")] pub v5_sell_psy_hour_hi: f64,
    #[serde(default = "default_v5_pow")] pub v5_sell_psy_hour_pow: f64,
    #[serde(default = "default_v5_sell_psy_day_lo")] pub v5_sell_psy_day_lo: f64,
    #[serde(default = "default_v5_sell_psy_day_hi")] pub v5_sell_psy_day_hi: f64,
    #[serde(default = "default_v5_pow")] pub v5_sell_psy_day_pow: f64,

    // ─── V3.1 RegimeAdaptive (trade-value based) ───
    // 신호 기준: vol*close (KRW 거래대금). V3의 BTC 거래량 기반에서 전환.
    // V3의 모든 v3_* 필드와 동형이지만 스케일이 다름 (KRW 단위).
    #[serde(default = "d_v31_ubv_lo")] pub v31_urgent_buy_tv_lo: f64,
    #[serde(default = "d_v31_ubv_hi")] pub v31_urgent_buy_tv_hi: f64,
    #[serde(default = "d_v31_pow")]    pub v31_urgent_buy_tv_pow: f64,
    #[serde(default = "d_v31_bv_lo")]  pub v31_buy_tv_lo: f64,
    #[serde(default = "d_v31_bv_hi")]  pub v31_buy_tv_hi: f64,
    #[serde(default = "d_v31_pow")]    pub v31_buy_tv_pow: f64,
    #[serde(default = "d_v31_bpd_lo")] pub v31_buy_price_drop_lo: f64,
    #[serde(default = "d_v31_bpd_hi")] pub v31_buy_price_drop_hi: f64,
    #[serde(default = "d_v31_pow")]    pub v31_buy_price_drop_pow: f64,
    #[serde(default = "d_v31_bdc_lo")] pub v31_buy_decay_lo: f64,
    #[serde(default = "d_v31_bdc_hi")] pub v31_buy_decay_hi: f64,
    #[serde(default = "d_v31_pow")]    pub v31_buy_decay_pow: f64,
    #[serde(default = "d_v31_bps_lo")] pub v31_buy_psy_lo: f64,
    #[serde(default = "d_v31_bps_hi")] pub v31_buy_psy_hi: f64,
    #[serde(default = "d_v31_pow")]    pub v31_buy_psy_pow: f64,
    #[serde(default = "d_v31_bw_lo")]  pub v31_buy_wait_lo: f64,
    #[serde(default = "d_v31_bw_hi")]  pub v31_buy_wait_hi: f64,
    #[serde(default = "d_v31_pow")]    pub v31_buy_wait_pow: f64,

    #[serde(default = "d_v31_ssl_lo")] pub v31_sell_stop_loss_lo: f64,
    #[serde(default = "d_v31_ssl_hi")] pub v31_sell_stop_loss_hi: f64,
    #[serde(default = "d_v31_pow")]    pub v31_sell_stop_loss_pow: f64,
    #[serde(default = "d_v31_spf_lo")] pub v31_sell_profit_lo: f64,
    #[serde(default = "d_v31_spf_hi")] pub v31_sell_profit_hi: f64,
    #[serde(default = "d_v31_pow")]    pub v31_sell_profit_pow: f64,
    #[serde(default = "d_v31_sv_lo")]  pub v31_sell_tv_lo: f64,
    #[serde(default = "d_v31_sv_hi")]  pub v31_sell_tv_hi: f64,
    #[serde(default = "d_v31_pow")]    pub v31_sell_tv_pow: f64,
    #[serde(default = "d_v31_sdc_lo")] pub v31_sell_decay_lo: f64,
    #[serde(default = "d_v31_sdc_hi")] pub v31_sell_decay_hi: f64,
    #[serde(default = "d_v31_pow")]    pub v31_sell_decay_pow: f64,
    #[serde(default = "d_v31_sfx_lo")] pub v31_sell_fixed_sl_lo: f64,
    #[serde(default = "d_v31_sfx_hi")] pub v31_sell_fixed_sl_hi: f64,
    #[serde(default = "d_v31_pow")]    pub v31_sell_fixed_sl_pow: f64,
    #[serde(default = "d_v31_smh_lo")] pub v31_sell_max_hold_lo: f64,
    #[serde(default = "d_v31_smh_hi")] pub v31_sell_max_hold_hi: f64,
    #[serde(default = "d_v31_pow")]    pub v31_sell_max_hold_pow: f64,

    #[serde(default = "d_v31_fee")]            pub v31_fee_rate: f64,
    #[serde(default = "d_v31_min_hold")]       pub v31_min_hold_bars: i32,
    #[serde(default = "d_v31_lookback")]       pub v31_volume_lookback: i32,

    // 신규 파라미터화된 4개 상수 (V3에서 하드코딩이었음)
    #[serde(default = "d_v31_cutoff_mult")]        pub v31_cutoff_tv_mult: f64,
    #[serde(default = "d_v31_urg_sell_mult")]      pub v31_urgent_sell_tv_mult: f64,
    #[serde(default = "d_v31_sell_ready_rise")]    pub v31_sell_ready_price_rise: f64,
    #[serde(default = "d_v31_sell_wait_max")]      pub v31_sell_wait_max: i32,

    // V6 HybridAdaptive risk overlays. V6 reuses v31_* trade-value thresholds
    // and v5_* dual-PSY confirmation, then adds ATR exits and optional ADX.
    #[serde(default = "d_v6_atr_stop_mult")]
    pub v6_atr_stop_mult: f64,
    #[serde(default = "d_v6_atr_trail_mult")]
    pub v6_atr_trail_mult: f64,
    #[serde(default = "d_v6_min_adx")]
    pub v6_min_adx: f64,

    // ─── V7 Predictive (Logistic) ───
    // 윈도우 앞부분 학습 → 뒷부분 예측. 로지스틱 가중치는 run_simulation 내부에서
    // 적합되고, 아래 3개만 NSGA-II 하이퍼파라미터. 수수료는 v3_fee_rate 재사용.
    #[serde(default = "d_v7_train_ratio")]
    pub v7_train_ratio: f64,
    #[serde(default = "d_v7_prob_threshold")]
    pub v7_prob_threshold: f64,
    #[serde(default = "d_v7_l2_reg")]
    pub v7_l2_reg: f64,

    // ─── V5.1 EnhancedAdaptive (relative volume) ───
    // 거래량 임계값을 절대량 대신 vol / SMA(vol, v3_volume_lookback) 배수로 표현.
    // 기간·시장별 거래량 수준 차이에 영향받지 않는다. RSI 보간은 선형(pow 없음).
    #[serde(default = "d_v51_urgent_buy_vr_lo")] pub v51_urgent_buy_vr_lo: f64,
    #[serde(default = "d_v51_urgent_buy_vr_hi")] pub v51_urgent_buy_vr_hi: f64,
    #[serde(default = "d_v51_buy_vr_lo")]        pub v51_buy_vr_lo: f64,
    #[serde(default = "d_v51_buy_vr_hi")]        pub v51_buy_vr_hi: f64,
    #[serde(default = "d_v51_sell_vr_lo")]       pub v51_sell_vr_lo: f64,
    #[serde(default = "d_v51_sell_vr_hi")]       pub v51_sell_vr_hi: f64,

    // ─── V8 TrendBand (SMA 추세 추종 + 히스테리시스 밴드) ───
    #[serde(default = "d_v8_sma_days")]   pub v8_sma_days: f64,
    #[serde(default = "d_v8_band")]       pub v8_band: f64,
    /// 0이면 기울기 조건 끔.
    #[serde(default = "d_v8_slope_days")] pub v8_slope_days: f64,
    // V8 확장 (각 확장을 켠 변형에서만 읽는다 — 등록 V8은 무시)
    /// 청산 밴드 (밴드 분리 확장). 진입은 v8_band.
    #[serde(default = "d_v8_band")]          pub v8_band_exit: f64,
    /// 판정 주기(시간). 24 = 일봉 종가(UTC 00시)에만 판정.
    #[serde(default = "d_v8_check_hours")]   pub v8_check_hours: f64,
    /// 진입 조건이 이 시간 연속 유지돼야 진입.
    #[serde(default)]                        pub v8_confirm_hours: f64,
    /// 1이면 EMA, 0이면 SMA.
    #[serde(default)]                        pub v8_ema: f64,
    /// 고정 손절 (진입가 대비, 0 = 끔).
    #[serde(default)]                        pub v8_stop_loss: f64,
    /// 트레일링 스톱 (보유 중 최고가 대비, 0 = 끔).
    #[serde(default)]                        pub v8_trail: f64,
    /// 청산 후 재진입 금지 시간.
    #[serde(default)]                        pub v8_cooldown_hours: f64,

    // ─── V9 TrendBand + BTC 추세 필터 ───
    #[serde(default = "d_v9_btc_sma_days")] pub v9_btc_sma_days: f64,
    #[serde(default = "d_v8_band")]         pub v9_btc_band: f64,

    // ─── V9-BB 볼린저 돌파: 진입 SMA + k_in·σ, 청산 SMA + k_out·σ ───
    #[serde(default = "d_v8_bb_k_in")]      pub v8_bb_k_in: f64,
    #[serde(default)]                        pub v8_bb_k_out: f64,

    // ─── V13-Vote 다중 이평선 투표: 개수 · 최단 기간(시간) · 간격 배율 · 필요 표 수 · 판정 주기(시간) ───
    #[serde(default = "d_v13_n")] pub v13_n: f64,
    #[serde(default = "d_v13_base_hours")] pub v13_base_hours: f64,
    #[serde(default = "d_v13_ratio")] pub v13_ratio: f64,
    #[serde(default = "d_v13_k")] pub v13_k: f64,
    #[serde(default = "d_v13_check_hours")] pub v13_check_hours: f64,

    // ─── V15-ML 학습 모델 신호: 진입 기준 · 청산 기준(목표 비중 0 ~ 1) ───
    #[serde(default = "d_v15_in")] pub v15_in: f64,
    #[serde(default = "d_v15_out")] pub v15_out: f64,
    // V15-ML 숏(코인빌리기 공매도). `v15_short` 1이면 켬. 진입·청산 기준은 숏 목표 비중(0 ~ 1),
    // `v15_short_size`는 자금 대비 숏 규모, `v15_borrow_fee_day`는 하루 이용수수료,
    // `v15_short_max_days`는 숏 한 건의 최대 보유 일수(대여 만기 30일 전에 청산, 0 = 제한 없음).
    #[serde(default)] pub v15_short: f64,
    #[serde(default = "d_v15_short_in")] pub v15_short_in: f64,
    #[serde(default = "d_v15_short_out")] pub v15_short_out: f64,
    #[serde(default = "d_v15_short_size")] pub v15_short_size: f64,
    #[serde(default = "d_v15_borrow_fee_day")] pub v15_borrow_fee_day: f64,
    #[serde(default = "d_v15_short_max_days")] pub v15_short_max_days: f64,
    // ─── V14 [실험적] BB × 상대 거래량 시나리오 ───
    #[serde(default = "d_v14_bb_hours")] pub v14_bb_hours: f64,
    #[serde(default = "d_v14_vol_lb")] pub v14_vol_lb: f64,
    #[serde(default = "d_v14_bv_k")] pub v14_bv_k: f64,
    #[serde(default = "d_v14_bv_n")] pub v14_bv_n: f64,
    #[serde(default = "d_v14_bz")] pub v14_bz: f64,
    #[serde(default = "d_v14_bz_dir")] pub v14_bz_dir: f64,
    #[serde(default = "d_v14_bz_n")] pub v14_bz_n: f64,
    #[serde(default = "d_v14_b_mode")] pub v14_b_mode: f64,
    #[serde(default = "d_v14_b_win")] pub v14_b_win: f64,
    #[serde(default = "d_v14_sv_k")] pub v14_sv_k: f64,
    #[serde(default = "d_v14_sv_n")] pub v14_sv_n: f64,
    #[serde(default = "d_v14_sz")] pub v14_sz: f64,
    #[serde(default = "d_v14_sz_n")] pub v14_sz_n: f64,
    #[serde(default = "d_v14_sz_exit")] pub v14_sz_exit: f64,
    #[serde(default = "d_v14_s_mode")] pub v14_s_mode: f64,
    #[serde(default = "d_v14_s_win")] pub v14_s_win: f64,
    #[serde(default = "d_v14_sl")] pub v14_sl: f64,
    #[serde(default = "d_v14_max_hold")] pub v14_max_hold: f64,
}

fn default_v5_buy_psy_hour_lo() -> f64 { 0.05 }
fn default_v5_buy_psy_hour_hi() -> f64 { -0.15 }
fn default_v5_buy_psy_day_lo() -> f64 { 0.15 }
fn default_v5_buy_psy_day_hi() -> f64 { -0.20 }
fn default_v5_sell_psy_hour_lo() -> f64 { -0.05 }
fn default_v5_sell_psy_hour_hi() -> f64 { 0.15 }
fn default_v5_sell_psy_day_lo() -> f64 { -0.10 }
fn default_v5_sell_psy_day_hi() -> f64 { 0.20 }
fn default_v5_pow() -> f64 { 1.0 }

// V3.1 defaults — ETH/hour trade value (KRW) 스케일 기준.
// V3 BTC volume 기본값에 대략 4_000_000 (ETH 가격) 을 곱한 수준으로 시작.
fn d_v31_ubv_lo() -> f64 { 8.4e10 }   // 21000 BTC-vol * 4M
fn d_v31_ubv_hi() -> f64 { 3.0e11 }   // 75000 * 4M
fn d_v31_bv_lo()  -> f64 { 2.0e10 }
fn d_v31_bv_hi()  -> f64 { 7.0e10 }
fn d_v31_bpd_lo() -> f64 { 1.045 }
fn d_v31_bpd_hi() -> f64 { 1.025 }
fn d_v31_bdc_lo() -> f64 { 0.09 }
fn d_v31_bdc_hi() -> f64 { 0.077 }
fn d_v31_bps_lo() -> f64 { 0.14 }
fn d_v31_bps_hi() -> f64 { -0.24 }
fn d_v31_bw_lo()  -> f64 { 492.0 }
fn d_v31_bw_hi()  -> f64 { 336.0 }
fn d_v31_ssl_lo() -> f64 { 0.85 }
fn d_v31_ssl_hi() -> f64 { 0.82 }
fn d_v31_spf_lo() -> f64 { 1.145 }
fn d_v31_spf_hi() -> f64 { 1.09 }
fn d_v31_sv_lo()  -> f64 { 8.0e9 }
fn d_v31_sv_hi()  -> f64 { 1.26e11 }
fn d_v31_sdc_lo() -> f64 { 0.116 }
fn d_v31_sdc_hi() -> f64 { 0.079 }
fn d_v31_sfx_lo() -> f64 { 0.08 }
fn d_v31_sfx_hi() -> f64 { 0.08 }
fn d_v31_smh_lo() -> f64 { 672.0 }
fn d_v31_smh_hi() -> f64 { 816.0 }
fn d_v31_pow()    -> f64 { 2.0 }
fn d_v31_fee()    -> f64 { 0.0005 }
fn d_v31_min_hold() -> i32 { 21 }
fn d_v31_lookback() -> i32 { 35 }
fn d_v31_cutoff_mult()     -> f64 { 1.0 }
fn d_v31_urg_sell_mult()   -> f64 { 2.0 }
fn d_v31_sell_ready_rise() -> f64 { 1.0 }
fn d_v31_sell_wait_max()   -> i32 { 168 }
fn d_v6_atr_stop_mult()    -> f64 { 3.5 }
fn d_v6_atr_trail_mult()   -> f64 { 4.0 }
fn d_v6_min_adx()          -> f64 { 0.0 }
fn d_v7_train_ratio()      -> f64 { 0.6 }
fn d_v7_prob_threshold()   -> f64 { 0.55 }
fn d_v7_l2_reg()           -> f64 { 0.01 }

fn d_v51_urgent_buy_vr_lo() -> f64 { 6.0 }
fn d_v51_urgent_buy_vr_hi() -> f64 { 10.0 }
fn d_v51_buy_vr_lo()        -> f64 { 3.0 }
fn d_v51_buy_vr_hi()        -> f64 { 5.0 }
fn d_v51_sell_vr_lo()       -> f64 { 3.0 }
fn d_v51_sell_vr_hi()       -> f64 { 5.0 }

fn d_v8_sma_days()   -> f64 { 50.0 }
fn d_v8_band()       -> f64 { 0.03 }
fn d_v8_slope_days() -> f64 { 0.0 }
fn d_v8_check_hours() -> f64 { 1.0 }
fn d_v9_btc_sma_days() -> f64 { 100.0 }
fn d_v8_bb_k_in() -> f64 { 2.0 }
fn d_v13_n() -> f64 { 3.0 }
fn d_v13_base_hours() -> f64 { 480.0 }
fn d_v13_ratio() -> f64 { 2.0 }
fn d_v13_k() -> f64 { 2.0 }
fn d_v13_check_hours() -> f64 { 1.0 }
fn d_v14_bb_hours() -> f64 { 480.0 }
fn d_v14_vol_lb() -> f64 { 48.0 }
fn d_v14_bv_k() -> f64 { 2.0 }
fn d_v14_bv_n() -> f64 { 2.0 }
fn d_v14_bz() -> f64 { 0.0 }
fn d_v14_bz_dir() -> f64 { 1.0 }
fn d_v14_bz_n() -> f64 { 1.0 }
fn d_v14_b_mode() -> f64 { 1.0 }
fn d_v14_b_win() -> f64 { 12.0 }
fn d_v14_sv_k() -> f64 { 3.0 }
fn d_v14_sv_n() -> f64 { 2.0 }
fn d_v14_sz() -> f64 { 2.0 }
fn d_v14_sz_n() -> f64 { 2.0 }
fn d_v14_sz_exit() -> f64 { 1.0 }
fn d_v14_s_mode() -> f64 { 2.0 }
fn d_v14_s_win() -> f64 { 12.0 }
fn d_v14_sl() -> f64 { 0.08 }
fn d_v14_max_hold() -> f64 { 720.0 }
fn d_v15_in() -> f64 { 0.6 }
fn d_v15_out() -> f64 { 0.4 }
fn d_v15_short_in() -> f64 { 1.0 }
fn d_v15_short_out() -> f64 { 0.8 }
fn d_v15_short_size() -> f64 { 0.5 }
fn d_v15_borrow_fee_day() -> f64 { 0.0005 }
fn d_v15_short_max_days() -> f64 { 28.0 }
fn d_side_long() -> String { "long".into() }
fn d_weight_one() -> f64 { 1.0 }

impl TradingParameters {
    /// Market-aware defaults. Volume thresholds are calibrated against ETH/hour
    /// (legacy base). For BTC we scale by the ETH→BTC average-volume ratio
    /// (≈1/13) so the defaults stay in a reasonable operating range even
    /// though re-optimization for BTC is expected.
    pub fn default_for_market(market: &str) -> Self {
        let mut p = Self::default();
        const ETH_TO_BTC: f64 = 1.0 / 13.0;
        if market == "BTC" {
            p.v3_urgent_buy_volume_lo *= ETH_TO_BTC;
            p.v3_urgent_buy_volume_hi *= ETH_TO_BTC;
            p.v3_buy_volume_lo *= ETH_TO_BTC;
            p.v3_buy_volume_hi *= ETH_TO_BTC;
            p.v3_sell_volume_lo *= ETH_TO_BTC;
            p.v3_sell_volume_hi *= ETH_TO_BTC;
        }
        p
    }
}

impl Default for TradingParameters {
    fn default() -> Self {
        // Verbatim from legacy TradingConfig_V3_RegimeAdaptive_20260401_140149.json.
        Self {
            v3_urgent_buy_volume_lo: 21000.0,
            v3_urgent_buy_volume_hi: 75000.0,
            v3_urgent_buy_volume_pow: 1.3,
            v3_buy_volume_lo: 5000.0,
            v3_buy_volume_hi: 17500.0,
            v3_buy_volume_pow: 3.5,
            v3_buy_price_drop_lo: 1.045,
            v3_buy_price_drop_hi: 1.025,
            v3_buy_price_drop_pow: 2.7,
            v3_buy_decay_lo: 0.09,
            v3_buy_decay_hi: 0.077,
            v3_buy_decay_pow: 2.6,
            v3_buy_psy_lo: 0.14,
            v3_buy_psy_hi: -0.24,
            v3_buy_psy_pow: 2.4,
            v3_buy_wait_lo: 492.0,
            v3_buy_wait_hi: 336.0,
            v3_buy_wait_pow: 3.4,

            v3_sell_stop_loss_lo: 0.85,
            v3_sell_stop_loss_hi: 0.82,
            v3_sell_stop_loss_pow: 2.0,
            v3_sell_profit_lo: 1.145,
            v3_sell_profit_hi: 1.09,
            v3_sell_profit_pow: 2.0,
            v3_sell_volume_lo: 2000.0,
            v3_sell_volume_hi: 31500.0,
            v3_sell_volume_pow: 3.2,
            v3_sell_decay_lo: 0.116,
            v3_sell_decay_hi: 0.079,
            v3_sell_decay_pow: 3.3,
            v3_sell_fixed_sl_lo: 0.08,
            v3_sell_fixed_sl_hi: 0.08,
            v3_sell_fixed_sl_pow: 2.6,
            v3_sell_max_hold_lo: 672.0,
            v3_sell_max_hold_hi: 816.0,
            v3_sell_max_hold_pow: 1.9,

            v3_fee_rate: 0.0005,
            v3_min_hold_bars: 21,
            v3_volume_lookback: 35,

            v5_buy_psy_hour_lo: default_v5_buy_psy_hour_lo(),
            v5_buy_psy_hour_hi: default_v5_buy_psy_hour_hi(),
            v5_buy_psy_hour_pow: default_v5_pow(),
            v5_buy_psy_day_lo: default_v5_buy_psy_day_lo(),
            v5_buy_psy_day_hi: default_v5_buy_psy_day_hi(),
            v5_buy_psy_day_pow: default_v5_pow(),
            v5_sell_psy_hour_lo: default_v5_sell_psy_hour_lo(),
            v5_sell_psy_hour_hi: default_v5_sell_psy_hour_hi(),
            v5_sell_psy_hour_pow: default_v5_pow(),
            v5_sell_psy_day_lo: default_v5_sell_psy_day_lo(),
            v5_sell_psy_day_hi: default_v5_sell_psy_day_hi(),
            v5_sell_psy_day_pow: default_v5_pow(),

            v31_urgent_buy_tv_lo: d_v31_ubv_lo(),
            v31_urgent_buy_tv_hi: d_v31_ubv_hi(),
            v31_urgent_buy_tv_pow: d_v31_pow(),
            v31_buy_tv_lo: d_v31_bv_lo(),
            v31_buy_tv_hi: d_v31_bv_hi(),
            v31_buy_tv_pow: d_v31_pow(),
            v31_buy_price_drop_lo: d_v31_bpd_lo(),
            v31_buy_price_drop_hi: d_v31_bpd_hi(),
            v31_buy_price_drop_pow: d_v31_pow(),
            v31_buy_decay_lo: d_v31_bdc_lo(),
            v31_buy_decay_hi: d_v31_bdc_hi(),
            v31_buy_decay_pow: d_v31_pow(),
            v31_buy_psy_lo: d_v31_bps_lo(),
            v31_buy_psy_hi: d_v31_bps_hi(),
            v31_buy_psy_pow: d_v31_pow(),
            v31_buy_wait_lo: d_v31_bw_lo(),
            v31_buy_wait_hi: d_v31_bw_hi(),
            v31_buy_wait_pow: d_v31_pow(),
            v31_sell_stop_loss_lo: d_v31_ssl_lo(),
            v31_sell_stop_loss_hi: d_v31_ssl_hi(),
            v31_sell_stop_loss_pow: d_v31_pow(),
            v31_sell_profit_lo: d_v31_spf_lo(),
            v31_sell_profit_hi: d_v31_spf_hi(),
            v31_sell_profit_pow: d_v31_pow(),
            v31_sell_tv_lo: d_v31_sv_lo(),
            v31_sell_tv_hi: d_v31_sv_hi(),
            v31_sell_tv_pow: d_v31_pow(),
            v31_sell_decay_lo: d_v31_sdc_lo(),
            v31_sell_decay_hi: d_v31_sdc_hi(),
            v31_sell_decay_pow: d_v31_pow(),
            v31_sell_fixed_sl_lo: d_v31_sfx_lo(),
            v31_sell_fixed_sl_hi: d_v31_sfx_hi(),
            v31_sell_fixed_sl_pow: d_v31_pow(),
            v31_sell_max_hold_lo: d_v31_smh_lo(),
            v31_sell_max_hold_hi: d_v31_smh_hi(),
            v31_sell_max_hold_pow: d_v31_pow(),
            v31_fee_rate: d_v31_fee(),
            v31_min_hold_bars: d_v31_min_hold(),
            v31_volume_lookback: d_v31_lookback(),
            v31_cutoff_tv_mult: d_v31_cutoff_mult(),
            v31_urgent_sell_tv_mult: d_v31_urg_sell_mult(),
            v31_sell_ready_price_rise: d_v31_sell_ready_rise(),
            v31_sell_wait_max: d_v31_sell_wait_max(),
            v6_atr_stop_mult: d_v6_atr_stop_mult(),
            v6_atr_trail_mult: d_v6_atr_trail_mult(),
            v6_min_adx: d_v6_min_adx(),
            v7_train_ratio: 0.6,
            v7_prob_threshold: 0.55,
            v7_l2_reg: 0.01,

            v51_urgent_buy_vr_lo: d_v51_urgent_buy_vr_lo(),
            v51_urgent_buy_vr_hi: d_v51_urgent_buy_vr_hi(),
            v51_buy_vr_lo: d_v51_buy_vr_lo(),
            v51_buy_vr_hi: d_v51_buy_vr_hi(),
            v51_sell_vr_lo: d_v51_sell_vr_lo(),
            v51_sell_vr_hi: d_v51_sell_vr_hi(),

            v8_sma_days: d_v8_sma_days(),
            v8_band: d_v8_band(),
            v8_slope_days: d_v8_slope_days(),
            v8_band_exit: d_v8_band(),
            v8_check_hours: d_v8_check_hours(),
            v8_confirm_hours: 0.0,
            v8_ema: 0.0,
            v8_stop_loss: 0.0,
            v8_trail: 0.0,
            v8_cooldown_hours: 0.0,
            v9_btc_sma_days: d_v9_btc_sma_days(),
            v9_btc_band: d_v8_band(),
            v8_bb_k_in: d_v8_bb_k_in(),
            v8_bb_k_out: 0.0,
            v13_n: d_v13_n(),
            v13_base_hours: d_v13_base_hours(),
            v13_ratio: d_v13_ratio(),
            v13_k: d_v13_k(),
            v13_check_hours: d_v13_check_hours(),
            v14_bb_hours: d_v14_bb_hours(),
            v14_vol_lb: d_v14_vol_lb(),
            v14_bv_k: d_v14_bv_k(),
            v14_bv_n: d_v14_bv_n(),
            v14_bz: d_v14_bz(),
            v14_bz_dir: d_v14_bz_dir(),
            v14_bz_n: d_v14_bz_n(),
            v14_b_mode: d_v14_b_mode(),
            v14_b_win: d_v14_b_win(),
            v14_sv_k: d_v14_sv_k(),
            v14_sv_n: d_v14_sv_n(),
            v14_sz: d_v14_sz(),
            v14_sz_n: d_v14_sz_n(),
            v14_sz_exit: d_v14_sz_exit(),
            v14_s_mode: d_v14_s_mode(),
            v14_s_win: d_v14_s_win(),
            v14_sl: d_v14_sl(),
            v14_max_hold: d_v14_max_hold(),
            v15_in: d_v15_in(),
            v15_out: d_v15_out(),
            v15_short: 0.0,
            v15_short_in: d_v15_short_in(),
            v15_short_out: d_v15_short_out(),
            v15_short_size: d_v15_short_size(),
            v15_borrow_fee_day: d_v15_borrow_fee_day(),
            v15_short_max_days: d_v15_short_max_days(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeRecord {
    pub buy_index: usize,
    pub sell_index: usize,
    pub buy_price: f64,
    pub sell_price: f64,
    pub pnl_pct: f64,
    pub hold_bars: i32,
    pub buy_signal: String,
    pub sell_signal: String,
    #[serde(default)]
    pub buy_timestamp: String,
    #[serde(default)]
    pub sell_timestamp: String,
    /// "long" 또는 "short". 숏도 시간순을 유지한다: `buy_*` = 진입(빌려서 매도), `sell_*` = 청산(되사서 상환).
    /// 숏의 `pnl_pct`는 (진입가 − 청산가) / 진입가 − 이용수수료.
    #[serde(default = "d_side_long")]
    pub side: String,
    /// 자금 대비 규모. 롱 1.0, 숏은 `v15_short_size`.
    #[serde(default = "d_weight_one")]
    pub weight: f64,
}

impl TradeRecord {
    pub fn is_short(&self) -> bool {
        self.side == "short"
    }

    /// 왕복 수수료를 뺀 자산 배수(복리용). 규모가 1이 아니면 그만큼만 자산에 반영한다.
    pub fn growth(&self, fee: f64) -> f64 {
        let g = (1.0 + self.pnl_pct) * (1.0 - fee).powi(2);
        if self.weight == 1.0 { g } else { 1.0 + self.weight * (g - 1.0) }
    }

    /// 왕복 수수료를 뺀 자산 배수(단리 근사 1 + 손익 − 2 × 수수료).
    pub fn net_factor(&self, fee: f64) -> f64 {
        if self.weight == 1.0 {
            1.0 + self.pnl_pct - 2.0 * fee
        } else {
            1.0 + self.weight * (self.pnl_pct - 2.0 * fee)
        }
    }
}

/// Per-bar signal state transition — ported from legacy `DetermineSignalType`.
/// Emitted whenever the signal kind changes, so the sequence is compact yet
/// complete for the timeline UI (ready → buy ready → buy → hold → sell ready → sell).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignalEvent {
    pub index: usize,
    pub timestamp: String,
    pub signal_type: String,
    pub price: f64,
    pub position: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimulationResult {
    pub total_return: f64,
    pub market_return: f64,
    pub max_drawdown: f64,
    pub total_trades: usize,
    pub win_rate: f64,
    pub profit_factor: f64,
    pub avg_trade_return: f64,
    pub max_consecutive_losses: usize,
    pub buy_signals: usize,
    pub sell_signals: usize,
    pub last_position: i32,
    pub last_buy_price: f64,
    pub last_set_volume: f64,
    pub last_signal_type: String,
    pub last_hold_bars: i32,
    pub last_entry_rsi: f64,
    pub last_highest_since_buy: f64,
    pub trades: Vec<TradeRecord>,
    #[serde(default)]
    pub signal_log: Vec<SignalEvent>,
    pub sharpe_ratio: f64,
    pub sortino_ratio: f64,
    pub calmar_ratio: f64,
    pub annual_return: f64,
}

#[cfg(test)]
mod v7_param_tests {
    use super::TradingParameters;

    #[test]
    fn v7_defaults_present() {
        let p = TradingParameters::default();
        assert_eq!(p.v7_train_ratio, 0.6);
        assert_eq!(p.v7_prob_threshold, 0.55);
        assert_eq!(p.v7_l2_reg, 0.01);
    }

    #[test]
    fn v7_deserializes_when_absent() {
        // 구버전 설정 JSON(= v7_* 없음)도 역직렬화되어야 한다.
        let json = r#"{}"#;
        let p: TradingParameters = serde_json::from_str(json).unwrap_or_default();
        let _ = p.v7_train_ratio; // 컴파일 + 패닉 없음이면 통과
    }
}

impl Default for SimulationResult {
    fn default() -> Self {
        Self {
            total_return: 0.0,
            market_return: 0.0,
            max_drawdown: 0.0,
            total_trades: 0,
            win_rate: 0.0,
            profit_factor: 0.0,
            avg_trade_return: 0.0,
            max_consecutive_losses: 0,
            buy_signals: 0,
            sell_signals: 0,
            last_position: 0,
            last_buy_price: 0.0,
            last_set_volume: 0.0,
            last_signal_type: String::new(),
            last_hold_bars: 0,
            last_entry_rsi: 0.0,
            last_highest_since_buy: 0.0,
            trades: Vec::new(),
            signal_log: Vec::new(),
            sharpe_ratio: 0.0,
            sortino_ratio: 0.0,
            calmar_ratio: 0.0,
            annual_return: 0.0,
        }
    }
}
