use crate::models::analysis::{EquityPoint, PeriodReport, PeriodRow, PeriodSummary};
use crate::models::market::MarketData;
use crate::models::trading::SimulationResult;
use crate::strategies::trend_band_v8::{signed_positions_from_trades, ShortTerms};
use chrono::Datelike;
use serde::{Deserialize, Serialize};

/// 기간 집계 단위 (UTC 달력 기준).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Granularity {
    Month,
    Quarter,
    Half,
    Year,
}

/// 봉 i 종가 기준 자산 (시작 1.0). 회계는 `result_from_signed`와 동일:
/// 직전 봉 포지션(+1 롱 / −1 숏)의 봉 수익을 반영, 포지션이 바뀌는 봉에서 수수료를 차감.
pub fn bar_equity(data: &[MarketData], pos: &[i8], fee: f64, st: ShortTerms) -> Vec<f64> {
    let close = |i: usize| data[i].candle.close;
    let days = |a: usize, b: usize| (data[b].candle.timestamp - data[a].candle.timestamp).num_seconds() as f64 / 86400.0;
    // 숏 보유 중 자산 배수(진입 시점 = 1): 빌린 수량 고정이라 진입가 기준 선형, 이용수수료는 일수 비례
    let rel = |entry: f64, at: usize, i: usize, px: f64| (1.0 + st.size * (1.0 - px / entry) - st.size * st.fee_day * days(at, i)).max(1e-9);
    let size = |p: i8| if p < 0 { st.size } else { p as f64 };
    let mut eq = Vec::with_capacity(data.len());
    let mut e = 1.0_f64;
    let (mut entry, mut at) = (0.0_f64, 0usize);
    // 직전 봉의 실제 포지션, LTV로 청산된 숏 구간 여부 (`result_from_signed`와 같은 규칙)
    let (mut prev, mut stopped) = (0i8, false);
    for i in 0..data.len() {
        if pos[i] >= 0 {
            stopped = false;
        }
        let stop = if i > 0 && prev < 0 { st.stop(entry, &data[i].candle) } else { None };
        if stop.is_some() && pos[i] < 0 {
            stopped = true;
        }
        let cur = if stopped { 0 } else { pos[i] };
        if i > 0 {
            let mut r = if prev < 0 {
                let (px, stop_fee) = stop.map_or((close(i), 0.0), |s| (s.price, s.fee));
                (rel(entry, at, i, px) - st.size * stop_fee).max(1e-9) / rel(entry, at, i - 1, close(i - 1)) - 1.0
            } else {
                prev as f64 * (close(i) / close(i - 1) - 1.0)
            };
            if prev != cur {
                r -= fee * (size(prev) + size(cur));
            }
            e *= 1.0 + r;
        }
        if cur < 0 && (i == 0 || prev >= 0) {
            entry = close(i);
            at = i;
        }
        eq.push(e);
        prev = cur;
    }
    eq
}

fn period_key(d: &MarketData, g: Granularity) -> (i32, u32) {
    let t = d.candle.timestamp;
    let m0 = t.month() - 1;
    let b = match g {
        Granularity::Month => m0,
        Granularity::Quarter => m0 / 3,
        Granularity::Half => m0 / 6,
        Granularity::Year => 0,
    };
    (t.year(), b)
}

fn date_str(d: &MarketData) -> String {
    d.candle.timestamp.format("%Y-%m-%d").to_string()
}

/// 구간 [from, to] 봉의 낙폭(%, 양수). 고점은 base부터 시작.
fn max_dd_pct(base: f64, series: &[f64]) -> f64 {
    let (mut peak, mut dd) = (base, 0.0_f64);
    for &v in series {
        peak = peak.max(v);
        dd = dd.max((peak - v) / peak);
    }
    dd * 100.0
}

/// 상승 포착률·하락 방어율. 그룹이 비었거나 B&H 합이 0이면 None.
fn capture(rows: &[PeriodRow]) -> (Option<f64>, Option<f64>) {
    let ratio = |up: bool| -> Option<f64> {
        let g: Vec<&PeriodRow> = rows.iter().filter(|r| (r.bh >= 0.0) == up).collect();
        let bh: f64 = g.iter().map(|r| r.bh).sum();
        if g.is_empty() || bh == 0.0 {
            return None;
        }
        Some(g.iter().map(|r| r.ret).sum::<f64>() / bh)
    };
    (ratio(true).map(|v| v * 100.0), ratio(false).map(|v| (1.0 - v) * 100.0))
}

pub fn period_report(data: &[MarketData], result: &SimulationResult, fee: f64, st: ShortTerms, g: Granularity) -> PeriodReport {
    let pos = signed_positions_from_trades(data.len(), result);
    let eq = bar_equity(data, &pos, fee, st);
    let bh: Vec<f64> = data.iter().map(|d| d.candle.close / data[0].candle.close).collect();

    let mut rows: Vec<PeriodRow> = Vec::new();
    let (mut base_eq, mut base_bh) = (1.0_f64, 1.0_f64);
    let mut from = 0;
    while from < data.len() {
        let key = period_key(&data[from], g);
        let mut to = from;
        while to + 1 < data.len() && period_key(&data[to + 1], g) == key {
            to += 1;
        }
        let (end_eq, end_bh) = (eq[to], bh[to]);
        let sells = result.trades.iter().filter(|t| t.sell_index >= from && t.sell_index <= to);
        let (trades, wins) = sells.fold((0, 0), |(n, w), t| (n + 1, w + (t.pnl_pct > 0.0) as usize));
        rows.push(PeriodRow {
            start: date_str(&data[from]),
            end: date_str(&data[to]),
            ret: (end_eq / base_eq - 1.0) * 100.0,
            bh: (end_bh / base_bh - 1.0) * 100.0,
            trades,
            wins,
            max_dd: max_dd_pct(base_eq, &eq[from..=to]),
        });
        base_eq = end_eq;
        base_bh = end_bh;
        from = to + 1;
    }

    // 일 단위 자산 곡선: UTC 일의 마지막 봉
    let mut equity: Vec<EquityPoint> = Vec::new();
    for i in 0..data.len() {
        if i + 1 == data.len() || data[i + 1].candle.timestamp.date_naive() != data[i].candle.timestamp.date_naive() {
            equity.push(EquityPoint { ts: date_str(&data[i]), strategy: eq[i], bh: bh[i] });
        }
    }

    let (up_capture, down_defense) = capture(&rows);
    let summary = PeriodSummary {
        cum: (eq.last().copied().unwrap_or(1.0) - 1.0) * 100.0,
        bh_cum: (bh.last().copied().unwrap_or(1.0) - 1.0) * 100.0,
        max_dd: max_dd_pct(1.0, &eq),
        bh_max_dd: max_dd_pct(1.0, &bh),
        worst: rows.iter().map(|r| r.ret).reduce(f64::min).unwrap_or(0.0),
        best: rows.iter().map(|r| r.ret).reduce(f64::max).unwrap_or(0.0),
        beat: rows.iter().filter(|r| r.ret > r.bh).count(),
        up_capture,
        down_defense,
    };
    PeriodReport { rows, equity, summary }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::market::{Candle, IndicatorSet};
    use crate::models::trading::TradingParameters;
    use crate::strategies::trend_band_v8::{result_from_positions, TrendBandV8Strategy};
    use crate::strategies::Strategy;
    use chrono::{TimeZone, Utc};

    /// 2023-01-01 00:00 UTC부터 시간봉
    fn market(p: &[f64]) -> Vec<MarketData> {
        let t0 = Utc.with_ymd_and_hms(2023, 1, 1, 0, 0, 0).unwrap().timestamp();
        p.iter()
            .enumerate()
            .map(|(i, &e)| MarketData {
                candle: Candle {
                    timestamp: chrono::DateTime::from_timestamp(t0 + i as i64 * 3600, 0).unwrap(),
                    open: e,
                    high: e,
                    low: e,
                    close: e,
                    volume: 1.0,
                },
                indicators: IndicatorSet::default(),
            })
            .collect()
    }

    fn wave(n: usize) -> Vec<f64> {
        (0..n).map(|i| 100.0 + 30.0 * (i as f64 / 300.0).sin() + i as f64 * 0.01).collect()
    }

    fn row(ret: f64, bh: f64) -> PeriodRow {
        PeriodRow { start: String::new(), end: String::new(), ret, bh, trades: 0, wins: 0, max_dd: 0.0 }
    }

    #[test]
    fn bar_equity_matches_engine_total_return() {
        let data = market(&wave(2400));
        let params = TradingParameters { v8_sma_days: 5.0, v8_band: 0.01, ..Default::default() };
        let result = TrendBandV8Strategy::new().run_simulation(&data, &params);
        assert!(result.total_trades > 0);
        let pos = signed_positions_from_trades(data.len(), &result);
        let eq = bar_equity(&data, &pos, params.v3_fee_rate, ShortTerms::NONE);
        let pct = (eq.last().unwrap() - 1.0) * 100.0;
        assert!((pct - result.total_return).abs() < 1e-6, "{pct} vs {}", result.total_return);
    }

    #[test]
    fn quarters_bucket_by_calendar() {
        let data = market(&wave(200 * 24));
        let params = TradingParameters { v8_sma_days: 5.0, v8_band: 0.01, ..Default::default() };
        let result = TrendBandV8Strategy::new().run_simulation(&data, &params);
        let rep = period_report(&data, &result, params.v3_fee_rate, ShortTerms::NONE, Granularity::Quarter);
        assert_eq!(rep.rows.len(), 3);
        assert_eq!(rep.rows[0].start, "2023-01-01");
        assert_eq!(rep.rows[1].start, "2023-04-01");
        assert_eq!(rep.rows[2].start, "2023-07-01");
        let prod: f64 = rep.rows.iter().map(|r| 1.0 + r.ret / 100.0).product();
        assert!((prod - 1.0 - rep.summary.cum / 100.0).abs() < 1e-9);
    }

    #[test]
    fn no_trades_gives_zero_rows() {
        // 상승(2023 1~2월) 후 하락(3월 이후)이 섞이도록 월 단위로 본다
        let mut p: Vec<f64> = (0..31 * 24).map(|i| 100.0 + i as f64 * 0.01).collect();
        p.extend((0..31 * 24).map(|i| 108.0 - i as f64 * 0.01));
        let data = market(&p);
        let result = SimulationResult::default();
        let rep = period_report(&data, &result, 0.0005, ShortTerms::NONE, Granularity::Month);
        assert!(rep.rows.len() >= 2);
        assert!(rep.rows.iter().all(|r| r.ret == 0.0 && r.trades == 0));
        assert_eq!(rep.summary.up_capture, Some(0.0));
        assert_eq!(rep.summary.down_defense, Some(100.0));
        assert!(rep.summary.cum == 0.0 && !rep.summary.worst.is_nan() && !rep.summary.best.is_nan());
    }

    #[test]
    fn open_position_spans_boundary() {
        let data = market(&wave(150 * 24));
        let (a, b) = (60 * 24, 120 * 24); // 3월 초 ~ 5월 초: 1분기 경계(4/1) 통과
        let mut pos = vec![false; data.len()];
        pos[a..b].iter_mut().for_each(|p| *p = true);
        let result = result_from_positions(&data, &pos, 0.0, "b", "s");
        let rep = period_report(&data, &result, 0.0, ShortTerms::NONE, Granularity::Quarter);
        assert_eq!(rep.rows.len(), 2);
        let prod = (1.0 + rep.rows[0].ret / 100.0) * (1.0 + rep.rows[1].ret / 100.0);
        let expect = data[b].candle.close / data[a].candle.close;
        assert!((prod - expect).abs() < 1e-9, "{prod} vs {expect}");
    }

    #[test]
    fn empty_and_single_bar_input_are_finite() {
        let result = SimulationResult::default();
        for n in [0usize, 1] {
            let data = market(&vec![100.0; n]);
            let rep = period_report(&data, &result, 0.0005, ShortTerms::NONE, Granularity::Month);
            assert_eq!(rep.rows.len(), n);
            let s = &rep.summary;
            let mut v = vec![s.cum, s.bh_cum, s.max_dd, s.bh_max_dd, s.worst, s.best];
            v.extend(s.up_capture);
            v.extend(s.down_defense);
            for r in &rep.rows {
                v.extend([r.ret, r.bh, r.max_dd]);
            }
            for e in &rep.equity {
                v.extend([e.strategy, e.bh]);
            }
            assert!(v.iter().all(|x| x.is_finite()), "{v:?}");
        }
    }

    #[test]
    fn capture_ratios_formula() {
        let (up, down) = capture(&[row(5.0, 10.0), row(-2.0, -10.0)]);
        assert_eq!(up, Some(50.0));
        assert_eq!(down, Some(80.0));
        assert_eq!(capture(&[row(1.0, 0.0)]), (None, None));
    }
}
