use crate::core::engine::push_signal;
use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradeRecord, TradingParameters};
use std::collections::HashMap;

use super::Strategy;

/// V8 TrendBand — 밴드형 이동평균 추세 추종 (시간봉 기준).
///
///   * 진입: 종가 > SMA(N일) × (1 + band)   [+ 실험용: SMA가 K일 전보다 높음]
///   * 청산: 종가 < SMA(N일) × (1 − band)
///   * 밴드(히스테리시스)가 평균선 근처의 잦은 진입·청산(휩쏘)을 줄이고, 기울기 조건은
///     지그재그 하락 중 가짜 반등 진입을 막는다.
///
/// 2026-10-26 추세 규칙 벤치마크(22개 규칙)와 NSGA-II 워크포워드(프로토콜 9종)에서 ETH 단순 보유와
/// V5를 모두 이겼다. 기울기 조건은 거의 모든 프로토콜에서 성과를 낮춰 등록 버전(V8)은 끈다
/// (Manual/strategy-v8-trend-band.md).
/// 체결은 다른 전략과 같이 신호 봉 종가, 수수료는 `v3_fee_rate`(진입·청산 봉에 1회씩).
pub struct TrendBandV8Strategy {
    /// true면 기울기 조건(`v8_slope_days`)을 켠다 — 워크포워드 비교용 변형(V8+Slope).
    pub with_slope: bool,
    /// 확장 스위치 — 켠 확장만 해당 파라미터를 읽고 최적화 범위에 추가한다. 전부 끄면 등록 V8.
    pub ext: V8Ext,
}

/// V8 확장 스위치 (워크포워드 일괄 검증용, 2026-10-26).
#[derive(Debug, Clone, Copy, Default)]
pub struct V8Ext {
    /// 기간 1일·밴드 0.1% 단위로 촘촘하게 탐색
    pub fine: bool,
    /// 진입 밴드(`v8_band`)와 청산 밴드(`v8_band_exit`) 분리
    pub split_band: bool,
    /// 판정 주기 `v8_check_hours` (24 = 일봉 종가에만 판정)
    pub check: bool,
    /// 진입 조건 `v8_confirm_hours` 시간 연속 유지 시 진입
    pub confirm: bool,
    /// SMA 대신 EMA
    pub ema: bool,
    /// 고정 손절 `v8_stop_loss` / 트레일링 `v8_trail` (매 봉 판정)
    pub stops: bool,
    /// 청산 후 `v8_cooldown_hours` 동안 재진입 금지
    pub cooldown: bool,
    /// 이동평균 기간 탐색 상한(일). 0이면 기본 200일.
    pub sma_max_days: f64,
}

impl TrendBandV8Strategy {
    /// 등록 버전 V8 (기울기·확장 없음).
    pub const fn new() -> Self {
        Self { with_slope: false, ext: V8Ext { fine: false, split_band: false, check: false, confirm: false, ema: false, stops: false, cooldown: false, sma_max_days: 0.0 } }
    }

    /// 확장을 켠 변형 (워크포워드 비교용).
    pub const fn with_ext(ext: V8Ext) -> Self {
        Self { with_slope: false, ext }
    }
}

impl Default for TrendBandV8Strategy {
    fn default() -> Self {
        Self::new()
    }
}

const BARS_PER_DAY: f64 = 24.0;

/// EMA — 처음 n봉은 NaN(SMA와 같은 워밍업), 첫 값은 n봉 단순평균으로 시드.
fn ema(close: &[f64], n: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; close.len()];
    if close.len() < n || n == 0 {
        return out;
    }
    let alpha = 2.0 / (n as f64 + 1.0);
    let mut e = close[..n].iter().sum::<f64>() / n as f64;
    out[n - 1] = e;
    for i in n..close.len() {
        e += alpha * (close[i] - e);
        out[i] = e;
    }
    out
}

pub(crate) fn sma(close: &[f64], n: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; close.len()];
    let mut sum = 0.0;
    for i in 0..close.len() {
        sum += close[i];
        if i >= n {
            sum -= close[i - n];
        }
        if i + 1 >= n {
            out[i] = sum / n as f64;
        }
    }
    out
}

impl TrendBandV8Strategy {
    /// 봉별 보유 여부 (`pos[i]` = 봉 i 종가 이후 보유). 신호는 봉 i 종가로 판정·체결.
    pub(crate) fn positions(&self, data: &[MarketData], params: &TradingParameters) -> Vec<bool> {
        let x = &self.ext;
        let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
        let n = ((params.v8_sma_days * BARS_PER_DAY).round() as usize).max(2);
        let lag = if self.with_slope { (params.v8_slope_days * BARS_PER_DAY).round() as usize } else { 0 };
        let entry_band = params.v8_band.max(0.0);
        let exit_band = if x.split_band { params.v8_band_exit.max(0.0) } else { entry_band };
        let check = if x.check { (params.v8_check_hours.round() as i64).max(1) } else { 1 };
        let confirm = if x.confirm { params.v8_confirm_hours.round().max(0.0) as usize } else { 0 };
        let cooldown = if x.cooldown { params.v8_cooldown_hours.round().max(0.0) as usize } else { 0 };
        let (stop, trail) = if x.stops { (params.v8_stop_loss.max(0.0), params.v8_trail.max(0.0)) } else { (0.0, 0.0) };
        let m = if x.ema && params.v8_ema >= 0.5 { ema(&close, n) } else { sma(&close, n) };
        // 판정 봉: 시간봉 시작 시각 기준 (k+1) % check == 0 → check = 24면 23:00 UTC 봉(일봉 종가 직전 봉)
        let is_check = |i: usize| check == 1 || (data[i].candle.timestamp.timestamp() / 3600 + 1) % check == 0;

        let mut pos = vec![false; close.len()];
        let (mut held, mut streak, mut cool) = (false, 0usize, 0usize);
        let (mut entry, mut peak) = (0.0_f64, 0.0_f64);
        for i in 0..close.len() {
            let c = close[i];
            let up = m[i].is_finite()
                && c > m[i] * (1.0 + entry_band)
                && (lag == 0 || (i >= lag && m[i - lag].is_finite() && m[i] > m[i - lag]));
            streak = if up { streak + 1 } else { 0 };
            if held {
                peak = peak.max(c);
                // 손절·트레일링은 매 봉, 추세 이탈은 판정 봉에서만
                let stop_hit = (stop > 0.0 && c < entry * (1.0 - stop)) || (trail > 0.0 && c < peak * (1.0 - trail));
                let trend_exit = is_check(i) && m[i].is_finite() && c < m[i] * (1.0 - exit_band);
                if stop_hit || trend_exit {
                    held = false;
                    cool = cooldown;
                }
            } else if cool > 0 {
                cool -= 1;
            } else if up && streak > confirm && is_check(i) {
                held = true;
                entry = c;
                peak = c;
            }
            pos[i] = held;
        }
        pos
    }
}

/// 전략이 남긴 거래 목록으로 봉별 보유 여부를 복원한다 (`pos[i]` = 봉 i 종가 이후 보유).
/// V3/V5 계열은 매수 봉에서 `hold_bars = 0`, 이후 봉마다 +1 → 끝에 열린 포지션의 매수 봉은
/// `len - 1 - last_hold_bars`.
pub(crate) fn positions_from_trades(len: usize, r: &SimulationResult) -> Vec<bool> {
    let mut pos = vec![false; len];
    for t in &r.trades {
        for p in pos.iter_mut().take(t.sell_index.min(len)).skip(t.buy_index) {
            *p = true;
        }
    }
    if r.last_position == 1 {
        let start = len.saturating_sub(1 + r.last_hold_bars.max(0) as usize);
        for p in pos.iter_mut().skip(start) {
            *p = true;
        }
    }
    pos
}

/// 숏(코인빌리기 공매도) 조건 — 자금 대비 규모와 하루 이용수수료. 숏이 없는 전략은 `NONE`.
#[derive(Debug, Clone, Copy)]
pub struct ShortTerms {
    pub size: f64,
    pub fee_day: f64,
}

// ─── 코인빌리기 조건 — 시뮬레이션 · 페이퍼 · 실거래(`services::real_short`)가 같은 값을 쓴다 ───
/// 기본 진입 LTV: 담보 = 빌리는 금액 ÷ 0.6.
pub const ENTRY_LTV: f64 = 0.60;
/// 거래소가 허용하는 최대 진입 LTV.
pub const MAX_LTV: f64 = 0.85;
/// 거래소 강제청산 LTV와 그 수수료.
pub const LIQUIDATION_LTV: f64 = 0.95;
pub const LIQUIDATION_FEE: f64 = 0.01;
/// KRW 잔고 중 담보로 넣는 최대 비율.
pub const COLLATERAL_SHARE: f64 = 0.99;
/// 거래소 한도(대여 한도 · 최대 LTV)에 두는 여유. 거래소는 빌리는 수량을 요청 시점의 현재가로 환산해
/// 한도와 비교한다(2026-12-03 신청 테스트 실측: 현재가 환산 30,000,300원 통과, 30,009,000원 거절, 한도 3,000만 원).
/// 수량은 매수호가로 계산하므로 호가 차이(1틱 ≈ 0.05%)와 계산 ~ 요청 사이의 가격 변동만큼 남긴다.
pub const LIMIT_MARGIN: f64 = 0.995;
/// 숏 규모(KRW 잔고 대비 빌리는 금액)의 상한: 잔고의 99%를 담보로 넣고 최대 LTV까지 빌린 값.
pub const MAX_SHORT_SIZE: f64 = MAX_LTV * COLLATERAL_SHARE * LIMIT_MARGIN;

/// 그 규모로 진입할 때의 LTV. 규모가 작으면 0.60으로 담보를 잡고, 담보가 잔고의 99%를 넘게 되는
/// 규모부터는 담보를 그 한도로 두므로 LTV가 규모를 따라 오른다.
pub fn entry_ltv(size: f64) -> f64 {
    (size / COLLATERAL_SHARE).max(ENTRY_LTV)
}

/// 자체 청산 LTV: 거래소 강제청산을 기다리지 않고 스스로 되사서 갚는 선. 0.80 이상, 진입 LTV보다 0.05 이상 높게.
pub fn cover_ltv(entry_ltv: f64) -> f64 {
    (entry_ltv + 0.05).max(0.80)
}

/// 숏 보유 중 LTV 때문에 끝난 청산. `fee`는 매매 수수료와 별도로 빌린 금액에 붙는 비율.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShortStop {
    pub price: f64,
    pub fee: f64,
    /// 거래 기록의 청산 사유: `liquidation`(거래소 강제청산) / `ltv_cover`(자체 청산)
    pub label: &'static str,
}

impl ShortTerms {
    pub const NONE: Self = Self { size: 0.0, fee_day: 0.0 };

    pub fn of(p: &TradingParameters) -> Self {
        Self { size: p.v15_short_size.clamp(0.0, MAX_SHORT_SIZE), fee_day: p.v15_borrow_fee_day.max(0.0) }
    }

    /// 진입가 `entry`인 숏이 이 봉에서 LTV로 청산되는지. LTV = 진입 LTV × 가격 ÷ 진입가(이용수수료 누적분은 넣지 않는다).
    ///   * 강제청산: 봉 고가가 LTV 0.95에 닿으면 그 가격(갭 상승이면 시가)에 청산, 수수료 1%
    ///   * 자체 청산: 봉 종가의 LTV가 `cover_ltv` 이상이면 종가에 청산 — 실거래는 정각 사이클에서만 LTV를 본다
    pub fn stop(&self, entry: f64, bar: &crate::models::market::Candle) -> Option<ShortStop> {
        if self.size <= 0.0 || entry <= 0.0 {
            return None;
        }
        let ltv = entry_ltv(self.size);
        let liquidation = entry * LIQUIDATION_LTV / ltv;
        if bar.high >= liquidation {
            Some(ShortStop { price: liquidation.max(bar.open), fee: LIQUIDATION_FEE, label: "liquidation" })
        } else if bar.close >= entry * cover_ltv(ltv) / ltv {
            Some(ShortStop { price: bar.close, fee: 0.0, label: "ltv_cover" })
        } else {
            None
        }
    }
}

/// 거래 목록으로 봉별 포지션을 복원한다 (+1 롱, −1 숏, 0 미보유). `positions_from_trades`의 숏 포함판.
pub(crate) fn signed_positions_from_trades(len: usize, r: &SimulationResult) -> Vec<i8> {
    let mut pos = vec![0i8; len];
    for t in &r.trades {
        let side = if t.is_short() { -1 } else { 1 };
        for p in pos.iter_mut().take(t.sell_index.min(len)).skip(t.buy_index) {
            *p = side;
        }
    }
    let last: i8 = match r.last_position {
        1 => 1,
        -1 => -1,
        _ => 0,
    };
    if last != 0 {
        let start = len.saturating_sub(1 + r.last_hold_bars.max(0) as usize);
        for p in pos.iter_mut().skip(start) {
            *p = last;
        }
    }
    pos
}

/// 봉별 보유 여부 → SimulationResult (롱 전용). 회계는 `result_from_signed`.
pub(crate) fn result_from_positions(
    data: &[MarketData],
    pos: &[bool],
    fee: f64,
    buy_label: &str,
    sell_label: &str,
) -> SimulationResult {
    let signed: Vec<i8> = pos.iter().map(|&p| p as i8).collect();
    result_from_signed(data, &signed, fee, ShortTerms::NONE, buy_label, sell_label)
}

/// 봉별 포지션(+1 롱 / −1 숏 / 0) → SimulationResult. V3/V5와 같은 회계(봉별 복리, 진입·청산 봉에
/// 수수료 1회씩, 체결가 = 해당 봉 종가)로 거래 기록·지표·라이브용 마지막 상태를 채운다.
///
/// 숏은 자금의 `st.size`만큼 빌려 판다. 빌린 수량이 고정이므로 보유 중 자산은 진입가 기준으로
/// 선형이고(가격이 x% 내리면 자산 +size × x%), 이용수수료는 보유 일수에 비례해 빠진다.
/// 수수료는 실제 매매한 규모에만 붙는다(숏 진입·청산은 `fee × size`).
pub(crate) fn result_from_signed(
    data: &[MarketData],
    pos: &[i8],
    fee: f64,
    st: ShortTerms,
    buy_label: &str,
    sell_label: &str,
) -> SimulationResult {
    let mut result = SimulationResult::default();
    if data.len() < 30 {
        return result;
    }
    let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
    let days = |a: usize, b: usize| (data[b].candle.timestamp - data[a].candle.timestamp).num_seconds() as f64 / 86400.0;
    // 숏 보유 중 자산 배수(진입 시점 = 1). `px`는 봉 i 시점의 가격(보통 종가, LTV 청산 봉은 청산가)
    let short_rel = |entry: f64, entry_idx: usize, i: usize, px: f64| {
        (1.0 + st.size * (1.0 - px / entry) - st.size * st.fee_day * days(entry_idx, i)).max(1e-9)
    };
    let notional = |p: i32| if p < 0 { st.size } else { p as f64 };
    let mut previous_position: i32 = pos[0] as i32;
    let (mut buy_price, mut buy_index, mut hold_bars, mut highest) = (close[0], 0usize, 0i32, close[0]);
    let mut prev_signal_type = String::from("ready");
    let mut strategy_returns: Vec<f64> = Vec::with_capacity(close.len());
    let mut market_returns: Vec<f64> = Vec::with_capacity(close.len());
    let (mut wins, mut sum_wins, mut sum_losses) = (0usize, 0.0_f64, 0.0_f64);
    let (mut consecutive_losses, mut max_consecutive_losses) = (0usize, 0usize);
    let mut trade_returns: Vec<f64> = Vec::new();

    // LTV로 청산된 숏 구간. 전략이 숏을 벗어날 때까지 미보유로 둔다 — 실거래도 청산 뒤에는 다음 숏 진입
    // 신호(전략이 미보유 → 숏으로 바뀌는 봉)까지 다시 빌리지 않는다.
    let mut stopped = false;

    for i in 1..close.len() {
        let c = close[i];
        if pos[i] >= 0 {
            stopped = false;
        }
        let stop = if previous_position < 0 { st.stop(buy_price, &data[i].candle) } else { None };
        if stop.is_some() && pos[i] < 0 {
            stopped = true;
        }
        let position = if stopped { 0 } else { pos[i] as i32 };
        // 숏을 끝내는 가격: LTV 청산이면 그 가격, 아니면 종가
        let exit = stop.map_or(c, |s| s.price);
        let stop_fee = stop.map_or(0.0, |s| s.fee);

        // 이 봉의 수익은 직전 포지션 기준 — 진입가를 바꾸기 전에 먼저 계산한다
        let bar = (c - close[i - 1]) / close[i - 1];
        market_returns.push(bar);
        let mut r = if previous_position < 0 {
            (short_rel(buy_price, buy_index, i, exit) - st.size * stop_fee).max(1e-9) / short_rel(buy_price, buy_index, i - 1, close[i - 1]) - 1.0
        } else {
            previous_position as f64 * bar
        };
        if previous_position != position {
            // 매매한 규모만큼 수수료 (롱 ↔ 숏 직접 전환이면 양쪽 모두)
            r -= fee * (notional(previous_position) + notional(position));
        }
        strategy_returns.push(r);

        if previous_position != 0 {
            hold_bars += 1;
            highest = highest.max(c);
        }
        if previous_position != 0 && previous_position != position {
            let short = previous_position < 0;
            let pnl = if short {
                (buy_price - exit) / buy_price - st.fee_day * days(buy_index, i) - stop_fee
            } else {
                (c - buy_price) / buy_price
            };
            trade_returns.push(pnl);
            if pnl > 0.0 {
                wins += 1;
                sum_wins += pnl;
                consecutive_losses = 0;
            } else {
                sum_losses += pnl.abs();
                consecutive_losses += 1;
                max_consecutive_losses = max_consecutive_losses.max(consecutive_losses);
            }
            result.trades.push(TradeRecord {
                buy_index,
                sell_index: i,
                buy_price,
                sell_price: if short { exit } else { c },
                pnl_pct: pnl,
                hold_bars,
                buy_signal: if short { "short".into() } else { buy_label.into() },
                sell_signal: if short { stop.map_or("cover", |s| s.label).into() } else { sell_label.into() },
                buy_timestamp: data[buy_index].candle.timestamp.to_rfc3339(),
                sell_timestamp: data[i].candle.timestamp.to_rfc3339(),
                side: if short { "short".into() } else { "long".into() },
                weight: if short { st.size } else { 1.0 },
            });
            // 주문 방향 기준으로 센다: 롱 청산은 매도, 숏 청산은 매수
            if short {
                result.buy_signals += 1;
            } else {
                result.sell_signals += 1;
            }
            hold_bars = 0;
            highest = 0.0;
        }
        if position != 0 && previous_position != position {
            buy_price = c;
            buy_index = i;
            hold_bars = 0;
            highest = c;
            if position < 0 {
                result.sell_signals += 1;
            } else {
                result.buy_signals += 1;
            }
        }

        push_signal(&mut result.signal_log, &mut prev_signal_type, i, data, position, 0, 0, previous_position);
        previous_position = position;
    }

    let total_return = strategy_returns.iter().map(|r| 1.0 + r).product::<f64>() - 1.0;
    let market_return = market_returns.iter().map(|r| 1.0 + r).product::<f64>() - 1.0;
    let days = ((data[data.len() - 1].candle.timestamp - data[0].candle.timestamp).num_seconds() as f64 / 86400.0).max(1.0);
    let annual_return = (1.0 + total_return).max(0.0).powf(365.0 / days) - 1.0;
    let len = strategy_returns.len().max(1) as f64;
    let mean = strategy_returns.iter().sum::<f64>() / len;
    let std = (strategy_returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / len).sqrt();
    let downside: Vec<f64> = strategy_returns.iter().copied().filter(|r| *r < 0.0).collect();
    let down_std = (downside.iter().map(|r| r * r).sum::<f64>() / downside.len().max(1) as f64).sqrt();
    let ann = (365.0_f64 * 24.0).sqrt();
    let (mut eq, mut peak, mut max_dd) = (1.0_f64, 1.0_f64, 0.0_f64);
    for r in &strategy_returns {
        eq *= 1.0 + r;
        peak = peak.max(eq);
        max_dd = max_dd.max((peak - eq) / peak);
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
    } else if sum_wins > 0.0 {
        f64::INFINITY
    } else {
        0.0
    };
    result.sharpe_ratio = if std > 0.0 { mean / std * ann } else { 0.0 };
    result.sortino_ratio = if downside.len() > 1 && down_std > 0.0 { mean / down_std * ann } else { 0.0 };
    result.calmar_ratio = if max_dd > 0.0 { annual_return / max_dd } else { 0.0 };
    let last = previous_position;
    result.last_position = last;
    result.last_buy_price = if last != 0 { buy_price } else { 0.0 };
    result.last_hold_bars = if last != 0 { hold_bars } else { 0 };
    result.last_highest_since_buy = if last == 1 { highest } else { 0.0 };
    result.last_signal_type = match last {
        1 => "holding".into(),
        -1 => "short".into(),
        _ => "idle".into(),
    };
    result
}

/// 마지막 봉 포함/제외 두 시뮬레이션의 포지션 전이로 최신 신호를 판정 (V8 / V5+8 공용).
pub(crate) fn latest_by_position(prev: &SimulationResult, full: &SimulationResult, position: &PositionState) -> TradingSignal {
    let signal_type = if position.position == 0 {
        if full.last_position == 1 && prev.last_position == 0 { SignalType::Buy } else { SignalType::Hold }
    } else if full.last_position == 0 && prev.last_position == 1 {
        SignalType::Sell
    } else {
        SignalType::Hold
    };
    TradingSignal { signal_type, confidence: None, metadata: HashMap::new() }
}

impl Strategy for TrendBandV8Strategy {
    fn name(&self) -> &str {
        if self.with_slope { "Trend Band (V8+Slope)" } else { "Trend Band (V8)" }
    }

    fn description(&self) -> &str {
        "SMA trend following with hysteresis band (+ optional rising-SMA filter), hourly bars"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        result_from_positions(data, &self.positions(data, params), params.v3_fee_rate, "v8_trend_up", "v8_trend_down")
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
        let x = &self.ext;
        let (day_step, band_step) = if x.fine { (1.0, 0.001) } else { (5.0, 0.005) };
        let range = |name: &str, min: f64, max: f64, step: f64| ParameterRange { name: name.into(), min, max, step };
        let sma_max = if x.sma_max_days > 0.0 { x.sma_max_days } else { 200.0 };
        let mut r = vec![range("v8_sma_days", 10.0, sma_max, day_step), range("v8_band", 0.0, 0.08, band_step)];
        if self.with_slope {
            r.push(range("v8_slope_days", 0.0, 20.0, 1.0));
        }
        if x.split_band {
            r.push(range("v8_band_exit", 0.0, 0.08, band_step));
        }
        if x.check {
            r.push(range("v8_check_hours", 1.0, 24.0, 1.0));
        }
        if x.confirm {
            r.push(range("v8_confirm_hours", 0.0, 72.0, 2.0));
        }
        if x.ema {
            r.push(range("v8_ema", 1.0, 1.0, 1.0)); // 변형에서 EMA 고정
        }
        if x.stops {
            r.push(range("v8_stop_loss", 0.0, 0.2, 0.01));
            r.push(range("v8_trail", 0.0, 0.3, 0.01));
        }
        if x.cooldown {
            r.push(range("v8_cooldown_hours", 0.0, 168.0, 6.0));
        }
        r.push(ParameterRange { name: "v3_fee_rate".into(), min: 0.0, max: 0.005, step: 0.0001 });
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::market::Candle;

    fn market(prices: &[f64]) -> Vec<MarketData> {
        prices
            .iter()
            .enumerate()
            .map(|(i, &p)| MarketData {
                candle: Candle {
                    timestamp: chrono::DateTime::from_timestamp(1_600_000_000 + i as i64 * 3600, 0).unwrap(),
                    open: p,
                    high: p,
                    low: p,
                    close: p,
                    volume: 1.0,
                },
                indicators: Default::default(),
            })
            .collect()
    }

    fn params(days: f64, band: f64, slope: f64) -> TradingParameters {
        TradingParameters { v8_sma_days: days, v8_band: band, v8_slope_days: slope, ..Default::default() }
    }

    #[test]
    fn enters_on_uptrend_and_exits_on_breakdown() {
        // 10일 평탄 → 10일 상승 → 10일 하락 (시간봉)
        let mut p: Vec<f64> = vec![100.0; 240];
        p.extend((1..=240).map(|i| 100.0 + i as f64 * 0.2));
        p.extend((1..=240).map(|i| 148.0 - i as f64 * 0.3));
        let r = TrendBandV8Strategy::new().run_simulation(&market(&p), &params(3.0, 0.01, 0.0));
        assert_eq!(r.total_trades, 1, "상승에서 1회 진입, 하락에서 청산");
        assert!(r.trades[0].buy_index > 240 && r.trades[0].sell_index > 480);
        assert_eq!(r.last_position, 0);
    }

    #[test]
    fn band_suppresses_whipsaw_around_the_average() {
        // 평균 근처에서 ±0.5% 진동 — 밴드 0이면 잦은 매매, 2%면 매매 없음
        let p: Vec<f64> = (0..2000).map(|i| 100.0 * (1.0 + 0.005 * ((i as f64) * 0.7).sin())).collect();
        let s = TrendBandV8Strategy::new();
        let none = s.run_simulation(&market(&p), &params(2.0, 0.0, 0.0)).total_trades;
        let banded = s.run_simulation(&market(&p), &params(2.0, 0.02, 0.0)).total_trades;
        assert!(none > 10, "밴드 0: {none}");
        assert_eq!(banded, 0);
    }

    #[test]
    fn extensions_change_behaviour_only_when_enabled() {
        // 상승 후 −7% 눌림 → 재상승. SMA 10일(240봉)은 멀리 아래라 기본 V8은 버티고,
        // 트레일링 5%만 눌림에서 청산한다. 확장을 끈 기본 V8은 v8_trail 값을 무시해야 한다.
        let mut p: Vec<f64> = vec![100.0; 240];
        p.extend((1..=240).map(|i| 100.0 + i as f64 * 0.3));
        p.extend((1..=24).map(|i| 172.0 - i as f64 * 0.5));
        p.extend((1..=240).map(|i| 160.0 + i as f64 * 0.2));
        let mut prm = params(10.0, 0.01, 0.0);
        prm.v8_trail = 0.05;
        let base = TrendBandV8Strategy::new().run_simulation(&market(&p), &prm);
        let stops = TrendBandV8Strategy::with_ext(V8Ext { stops: true, ..Default::default() }).run_simulation(&market(&p), &prm);
        assert_eq!(base.total_trades, 0, "기본 V8은 눌림에서 청산하지 않음");
        assert_eq!(stops.total_trades, 1, "트레일링 5%가 눌림에서 청산");
        // 재진입 대기 168시간이면 청산 직후 재진입하지 못해 마지막 포지션이 더 늦게 시작된다
        prm.v8_cooldown_hours = 168.0;
        let cd = TrendBandV8Strategy::with_ext(V8Ext { stops: true, cooldown: true, ..Default::default() }).run_simulation(&market(&p), &prm);
        assert_eq!(cd.last_position, 1);
        assert!(cd.last_hold_bars < stops.last_hold_bars);
    }

    #[test]
    fn daily_check_only_acts_on_daily_close_bar() {
        let mut p: Vec<f64> = vec![100.0; 240];
        p.extend((1..=240).map(|i| 100.0 + i as f64 * 0.3));
        let mut prm = params(3.0, 0.01, 0.0);
        prm.v8_check_hours = 24.0;
        let s = TrendBandV8Strategy::with_ext(V8Ext { check: true, ..Default::default() });
        let r = s.run_simulation(&market(&p), &prm);
        assert_eq!(r.buy_signals, 1);
        let t = market(&p)[r.trades.first().map(|t| t.buy_index).unwrap_or_else(|| p.len() - 1 - r.last_hold_bars as usize)].candle.timestamp;
        assert_eq!((t.timestamp() / 3600 + 1) % 24, 0, "일봉 종가 직전 봉에서만 진입");
    }

    #[test]
    fn slope_filter_blocks_entries_in_falling_average() {
        // 장기 하락 중 짧은 반등 — 평균이 아직 하락 중이면 기울기 조건이 진입을 막는다
        let mut p: Vec<f64> = (0..1200).map(|i| 200.0 - i as f64 * 0.08).collect();
        p.extend((1..=48).map(|i| 104.0 + i as f64 * 0.4));
        let s = TrendBandV8Strategy { with_slope: true, ext: V8Ext::default() };
        let no_slope = s.run_simulation(&market(&p), &params(2.0, 0.0, 0.0));
        let slope = s.run_simulation(&market(&p), &params(2.0, 0.0, 10.0));
        assert_eq!(no_slope.last_position, 1, "기울기 없으면 반등에 진입");
        assert_eq!(slope.last_position, 0, "10일 기울기 조건이 진입 차단");
    }
}
