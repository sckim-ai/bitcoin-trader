use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradingParameters};
use std::collections::HashMap;

use super::trend_band_v8::{latest_by_position, result_from_positions, sma, TrendBandV8Strategy, V8Ext};
use super::Strategy;

/// V9 — V8(ETH 밴드 추세) + **BTC 추세 필터**.
///
/// ETH가 V8 조건으로 보유 상태이고 **동시에** BTC도 자기 이동평균 밴드 위(상승 추세)일 때만 보유한다.
/// 시장 전체(BTC)가 하락 추세일 때의 ETH 단독 반등은 가짜가 많다는 가설. 2026-10-26 검증:
/// 단순 선택(IS만)에서는 V8을 이겼지만(+149% vs +49%), 권장 프로토콜(IS 12 + 최근 OOS 6)에서는
/// V8이 낫다(+535% vs +233%) — 실험적 등록(Manual/strategy-v9-trend-btc.md).
///
/// BTC 종가는 `indicators.ref_close`(로더가 같은 시각 BTC 시간봉을 forward-fill로 채움)에서 읽는다.
/// 값이 없는 봉(0)은 필터를 통과시켜 V8과 같게 동작한다 — 기준 데이터가 없다고 조용히
/// 거래를 멈추지 않기 위함.
pub struct TrendBtcV9Strategy {
    /// Some((기간 일, 밴드))면 BTC 필터를 이 값으로 고정하고 최적화 범위에서 뺀다 (V9-Fixed).
    pub fixed_btc: Option<(f64, f64)>,
    /// ETH 이동평균 탐색 상한(일). 0이면 V8 기본(200일).
    pub sma_max_days: f64,
}

impl TrendBtcV9Strategy {
    /// BTC 필터도 최적화하는 버전 (`v9_btc_sma_days`, `v9_btc_band`).
    pub const fn optimized() -> Self {
        Self { fixed_btc: None, sma_max_days: 0.0 }
    }

    /// BTC 필터 고정 버전 — 2026-10-27 민감도 검증에서 고정값 16개 모두 승률·수익을 올렸다.
    pub const fn fixed(days: f64, band: f64) -> Self {
        Self { fixed_btc: Some((days, band)), sma_max_days: 0.0 }
    }
}

const BARS_PER_DAY: f64 = 24.0;

/// BTC 밴드 상태 (V8과 같은 히스테리시스): 진입 btc > m(1+b), 청산 btc < m(1−b). 기준이 없는 봉은 true.
pub(crate) fn btc_filter(data: &[MarketData], days: f64, band: f64) -> Vec<bool> {
    let refs: Vec<f64> = data.iter().map(|d| d.indicators.ref_close).collect();
    let Some(first) = refs.iter().position(|&r| r > 0.0) else {
        return vec![true; data.len()];
    };
    let n = ((days * BARS_PER_DAY).round() as usize).max(2);
    let mut m = vec![f64::NAN; first];
    m.extend(sma(&refs[first..], n));
    let band = band.max(0.0);
    let mut held = false;
    refs.iter()
        .zip(&m)
        .map(|(&r, &a)| {
            if r <= 0.0 {
                return true;
            }
            if a.is_finite() {
                held = if held { r >= a * (1.0 - band) } else { r > a * (1.0 + band) };
            }
            held
        })
        .collect()
}

impl TrendBtcV9Strategy {
    fn positions(&self, data: &[MarketData], params: &TradingParameters) -> Vec<bool> {
        let eth = TrendBandV8Strategy::new().positions(data, params);
        let (days, band) = self.fixed_btc.unwrap_or((params.v9_btc_sma_days, params.v9_btc_band));
        let btc = btc_filter(data, days, band);
        eth.iter().zip(&btc).map(|(a, b)| *a && *b).collect()
    }
}

impl Strategy for TrendBtcV9Strategy {
    fn name(&self) -> &str {
        "Trend Band + BTC Filter (V9)"
    }

    fn description(&self) -> &str {
        "V8 SMA trend band, held only while BTC is also above its own trend band"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        result_from_positions(data, &self.positions(data, params), params.v3_fee_rate, "v9_trend_up", "v9_trend_down")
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
        let v8 = TrendBandV8Strategy::with_ext(V8Ext { sma_max_days: self.sma_max_days, ..Default::default() });
        let mut r: Vec<ParameterRange> = v8
            .parameter_ranges()
            .into_iter()
            .filter(|x| x.name != "v3_fee_rate")
            .collect();
        if self.fixed_btc.is_none() {
            r.push(ParameterRange { name: "v9_btc_sma_days".into(), min: 20.0, max: 200.0, step: 10.0 });
            r.push(ParameterRange { name: "v9_btc_band".into(), min: 0.0, max: 0.08, step: 0.005 });
        }
        r.push(ParameterRange { name: "v3_fee_rate".into(), min: 0.0, max: 0.005, step: 0.0001 });
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::market::Candle;

    fn market(eth: &[f64], btc: &[f64]) -> Vec<MarketData> {
        eth.iter()
            .zip(btc)
            .enumerate()
            .map(|(i, (&e, &b))| MarketData {
                candle: Candle {
                    timestamp: chrono::DateTime::from_timestamp(1_600_000_000 + i as i64 * 3600, 0).unwrap(),
                    open: e,
                    high: e,
                    low: e,
                    close: e,
                    volume: 1.0,
                },
                indicators: crate::models::market::IndicatorSet { ref_close: b, ..Default::default() },
            })
            .collect()
    }

    fn params() -> TradingParameters {
        TradingParameters { v8_sma_days: 3.0, v8_band: 0.01, v9_btc_sma_days: 3.0, v9_btc_band: 0.01, ..Default::default() }
    }

    fn rising(n: usize) -> Vec<f64> {
        let mut p = vec![100.0; 240];
        p.extend((1..=n).map(|i| 100.0 + i as f64 * 0.3));
        p
    }

    #[test]
    fn holds_only_when_btc_also_trends_up() {
        let eth = rising(240);
        let btc_up = rising(240);
        let btc_down: Vec<f64> = (0..480).map(|i| 200.0 - i as f64 * 0.1).collect();
        let s = TrendBtcV9Strategy::optimized();
        assert_eq!(s.run_simulation(&market(&eth, &btc_up), &params()).last_position, 1);
        assert_eq!(s.run_simulation(&market(&eth, &btc_down), &params()).last_position, 0, "BTC 하락 추세면 ETH 상승이어도 미보유");
    }

    #[test]
    fn missing_reference_behaves_like_v8() {
        let eth = rising(240);
        let none = vec![0.0; eth.len()];
        let v9 = TrendBtcV9Strategy::optimized().run_simulation(&market(&eth, &none), &params());
        let v8 = TrendBandV8Strategy::new().run_simulation(&market(&eth, &none), &params());
        assert_eq!(v9.last_position, v8.last_position);
        assert_eq!(v9.total_trades, v8.total_trades);
        assert_eq!(v9.total_return, v8.total_return);
    }
}
