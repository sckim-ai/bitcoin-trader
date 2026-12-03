use crate::core::engine::push_signal;
use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradeRecord, TradingParameters};
use crate::strategies::Strategy;
use std::collections::HashMap;

/// 피처 개수(고정). features() / Standardizer / Logistic 모두 이 길이를 공유.
pub const N_FEAT: usize = 9;

/// 수치 안정 sigmoid. z를 [-30,30]으로 clamp 해 exp overflow 방지.
fn sigmoid(z: f64) -> f64 {
    1.0 / (1.0 + (-z.clamp(-30.0, 30.0)).exp())
}

/// 로지스틱 회귀 모델 — 표준화된 피처를 입력으로 받는다.
pub struct Logistic {
    pub w: [f64; N_FEAT],
    pub b: f64,
}

impl Logistic {
    /// 배치 경사하강. 학습률 0.1 / epoch 300 고정. L2는 가중치에만(bias 제외).
    pub fn train(x: &[[f64; N_FEAT]], y: &[f64], l2: f64) -> Self {
        let mut w = [0.0; N_FEAT];
        let mut b = 0.0;
        let n = x.len();
        if n == 0 {
            return Self { w, b };
        }
        let lr = 0.1;
        let epochs = 300;
        let nf = n as f64;
        for _ in 0..epochs {
            let mut gw = [0.0; N_FEAT];
            let mut gb = 0.0;
            for (xi, &yi) in x.iter().zip(y.iter()) {
                let mut z = b;
                for k in 0..N_FEAT {
                    z += w[k] * xi[k];
                }
                let err = sigmoid(z) - yi;
                for k in 0..N_FEAT {
                    gw[k] += err * xi[k];
                }
                gb += err;
            }
            for k in 0..N_FEAT {
                w[k] -= lr * (gw[k] / nf + l2 * w[k]);
            }
            b -= lr * (gb / nf);
        }
        Self { w, b }
    }

    pub fn predict(&self, x: &[f64; N_FEAT]) -> f64 {
        let mut z = self.b;
        for k in 0..N_FEAT {
            z += self.w[k] * x[k];
        }
        sigmoid(z)
    }
}

/// 결정 인덱스 i(봉 i까지 확정)에서의 피처 벡터.
/// 미래 봉(i+1, i+2)은 진입가·청산가·라벨 전용 — 피처엔 절대 쓰지 않는다.
/// 모든 분모 0 / NaN / inf 는 0 으로 대체.
pub fn extract_features(data: &[MarketData], i: usize) -> [f64; N_FEAT] {
    let c = &data[i];
    let p = &data[i - 1];
    let close = c.candle.close;
    let prev_close = p.candle.close;
    let ind = &c.indicators;
    let bb_w = ind.bollinger_upper - ind.bollinger_lower;
    let raw = [
        if ind.sma_10 != 0.0 { close / ind.sma_10 - 1.0 } else { 0.0 },
        if prev_close != 0.0 { (close - prev_close) / prev_close } else { 0.0 },
        if c.candle.open != 0.0 { (close - c.candle.open) / c.candle.open } else { 0.0 },
        ind.rsi,
        ind.macd_histogram,
        if bb_w != 0.0 { (close - ind.bollinger_middle) / bb_w } else { 0.0 },
        if p.candle.volume != 0.0 { c.candle.volume / p.candle.volume } else { 0.0 },
        ind.psy_day,
        ind.stoch_k,
    ];
    let mut out = [0.0; N_FEAT];
    for k in 0..N_FEAT {
        out[k] = if raw[k].is_finite() { raw[k] } else { 0.0 };
    }
    out
}

/// 라벨: 실현 가능한 1봉 보유 수익(open_{i+1}→open_{i+2})이 양수인가.
pub fn label(data: &[MarketData], i: usize) -> f64 {
    if data[i + 2].candle.open > data[i + 1].candle.open { 1.0 } else { 0.0 }
}

/// z-score 표준화 통계. 학습 구간에서만 fit 한다(데이터 누수 차단).
pub struct Standardizer {
    mean: [f64; N_FEAT],
    std: [f64; N_FEAT],
}

impl Standardizer {
    pub fn fit(samples: &[[f64; N_FEAT]]) -> Self {
        let n = samples.len().max(1) as f64;
        let mut mean = [0.0; N_FEAT];
        for s in samples {
            for k in 0..N_FEAT {
                mean[k] += s[k];
            }
        }
        for k in 0..N_FEAT {
            mean[k] /= n;
        }
        let mut var = [0.0; N_FEAT];
        for s in samples {
            for k in 0..N_FEAT {
                let d = s[k] - mean[k];
                var[k] += d * d;
            }
        }
        let mut std = [0.0; N_FEAT];
        for k in 0..N_FEAT {
            std[k] = (var[k] / n).sqrt();
        }
        Self { mean, std }
    }

    pub fn apply(&self, x: &[f64; N_FEAT]) -> [f64; N_FEAT] {
        let mut out = [0.0; N_FEAT];
        for k in 0..N_FEAT {
            out[k] = if self.std[k] > 0.0 {
                (x[k] - self.mean[k]) / self.std[k]
            } else {
                0.0
            };
        }
        out
    }
}

/// 학습 구간으로 표준화 통계 + 로지스틱을 적합. 데이터 부족 시 None.
/// 반환: (Standardizer, Logistic, split) — split 은 전진 시작 인덱스.
fn train_model(
    data: &[MarketData],
    params: &TradingParameters,
) -> Option<(Standardizer, Logistic, usize)> {
    let len = data.len();
    if len < 60 {
        return None;
    }
    let max_i = len - 3;
    if max_i < 2 {
        return None;
    }
    let split = ((len as f64) * params.v7_train_ratio).floor() as usize;
    let split = split.clamp(2, max_i);
    let mut tx: Vec<[f64; N_FEAT]> = Vec::new();
    let mut ty: Vec<f64> = Vec::new();
    for i in 1..split {
        tx.push(extract_features(data, i));
        ty.push(label(data, i));
    }
    if tx.is_empty() {
        return None;
    }
    let std = Standardizer::fit(&tx);
    let txs: Vec<[f64; N_FEAT]> = tx.iter().map(|x| std.apply(x)).collect();
    let model = Logistic::train(&txs, &ty, params.v7_l2_reg);
    Some((std, model, split))
}

pub struct PredictiveV7Strategy;

impl Strategy for PredictiveV7Strategy {
    fn name(&self) -> &str {
        "Predictive Logistic (V7) [실험적]"
    }

    fn description(&self) -> &str {
        "윈도우 앞부분 학습 로지스틱으로 다음봉 수익확률 P 추정, P>임계값이면 다음봉 시가 진입·1봉 보유"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        let mut result = SimulationResult::default();
        let len = data.len();
        let (std, model, split) = match train_model(data, params) {
            Some(t) => t,
            None => return result,
        };
        let max_i = len - 3;

        // ── 전진(거래) ──
        // 진입 e = i+1, 청산 e+1 = i+2. 1봉 보유. 보유 중 신규 진입 없음.
        let fee = params.v3_fee_rate;
        let mut position: i32 = 0;
        let mut buy_price = 0.0;
        let mut entry_bar: usize = 0;
        let mut exit_bar: usize = 0;
        let mut prev_signal_type = String::from("ready");

        let mut strategy_returns: Vec<f64> = Vec::new();
        let mut market_returns: Vec<f64> = Vec::new();
        let mut wins = 0usize;
        let mut sum_wins = 0.0;
        let mut sum_losses = 0.0;
        let mut consecutive_losses = 0usize;
        let mut max_consecutive_losses = 0usize;
        let mut trade_returns: Vec<f64> = Vec::new();

        for j in (split + 1)..len {
            let previous_position = position;
            let mut bar_ret = 0.0;

            if position == 1 && j == exit_bar {
                let sell_price = data[j].candle.open;
                let pnl = (sell_price - buy_price) / buy_price; // gross 분수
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
                    buy_index: entry_bar,
                    sell_index: j,
                    buy_price,
                    sell_price,
                    pnl_pct: pnl,
                    hold_bars: 1,
                    buy_signal: "v7_prob".into(),
                    sell_signal: "v7_exit".into(),
                    buy_timestamp: data[entry_bar].candle.timestamp.to_rfc3339(),
                    sell_timestamp: data[j].candle.timestamp.to_rfc3339(),
                    side: "long".into(),
                    weight: 1.0,
                });
                result.sell_signals += 1;
                bar_ret = pnl - 2.0 * fee; // 왕복 수수료 1회
                position = 0;
            } else if position == 0 && j <= len - 2 {
                let i = j - 1; // 결정 인덱스
                if i >= split && i <= max_i {
                    let p = model.predict(&std.apply(&extract_features(data, i)));
                    if p > params.v7_prob_threshold {
                        position = 1;
                        buy_price = data[j].candle.open;
                        entry_bar = j;
                        exit_bar = j + 1;
                        result.buy_signals += 1;
                    }
                }
            }

            strategy_returns.push(bar_ret);
            let dr = (data[j].candle.close - data[j - 1].candle.close) / data[j - 1].candle.close;
            market_returns.push(if dr.is_finite() { dr } else { 0.0 });

            push_signal(
                &mut result.signal_log,
                &mut prev_signal_type,
                j,
                data,
                position,
                0,
                0,
                previous_position,
            );
        }

        // ── 메트릭 (퍼센트 단위, 기존 전략과 동일) ──
        let cum: f64 = strategy_returns.iter().map(|r| 1.0 + r).product();
        let total_return = cum - 1.0;
        let mkt: f64 = market_returns.iter().map(|r| 1.0 + r).product();
        let market_return = mkt - 1.0;

        let days = {
            let first = data[split].candle.timestamp;
            let last = data[len - 1].candle.timestamp;
            let d = (last - first).num_seconds() as f64 / 86400.0;
            if d <= 0.0 { 1.0 } else { d }
        };
        let annual_return = (1.0 + total_return).powf(365.0 / days) - 1.0;

        let sharpe = if strategy_returns.len() > 1 {
            let mean = strategy_returns.iter().sum::<f64>() / strategy_returns.len() as f64;
            let var = strategy_returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>()
                / strategy_returns.len() as f64;
            let sd = var.sqrt();
            if sd > 0.0 { mean / sd * (365.0_f64 * 24.0).sqrt() } else { 0.0 }
        } else {
            0.0
        };
        let downside: Vec<f64> = strategy_returns.iter().copied().filter(|r| *r < 0.0).collect();
        let sortino = if downside.len() > 1 {
            let mean = strategy_returns.iter().sum::<f64>() / strategy_returns.len() as f64;
            let dsd = (downside.iter().map(|r| r * r).sum::<f64>() / downside.len() as f64).sqrt();
            if dsd > 0.0 { mean / dsd * (365.0_f64 * 24.0).sqrt() } else { 0.0 }
        } else {
            0.0
        };

        let mut peak = 1.0;
        let mut max_dd = 0.0;
        let mut c = 1.0;
        for r in &strategy_returns {
            c *= 1.0 + r;
            if c > peak { peak = c; }
            let dd = (peak - c) / peak;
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
        } else if sum_wins > 0.0 {
            f64::INFINITY
        } else {
            0.0
        };
        result.sharpe_ratio = sharpe;
        result.sortino_ratio = sortino;
        result.calmar_ratio = if max_dd > 0.0 { annual_return / max_dd } else { 0.0 };

        result.last_position = position;
        result.last_buy_price = buy_price;
        result.last_hold_bars = if position == 1 { 1 } else { 0 };
        result.last_signal_type = if position == 1 { "holding".into() } else { "idle".into() };
        result
    }

    fn get_latest_signal(
        &self,
        data: &[MarketData],
        params: &TradingParameters,
        position: &PositionState,
    ) -> TradingSignal {
        let mut metadata = HashMap::new();
        let (std, model, _split) = match train_model(data, params) {
            Some(t) => t,
            None => {
                return TradingSignal {
                    signal_type: SignalType::Hold,
                    confidence: None,
                    metadata,
                }
            }
        };
        // 1봉 보유 규칙: 이미 보유 중이면 다음 봉에 청산.
        if position.position == 1 {
            return TradingSignal {
                signal_type: SignalType::Sell,
                confidence: None,
                metadata,
            };
        }
        // 가장 최근 마감봉(i = len-1)의 피처로 다음 봉 진입 확률 P 계산.
        let i = data.len() - 1;
        let p = model.predict(&std.apply(&extract_features(data, i)));
        metadata.insert("prob".to_string(), p);
        let signal_type = if p > params.v7_prob_threshold {
            SignalType::Buy
        } else {
            SignalType::Hold
        };
        TradingSignal {
            signal_type,
            confidence: Some(p),
            metadata,
        }
    }

    fn parameter_ranges(&self) -> Vec<ParameterRange> {
        vec![
            ParameterRange { name: "v7_train_ratio".into(), min: 0.3, max: 0.8, step: 0.05 },
            ParameterRange { name: "v7_prob_threshold".into(), min: 0.5, max: 0.8, step: 0.01 },
            ParameterRange { name: "v7_l2_reg".into(), min: 0.0, max: 1.0, step: 0.01 },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::market::{Candle, IndicatorSet, MarketData};
    use crate::models::trading::TradingParameters;
    use crate::strategies::Strategy;
    use chrono::{TimeZone, Utc};

    fn md(open: f64, close: f64, volume: f64, rsi: f64) -> MarketData {
        MarketData {
            candle: Candle {
                timestamp: Utc.timestamp_opt(0, 0).unwrap(),
                open,
                high: close.max(open),
                low: close.min(open),
                close,
                volume,
            },
            indicators: IndicatorSet {
                sma_10: 100.0,
                rsi,
                ..Default::default()
            },
        }
    }

    #[test]
    fn features_only_use_past_and_current() {
        // i=2 의 피처는 data[3..] 를 바꿔도 불변이어야 한다(look-ahead 차단).
        let mut data = vec![
            md(100.0, 101.0, 10.0, 50.0),
            md(101.0, 102.0, 12.0, 55.0),
            md(102.0, 103.0, 11.0, 60.0),
            md(103.0, 104.0, 13.0, 65.0),
        ];
        let f_before = extract_features(&data, 2);
        data[3] = md(999.0, 999.0, 999.0, 99.0);
        let f_after = extract_features(&data, 2);
        assert_eq!(f_before, f_after);
    }

    #[test]
    fn features_guard_zero_and_nonfinite() {
        // 분모 0(이전 거래량 0, sma 0) 상황에서도 모든 피처가 유한해야 한다.
        let data = vec![
            md(0.0, 0.0, 0.0, 0.0),
            md(0.0, 0.0, 0.0, 0.0),
            md(0.0, 0.0, 0.0, 0.0),
        ];
        let f = extract_features(&data, 2);
        assert!(f.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn standardizer_zero_std_maps_to_zero() {
        let samples = vec![[1.0; N_FEAT], [1.0; N_FEAT], [1.0; N_FEAT]];
        let s = Standardizer::fit(&samples);
        let out = s.apply(&[1.0; N_FEAT]);
        assert_eq!(out, [0.0; N_FEAT]); // std=0 → 0
    }

    #[test]
    fn logistic_learns_linearly_separable() {
        // 첫 피처가 양수면 1, 음수면 0인 단순 분리 가능 데이터.
        let mut x = Vec::new();
        let mut y = Vec::new();
        for i in 0..200 {
            let s = if i % 2 == 0 { 1.0 } else { -1.0 };
            let mut f = [0.0; N_FEAT];
            f[0] = s;
            x.push(f);
            y.push(if s > 0.0 { 1.0 } else { 0.0 });
        }
        let m = Logistic::train(&x, &y, 0.0);
        let mut pos = [0.0; N_FEAT];
        pos[0] = 1.0;
        let mut neg = [0.0; N_FEAT];
        neg[0] = -1.0;
        assert!(m.predict(&pos) > 0.8, "P(pos)={}", m.predict(&pos));
        assert!(m.predict(&neg) < 0.2, "P(neg)={}", m.predict(&neg));
    }

    #[test]
    fn sigmoid_no_overflow() {
        assert!(sigmoid(1e9).is_finite());
        assert!(sigmoid(-1e9).is_finite());
    }

    fn synthetic_updays(n: usize) -> Vec<MarketData> {
        // price를 단조 증가시켜 open_{i+2}>open_{i+1} 다수 → 모델이 "진입=이득" 학습 가능.
        let mut v = Vec::new();
        let mut price = 100.0;
        for i in 0..n {
            let open = price;
            let close = price * 1.01; // 항상 양봉
            price = close;
            let mut m = md(open, close, 10.0 + (i % 5) as f64, 50.0 + (i % 10) as f64);
            m.candle.timestamp = Utc.timestamp_opt(3600 * i as i64, 0).unwrap();
            m.indicators.bollinger_upper = close * 1.02;
            m.indicators.bollinger_lower = close * 0.98;
            m.indicators.bollinger_middle = close;
            v.push(m);
        }
        v
    }

    #[test]
    fn run_simulation_too_small_returns_default() {
        let data = synthetic_updays(40);
        let r = PredictiveV7Strategy.run_simulation(&data, &TradingParameters::default());
        assert_eq!(r.total_trades, 0);
        assert_eq!(r.total_return, 0.0);
    }

    #[test]
    fn run_simulation_trades_and_logs_transitions() {
        let data = synthetic_updays(200);
        let mut params = TradingParameters::default();
        params.v7_prob_threshold = 0.5; // 상승장 → 자주 진입
        let r = PredictiveV7Strategy.run_simulation(&data, &params);
        assert!(r.total_trades > 0, "no trades");
        assert!(r.signal_log.iter().any(|e| e.signal_type == "buy"));
        assert!(r.signal_log.iter().any(|e| e.signal_type == "sell"));
        assert!(r.total_return != 0.0);
        for t in &r.trades {
            assert!(t.pnl_pct.abs() < 0.5, "pnl_pct out of fraction range: {}", t.pnl_pct);
        }
    }

    #[test]
    fn forward_change_does_not_affect_training() {
        let mut a = synthetic_updays(200);
        let b = a.clone();
        for i in 190..200 {
            a[i].candle.close = 1.0;
            a[i].candle.open = 1.0;
        }
        let p = TradingParameters::default();
        let ra = PredictiveV7Strategy.run_simulation(&a, &p);
        let rb = PredictiveV7Strategy.run_simulation(&b, &p);
        let first_a = ra.trades.first().map(|t| t.buy_index);
        let first_b = rb.trades.first().map(|t| t.buy_index);
        assert_eq!(first_a, first_b);
    }
}
