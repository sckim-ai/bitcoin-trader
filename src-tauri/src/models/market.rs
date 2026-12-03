use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Candle {
    pub timestamp: DateTime<Utc>,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IndicatorSet {
    pub sma_10: f64,
    pub sma_25: f64,
    pub sma_60: f64,
    pub rsi: f64,
    pub macd: f64,
    pub macd_signal: f64,
    pub macd_histogram: f64,
    pub bollinger_upper: f64,
    pub bollinger_middle: f64,
    pub bollinger_lower: f64,
    pub atr: f64,
    pub adx: f64,
    pub di_plus: f64,
    pub di_minus: f64,
    pub stoch_k: f64,
    pub stoch_d: f64,
    pub psy_hour: f64,
    pub psy_day: f64,
    /// 같은 시각의 기준 시장(BTC) 종가 — `day_psy_store::load_market_data`가 BTC 외 시장에
    /// 채운다(직전 값 forward-fill). 0이면 없음. V9의 BTC 추세 필터만 읽는다.
    #[serde(default)]
    pub ref_close: f64,
    /// 외부 학습 모델의 목표 비중(0 ~ 1) — `day_psy_store::attach_ml_signal`이 `ml_signals`
    /// 테이블에서 채운다. 신호가 없거나 오래되면 0(= 미보유). V15-ML만 읽는다.
    #[serde(default)]
    pub ml_signal: f64,
    /// 같은 모델의 숏(공매도) 목표 비중(0 ~ 1) — `ml_signals.short_signal`. 없거나 오래되면 0.
    #[serde(default)]
    pub ml_short_signal: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketData {
    pub candle: Candle,
    pub indicators: IndicatorSet,
}
