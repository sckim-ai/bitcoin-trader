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

// `MarketData` import는 후속 Task(피처)에서 사용한다.
#[allow(unused_imports)]
use MarketData as _KeepMarketDataImport;

#[cfg(test)]
mod tests {
    use super::*;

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
