use crate::models::market::MarketData;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::market::{Candle, IndicatorSet, MarketData};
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
}
