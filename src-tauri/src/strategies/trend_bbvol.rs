use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use std::collections::HashMap;

use super::trend_band_v8::{latest_by_position, result_from_positions, sma};
use super::trend_btc_v9::btc_filter;
use super::Strategy;

/// V14 [실험적] — **볼린저 밴드 × 상대 거래량 시나리오** + V9 BTC 추세 필터. 매수·매도 각각 두 조건(거래량 A, BB B)을
/// 결합 방식(동시 / 순서 / 둘 중 하나)으로 묶는다. 모든 시점·횟수·결합 방식이 최적화 변수다.
///
/// 지표
///   * 상대 거래량 = 이번 봉 거래량 ÷ 직전 `v14_vol_lb`시간 평균 (V5.1과 같은 방식)
///   * 밴드 위치 z = (종가 − SMA) ÷ σ, 기간 `v14_bb_hours`
///
/// 매수 (미보유, BTC 필터 통과 시)
///   * A: 상대 거래량 ≥ `v14_bv_k`인 봉이 `v14_bv_n`시간 연속
///   * B: z가 `v14_bz` 이상(`v14_bz_dir` ≥ 0.5, 돌파) 또는 이하(눌림)인 봉이 `v14_bz_n`시간 연속
///   * `v14_b_mode`: 0 = 동시(A∧B), 1 = 순서(A 후 `v14_b_win`시간 안에 B), 2 = 둘 중 하나(A∨B)
/// 매도 (보유 중)
///   * A: 상대 거래량 ≥ `v14_sv_k`인 봉이 `v14_sv_n`시간 연속
///   * B: z ≥ `v14_sz`인 봉이 `v14_sz_n`시간 연속(`v14_sz_exit` < 0.5, 터치) 또는
///        그만큼 연속 터치한 뒤 z < `v14_sz`로 내려오는 봉(≥ 0.5, 이탈)
///   * `v14_s_mode` · `v14_s_win`: 매수와 같은 결합
///   * 안전장치: 손절 −`v14_sl`, 최대 보유 `v14_max_hold`시간, BTC 필터 꺼짐
///
/// 2026-10-31 검증(Manual/strategy-v14-bb-volume.md): 4개 조건 +171 ~ +216%로 V9-BB(+250 ~ +417%)에 미달.
/// 최적화는 "거래량 후 BB 돌파 매수 + 상단 이탈 매도"로 수렴했다. 실험용으로 등록.
pub struct TrendBbVolStrategy;

const MAX_BARS: usize = 4800;

/// 조건이 연속으로 참인 봉 수 (끝나는 봉 기준).
fn runs(cond: impl Iterator<Item = bool>) -> Vec<usize> {
    let mut r = 0usize;
    cond.map(|c| {
        r = if c { r + 1 } else { 0 };
        r
    })
    .collect()
}

fn rel_volume(vol: &[f64], lb: usize) -> Vec<f64> {
    let mut sum = 0.0;
    (0..vol.len())
        .map(|i| {
            let r = if i >= lb && sum > 0.0 { vol[i] / (sum / lb as f64) } else { 0.0 };
            sum += vol[i];
            if i >= lb {
                sum -= vol[i - lb];
            }
            r
        })
        .collect()
}

fn band_z(close: &[f64], n: usize) -> Vec<f64> {
    let m = sma(close, n);
    let mut out = vec![f64::NAN; close.len()];
    let Some(&x0) = close.first() else { return out };
    let (mut s, mut s2) = (0.0, 0.0);
    for i in 0..close.len() {
        let d = close[i] - x0;
        s += d;
        s2 += d * d;
        if i >= n {
            let o = close[i - n] - x0;
            s -= o;
            s2 -= o * o;
        }
        if i + 1 >= n {
            let mu = s / n as f64;
            let sd = (s2 / n as f64 - mu * mu).max(0.0).sqrt();
            if sd > 0.0 && m[i].is_finite() {
                out[i] = (close[i] - m[i]) / sd;
            }
        }
    }
    out
}

/// 두 조건 결합. `a_seen` = A가 마지막으로 참이었던 봉.
fn combine(mode: f64, a: bool, b: bool, a_seen: Option<usize>, i: usize, win: usize) -> bool {
    match mode.round() as i64 {
        0 => a && b,
        1 => b && a_seen.is_some_and(|t| i - t <= win),
        _ => a || b,
    }
}

impl TrendBbVolStrategy {
    fn positions(&self, data: &[MarketData], p: &TradingParameters) -> Vec<bool> {
        let close: Vec<f64> = data.iter().map(|d| d.candle.close).collect();
        let vol: Vec<f64> = data.iter().map(|d| d.candle.volume.max(0.0)).collect();
        let rv = rel_volume(&vol, (p.v14_vol_lb.round() as usize).max(1));
        let z = band_z(&close, (p.v14_bb_hours.round() as usize).clamp(2, MAX_BARS));
        let btc = btc_filter(data, p.v9_btc_sma_days, p.v9_btc_band);

        let bv = runs(rv.iter().map(|&r| r >= p.v14_bv_k));
        let up = p.v14_bz_dir >= 0.5;
        let bz = runs(z.iter().map(|&x| x.is_finite() && if up { x >= p.v14_bz } else { x <= p.v14_bz }));
        let sv = runs(rv.iter().map(|&r| r >= p.v14_sv_k));
        let sz = runs(z.iter().map(|&x| x.is_finite() && x >= p.v14_sz));
        let n = |v: f64| (v.round() as usize).max(1);
        let (bv_n, bz_n, sv_n, sz_n) = (n(p.v14_bv_n), n(p.v14_bz_n), n(p.v14_sv_n), n(p.v14_sz_n));
        let (b_win, s_win) = (n(p.v14_b_win), n(p.v14_s_win));
        let exit_on_drop = p.v14_sz_exit >= 0.5;
        let max_hold = n(p.v14_max_hold);

        let (mut held, mut entry, mut bars) = (false, 0.0, 0usize);
        let (mut buy_a_seen, mut sell_a_seen): (Option<usize>, Option<usize>) = (None, None);
        (0..close.len())
            .map(|i| {
                let buy_a = bv[i] >= bv_n;
                let sell_a = sv[i] >= sv_n;
                if buy_a {
                    buy_a_seen = Some(i);
                }
                if sell_a {
                    sell_a_seen = Some(i);
                }
                if !held {
                    let buy_b = bz[i] >= bz_n;
                    if btc[i] && combine(p.v14_b_mode, buy_a, buy_b, buy_a_seen, i, b_win) {
                        held = true;
                        entry = close[i];
                        bars = 0;
                        sell_a_seen = None; // 매도 순서 조건은 진입 이후 신호만 센다
                    }
                } else {
                    bars += 1;
                    let sell_b = if exit_on_drop { i > 0 && sz[i] == 0 && sz[i - 1] >= sz_n } else { sz[i] >= sz_n };
                    let signal = combine(p.v14_s_mode, sell_a, sell_b, sell_a_seen, i, s_win);
                    if signal || close[i] <= entry * (1.0 - p.v14_sl) || bars >= max_hold || !btc[i] {
                        held = false;
                        buy_a_seen = None; // 청산 후 새 거래량 신호부터 다시 센다
                    }
                }
                held
            })
            .collect()
    }
}

impl Strategy for TrendBbVolStrategy {
    fn name(&self) -> &str {
        "BB × Volume Scenario + BTC (V14) [실험적]"
    }

    fn description(&self) -> &str {
        "Buy/sell each combine a relative-volume streak and a Bollinger position streak (simultaneous / sequential / either), all optimizable (experimental)"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        result_from_positions(data, &self.positions(data, params), params.v3_fee_rate, "bbv_buy", "bbv_sell")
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
        let mut r = vec![
            range("v14_bb_hours", 24.0, 2400.0, 6.0),
            range("v14_vol_lb", 12.0, 240.0, 12.0),
            range("v14_bv_k", 1.0, 10.0, 0.1),
            range("v14_bv_n", 1.0, 24.0, 1.0),
            range("v14_bz", -3.0, 3.0, 0.1),
            range("v14_bz_dir", 0.0, 1.0, 1.0),
            range("v14_bz_n", 1.0, 24.0, 1.0),
            range("v14_b_mode", 0.0, 2.0, 1.0),
            range("v14_b_win", 1.0, 72.0, 1.0),
            range("v14_sv_k", 1.0, 10.0, 0.1),
            range("v14_sv_n", 1.0, 24.0, 1.0),
            range("v14_sz", -1.0, 4.0, 0.1),
            range("v14_sz_n", 1.0, 24.0, 1.0),
            range("v14_sz_exit", 0.0, 1.0, 1.0),
            range("v14_s_mode", 0.0, 2.0, 1.0),
            range("v14_s_win", 1.0, 72.0, 1.0),
            range("v14_sl", 0.01, 0.30, 0.005),
            range("v14_max_hold", 24.0, 2400.0, 24.0),
        ];
        r.push(range("v9_btc_sma_days", 20.0, 200.0, 10.0));
        r.push(range("v9_btc_band", 0.0, 0.08, 0.005));
        r.push(range("v3_fee_rate", 0.0, 0.005, 0.0001));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::market::{Candle, IndicatorSet};

    fn market(p: &[f64], v: &[f64]) -> Vec<MarketData> {
        p.iter()
            .zip(v)
            .enumerate()
            .map(|(i, (&e, &vol))| MarketData {
                candle: Candle { timestamp: chrono::DateTime::from_timestamp(1_600_000_000 + i as i64 * 3600, 0).unwrap(), open: e, high: e, low: e, close: e, volume: vol },
                indicators: IndicatorSet { ref_close: 100.0 + i as f64, ..Default::default() }, // BTC 상승 → 필터 통과
            })
            .collect()
    }

    /// 매수: 거래량 3배 3시간 연속(A) — 둘 중 하나 모드, BB 조건은 불가능하게.
    /// 매도: z ≥ 1 터치 2시간 연속(B) — 둘 중 하나 모드, 거래량 조건은 불가능하게.
    fn params() -> TradingParameters {
        TradingParameters {
            v14_bb_hours: 48.0, v14_vol_lb: 24.0,
            v14_bv_k: 3.0, v14_bv_n: 3.0, v14_bz: 9.0, v14_bz_dir: 1.0, v14_bz_n: 1.0, v14_b_mode: 2.0, v14_b_win: 12.0,
            v14_sv_k: 99.0, v14_sv_n: 1.0, v14_sz: 1.0, v14_sz_n: 2.0, v14_sz_exit: 0.0, v14_s_mode: 2.0, v14_s_win: 12.0,
            v14_sl: 0.5, v14_max_hold: 2400.0,
            v9_btc_sma_days: 2.0, v9_btc_band: 0.0,
            ..Default::default()
        }
    }

    fn scenario() -> (Vec<f64>, Vec<f64>) {
        // 평탄(잡음) 200봉 → 거래량 3연속 급증 → 가격 상승 → 고점 유지
        let mut p: Vec<f64> = (0..200).map(|i| 100.0 + if i % 2 == 0 { 0.2 } else { -0.2 }).collect();
        let mut v = vec![1.0; 200];
        p.extend([100.0, 100.0, 100.0]);
        v.extend([5.0, 5.0, 5.0]);
        p.extend((1..=30).map(|i| 100.0 + i as f64 * 0.5));
        v.extend(vec![1.0; 30]);
        (p, v)
    }

    #[test]
    fn runs_and_relative_volume() {
        assert_eq!(runs([true, true, false, true].into_iter()), vec![1, 2, 0, 1]);
        let rv = rel_volume(&[1.0, 1.0, 4.0], 2);
        assert_eq!(rv[2], 4.0);
    }

    #[test]
    fn buys_on_volume_streak_and_sells_on_band_touch_streak() {
        let (p, v) = scenario();
        let r = TrendBbVolStrategy.run_simulation(&market(&p, &v), &params());
        assert_eq!(r.total_trades, 1, "매수 1회 후 상단 2연속 터치로 매도");
        assert!(r.win_rate > 99.0);
        assert_eq!(r.last_position, 0);
    }

    #[test]
    fn two_volume_bars_are_not_enough() {
        let (mut p, mut v) = scenario();
        v[202] = 1.0; // 급증 2봉뿐
        p[202] = 100.0;
        let r = TrendBbVolStrategy.run_simulation(&market(&p, &v), &params());
        assert_eq!(r.total_trades, 0);
    }

    #[test]
    fn simultaneous_mode_requires_both() {
        let (p, v) = scenario();
        // 동시 모드 + 불가능한 BB 조건 → 매수 없음
        let pr = TradingParameters { v14_b_mode: 0.0, ..params() };
        assert_eq!(TrendBbVolStrategy.run_simulation(&market(&p, &v), &pr).total_trades, 0);
        // BB 조건을 '눌림 z ≤ 9'(항상 참)로 → 거래량 조건만 남아 매수
        let pr = TradingParameters { v14_b_mode: 0.0, v14_bz_dir: 0.0, ..params() };
        assert_eq!(TrendBbVolStrategy.run_simulation(&market(&p, &v), &pr).total_trades, 1);
    }

    #[test]
    fn stop_loss_exits() {
        let (mut p, v) = scenario();
        for x in p.iter_mut().skip(203) {
            *x = 80.0; // 진입 직후 −20%
        }
        let pr = TradingParameters { v14_sl: 0.1, ..params() };
        let r = TrendBbVolStrategy.run_simulation(&market(&p, &v), &pr);
        assert_eq!(r.total_trades, 1);
        assert!(r.win_rate < 1.0);
    }
}
