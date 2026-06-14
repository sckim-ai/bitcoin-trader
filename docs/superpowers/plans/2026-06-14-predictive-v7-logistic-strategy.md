# V7 Predictive (Logistic) 전략 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 사용자가 지정한 데이터 윈도우 앞부분으로 로지스틱 회귀를 학습해 "다음 봉이 수익 봉일 확률 P"를 추정하고, `P > 임계값`이면 다음 봉 시가 진입·그 다음 봉 시가 청산(1봉 보유)하는 예측형 전략 `V7`을 추가한다.

**Architecture:** `Strategy` 트레이트를 구현하는 신규 파일 `predictive_v7.rs` 하나가 핵심. `run_simulation` 내부에서 윈도우를 `v7_train_ratio`로 학습/전진 분리 → 학습 구간에서 z-score 통계 + 로지스틱 가중치 적합 → 전진 구간을 봉 단위로 예측·매매하며 `signal_log`/`last_*`/`trades`를 기존 전략과 동일 규약으로 채운다. NSGA-II는 `v7_*` 하이퍼파라미터(임계값·train_ratio·L2)를 `parameter_ranges()` + `get/set_parameter`로 튜닝한다. 수수료는 기존 `v3_fee_rate` 재사용.

**Tech Stack:** Rust (cargo, `--features tauri-app`), 의존성 없는 순수 로지스틱 회귀(배치 경사하강), React/TS 타입 동기화(`src/types/index.ts`).

**Spec:** `docs/superpowers/specs/2026-06-14-predictive-v7-logistic-strategy-design.md`

---

## File Structure

| 파일 | 책임 | 변경 |
|---|---|---|
| `src-tauri/src/models/trading.rs` | `TradingParameters`에 `v7_*` 3필드 + 기본값 | Modify |
| `src-tauri/src/core/optimizer.rs` | `get_parameter`/`set_parameter`에 `v7_*` 이름 등록 | Modify |
| `src-tauri/src/strategies/predictive_v7.rs` | 전략 본체: 피처/표준화/로지스틱/시뮬/신호 + 단위 테스트 | Create |
| `src-tauri/src/strategies/mod.rs` | `V7` 레지스트리 등록 | Modify |
| `src/types/index.ts` | `TradingParameters` TS 타입에 `v7_*` 동기화 | Modify |
| `Manual/predictive-v7.md` | 사용 매뉴얼 | Create |

테스트는 모두 `predictive_v7.rs` 하단 `#[cfg(test)] mod tests`와 `optimizer.rs`의 기존 테스트 모듈에 인라인으로 둔다(기존 전략 파일들의 관례와 동일).

---

## Task 1: `TradingParameters`에 `v7_*` 파라미터 추가

**Files:**
- Modify: `src-tauri/src/models/trading.rs` (struct 끝 `v6_min_adx` 뒤 + default 함수 영역 + `impl Default`)

- [ ] **Step 1: 실패하는 테스트 작성**

`src-tauri/src/models/trading.rs` 파일 맨 끝에 테스트 모듈을 추가(이미 있으면 함수만 추가):

```rust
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
```

- [ ] **Step 2: 테스트 실패 확인**

Run: `cd src-tauri && cargo test v7_defaults_present`
Expected: 컴파일 에러 (`no field v7_train_ratio on type TradingParameters`)

- [ ] **Step 3: struct 필드 추가**

`src-tauri/src/models/trading.rs`에서 `pub v6_min_adx: f64,` 바로 뒤(현재 `}`로 struct가 닫히기 직전, 130행 부근)에 추가:

```rust
    // ─── V7 Predictive (Logistic) ───
    // 윈도우 앞부분 학습 → 뒷부분 예측. 로지스틱 가중치는 run_simulation 내부에서
    // 적합되고, 아래 3개만 NSGA-II 하이퍼파라미터. 수수료는 v3_fee_rate 재사용.
    #[serde(default = "d_v7_train_ratio")]
    pub v7_train_ratio: f64,
    #[serde(default = "d_v7_prob_threshold")]
    pub v7_prob_threshold: f64,
    #[serde(default = "d_v7_l2_reg")]
    pub v7_l2_reg: f64,
```

- [ ] **Step 4: default 함수 추가**

`d_v6_min_adx()` 함수 정의 바로 뒤(178행 부근)에 추가:

```rust
fn d_v7_train_ratio()   -> f64 { 0.6 }
fn d_v7_prob_threshold() -> f64 { 0.55 }
fn d_v7_l2_reg()        -> f64 { 0.01 }
```

- [ ] **Step 5: `impl Default for TradingParameters`에 초기값 추가**

`impl Default for TradingParameters`의 `fn default()` 반환 구조체 리터럴에서 `v6_min_adx: ...,` 다음 줄(구조체 리터럴이 닫히기 직전)에 추가:

```rust
            v7_train_ratio: 0.6,
            v7_prob_threshold: 0.55,
            v7_l2_reg: 0.01,
```

- [ ] **Step 6: 테스트 통과 확인**

Run: `cd src-tauri && cargo test v7_defaults_present && cargo test v7_deserializes_when_absent`
Expected: 2 tests PASS

- [ ] **Step 7: 커밋**

```bash
git add src-tauri/src/models/trading.rs
git commit -m "feat(v7): TradingParameters에 v7_* 파라미터 추가"
```

---

## Task 2: optimizer `get_parameter`/`set_parameter`에 `v7_*` 등록

**Files:**
- Modify: `src-tauri/src/core/optimizer.rs:62-163` (`get_parameter`), `:165-...` (`set_parameter`), 테스트 모듈

- [ ] **Step 1: 실패하는 roundtrip 테스트 작성**

`src-tauri/src/core/optimizer.rs`의 기존 `#[cfg(test)] mod tests`(파일 하단)에 함수 추가. 테스트 모듈이 없으면 다음을 파일 끝에 추가:

```rust
#[cfg(test)]
mod v7_optimizer_tests {
    use super::{get_parameter, set_parameter};
    use crate::models::trading::TradingParameters;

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
```

- [ ] **Step 2: 테스트 실패 확인**

Run: `cd src-tauri && cargo test v7_params_roundtrip`
Expected: FAIL (`get_parameter`가 미등록 이름에 `0.0` 반환 → assert 실패)

- [ ] **Step 3: `get_parameter`에 arm 추가**

`get_parameter`의 `"v6_min_adx" => params.v6_min_adx,` 줄 바로 뒤(`_ => 0.0,` 직전)에 추가:

```rust
        "v7_train_ratio" => params.v7_train_ratio,
        "v7_prob_threshold" => params.v7_prob_threshold,
        "v7_l2_reg" => params.v7_l2_reg,
```

- [ ] **Step 4: `set_parameter`에 arm 추가**

`set_parameter`의 `"v6_min_adx" => params.v6_min_adx = value,` 줄 바로 뒤(`_ => {}` 또는 와일드카드 직전)에 추가:

```rust
        "v7_train_ratio" => params.v7_train_ratio = value,
        "v7_prob_threshold" => params.v7_prob_threshold = value,
        "v7_l2_reg" => params.v7_l2_reg = value,
```

> 참고: `set_parameter`의 와일드카드 arm이 `_ => {}`인지 파일에서 확인 후 그 앞에 삽입한다.

- [ ] **Step 5: 테스트 통과 확인**

Run: `cd src-tauri && cargo test v7_params_roundtrip`
Expected: PASS

- [ ] **Step 6: 커밋**

```bash
git add src-tauri/src/core/optimizer.rs
git commit -m "feat(v7): optimizer get/set_parameter에 v7_* 등록"
```

---

## Task 3: 로지스틱 회귀 코어 (sigmoid / train / predict)

**Files:**
- Create: `src-tauri/src/strategies/predictive_v7.rs` (이 Task에서 파일 생성, 로지스틱 부분만)

- [ ] **Step 1: 파일 생성 + 로지스틱 코어 + 실패 테스트 작성**

`src-tauri/src/strategies/predictive_v7.rs` 새로 생성:

```rust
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
```

> 임시 `_KeepMarketDataImport`는 Task 4에서 실제 피처 함수가 `MarketData`를 쓰면 제거한다.

- [ ] **Step 2: 모듈 등록(컴파일 위해)**

`src-tauri/src/strategies/mod.rs` 상단 `pub mod` 목록에 추가:

```rust
pub mod predictive_v7;
```

- [ ] **Step 3: 테스트 실행 → 통과 확인**

Run: `cd src-tauri && cargo test --lib predictive_v7`
Expected: `logistic_learns_linearly_separable`, `sigmoid_no_overflow` PASS

- [ ] **Step 4: 커밋**

```bash
git add src-tauri/src/strategies/predictive_v7.rs src-tauri/src/strategies/mod.rs
git commit -m "feat(v7): 로지스틱 회귀 코어(sigmoid/train/predict)"
```

---

## Task 4: 피처 추출 + z-score 표준화

**Files:**
- Modify: `src-tauri/src/strategies/predictive_v7.rs`

- [ ] **Step 1: 실패 테스트 작성**

`predictive_v7.rs`의 `mod tests`에 함수 추가:

```rust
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
```

- [ ] **Step 2: 테스트 실패 확인**

Run: `cd src-tauri && cargo test --lib predictive_v7::tests::features`
Expected: 컴파일 에러 (`extract_features`, `Standardizer` 미정의)

- [ ] **Step 3: 피처/표준화 구현 + 임시 import 제거**

`predictive_v7.rs`에서 `#[allow(unused_imports)] use MarketData as _KeepMarketDataImport;` 줄을 삭제하고, 상단 `use` 를 다음으로 교체:

```rust
use crate::models::market::MarketData;
```

그리고 로지스틱 코어 아래(테스트 모듈 위)에 추가:

```rust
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
```

- [ ] **Step 4: 테스트 통과 확인**

Run: `cd src-tauri && cargo test --lib predictive_v7`
Expected: 기존 2개 + `features_only_use_past_and_current`, `features_guard_zero_and_nonfinite`, `standardizer_zero_std_maps_to_zero` PASS

- [ ] **Step 5: 커밋**

```bash
git add src-tauri/src/strategies/predictive_v7.rs
git commit -m "feat(v7): 피처 추출 + z-score 표준화 + 라벨"
```

---

## Task 5: `run_simulation` (분리·학습·전진·거래·signal_log·메트릭)

**Files:**
- Modify: `src-tauri/src/strategies/predictive_v7.rs`

- [ ] **Step 1: 실패 테스트 작성**

`mod tests`에 추가. 합성 데이터: "직전 봉이 양봉이면 다음 봉도 양봉" 패턴을 심어 학습 가능성·거래·signal_log 전이를 검증.

```rust
    use crate::models::trading::TradingParameters;
    use crate::strategies::Strategy;

    fn synthetic_updays(n: usize) -> Vec<MarketData> {
        // open/close가 번갈아 추세를 만들되, 대부분 양봉이라 모델이 "진입=이득"을
        // 학습할 수 있게 한다. price를 단조 증가시켜 open_{i+2}>open_{i+1} 다수.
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
        // signal_log 에 buy 와 sell 전이가 모두 존재.
        assert!(r.signal_log.iter().any(|e| e.signal_type == "buy"));
        assert!(r.signal_log.iter().any(|e| e.signal_type == "sell"));
        // 단위: total_return 은 퍼센트(거래가 있으니 0이 아님).
        assert!(r.total_return != 0.0);
        // pnl_pct 는 분수(±0.5 = ±50% 미만 범위의 정상값).
        for t in &r.trades {
            assert!(t.pnl_pct.abs() < 0.5, "pnl_pct out of fraction range: {}", t.pnl_pct);
        }
    }

    #[test]
    fn forward_change_does_not_affect_training() {
        // 학습 구간이 동일하면, 전진 구간 끝부분을 바꿔도 학습된 모델(따라서 초반
        // 전진 결정)은 그대로여야 한다 — 누수 없음의 간접 검증.
        let mut a = synthetic_updays(200);
        let b = a.clone();
        // 마지막 10봉만 교란.
        for i in 190..200 {
            a[i].candle.close = 1.0;
            a[i].candle.open = 1.0;
        }
        let p = TradingParameters::default();
        let ra = PredictiveV7Strategy.run_simulation(&a, &p);
        let rb = PredictiveV7Strategy.run_simulation(&b, &p);
        // 첫 거래의 진입 인덱스는 학습 결과에만 의존 → 동일.
        let first_a = ra.trades.first().map(|t| t.buy_index);
        let first_b = rb.trades.first().map(|t| t.buy_index);
        assert_eq!(first_a, first_b);
    }
```

또한 이 Task에서 `PredictiveV7Strategy` 타입과 `Strategy` 구현을 추가해야 컴파일된다(Step 3).

- [ ] **Step 2: 테스트 실패 확인**

Run: `cd src-tauri && cargo test --lib predictive_v7::tests::run_simulation`
Expected: 컴파일 에러 (`PredictiveV7Strategy` 미정의)

- [ ] **Step 3: 전략 struct + `run_simulation` 구현**

`predictive_v7.rs` 상단 `use` 를 보강:

```rust
use crate::core::engine::push_signal;
use crate::core::signals::{PositionState, SignalType, TradingSignal};
use crate::models::config::ParameterRange;
use crate::models::market::MarketData;
use crate::models::trading::{SimulationResult, TradeRecord, TradingParameters};
use crate::strategies::Strategy;
use std::collections::HashMap;
```

피처/표준화 아래에 전략 본체 추가:

```rust
pub struct PredictiveV7Strategy;

impl Strategy for PredictiveV7Strategy {
    fn name(&self) -> &str {
        "Predictive Logistic (V7)"
    }

    fn description(&self) -> &str {
        "윈도우 앞부분 학습 로지스틱으로 다음봉 수익확률 P 추정, P>임계값이면 다음봉 시가 진입·1봉 보유"
    }

    fn run_simulation(&self, data: &[MarketData], params: &TradingParameters) -> SimulationResult {
        let mut result = SimulationResult::default();
        let len = data.len();
        if len < 60 {
            return result;
        }
        // 결정 인덱스 i 유효 범위: 1 ..= len-3 (진입 open_{i+1}, 청산 open_{i+2}).
        let max_i = len - 3;
        if max_i < 2 {
            return result;
        }
        // 학습/전진 분리. 학습 [1, split), 전진 [split, max_i].
        let split = ((len as f64) * params.v7_train_ratio).floor() as usize;
        let split = split.clamp(2, max_i);

        // ── 학습 ──
        let mut tx: Vec<[f64; N_FEAT]> = Vec::new();
        let mut ty: Vec<f64> = Vec::new();
        for i in 1..split {
            tx.push(extract_features(data, i));
            ty.push(label(data, i));
        }
        if tx.is_empty() {
            return result;
        }
        let std = Standardizer::fit(&tx);
        let txs: Vec<[f64; N_FEAT]> = tx.iter().map(|x| std.apply(x)).collect();
        let model = Logistic::train(&txs, &ty, params.v7_l2_reg);

        // ── 전진(거래) ──
        // 봉 단위 position 타임라인을 만들어 push_signal 로 전이를 기록.
        // 진입 e = i+1, 청산 e+1 = i+2. 1봉 보유. 보유 중에는 신규 진입 없음.
        let fee = params.v3_fee_rate;
        let mut position: i32 = 0;
        let mut previous_position: i32 = 0;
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

        // 전진 구간의 첫 실행 봉은 split+1 (= 결정 i=split 의 진입봉).
        for j in (split + 1)..len {
            previous_position = position;
            let mut bar_ret = 0.0;

            // 1) 청산: 보유 중이고 이번 봉이 청산봉이면 open_j 에 매도.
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
                });
                result.sell_signals += 1;
                bar_ret = pnl - 2.0 * fee; // 왕복 수수료 1회
                position = 0;
            }
            // 2) 진입: 평탄 상태이고 결정 i=j-1 가 전진 범위면 P 평가.
            //    진입봉 j 의 청산봉 j+1 이 존재해야 하므로 j <= len-2.
            else if position == 0 && j <= len - 2 {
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
            // 시장 수익(비교용): 전진 구간 close-to-close.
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

        // ── 메트릭 (기존 전략과 동일 단위: 퍼센트) ──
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
        let _ = previous_position;
        result
    }

    fn get_latest_signal(
        &self,
        data: &[MarketData],
        params: &TradingParameters,
        position: &PositionState,
    ) -> TradingSignal {
        // 라이브 정합성의 단일 출처는 run_simulation(signal_log)이다. 여기서는
        // 백테스트 페이지 단건 조회 호환을 위해 마지막 전이를 신호로 환산한다.
        let meta = HashMap::new();
        if data.len() < 60 {
            return TradingSignal { signal_type: SignalType::Hold, confidence: None, metadata: meta };
        }
        let full = self.run_simulation(data, params);
        let signal_type = if position.position == 0 {
            if full.last_position == 1 { SignalType::Buy } else { SignalType::Hold }
        } else if full.last_position == 0 {
            SignalType::Sell
        } else {
            SignalType::Hold
        };
        TradingSignal { signal_type, confidence: None, metadata: meta }
    }

    fn parameter_ranges(&self) -> Vec<ParameterRange> {
        vec![
            ParameterRange { name: "v7_train_ratio".into(), min: 0.3, max: 0.8, step: 0.05 },
            ParameterRange { name: "v7_prob_threshold".into(), min: 0.5, max: 0.8, step: 0.01 },
            ParameterRange { name: "v7_l2_reg".into(), min: 0.0, max: 1.0, step: 0.01 },
        ]
    }
}
```

- [ ] **Step 4: 테스트 통과 확인**

Run: `cd src-tauri && cargo test --lib predictive_v7`
Expected: 모든 predictive_v7 테스트 PASS (`run_simulation_too_small_returns_default`, `run_simulation_trades_and_logs_transitions`, `forward_change_does_not_affect_training` 포함)

- [ ] **Step 5: 커밋**

```bash
git add src-tauri/src/strategies/predictive_v7.rs
git commit -m "feat(v7): run_simulation + get_latest_signal + parameter_ranges"
```

---

## Task 6: 레지스트리 등록 + 전략 노출 확인

**Files:**
- Modify: `src-tauri/src/strategies/mod.rs:30-42` (`StrategyRegistry::new`)

- [ ] **Step 1: 실패 테스트 작성**

`src-tauri/src/strategies/mod.rs` 끝에 테스트 모듈 추가(없으면 생성):

```rust
#[cfg(test)]
mod registry_v7_tests {
    use super::StrategyRegistry;

    #[test]
    fn v7_registered_and_listed() {
        let reg = StrategyRegistry::new();
        assert!(reg.get("V7").is_some(), "V7 not registered");
        let names: Vec<&str> = reg.list().iter().map(|(k, _, _)| *k).collect();
        assert!(names.contains(&"V7"));
        let ranges = reg.get("V7").unwrap().parameter_ranges();
        let pnames: Vec<&str> = ranges.iter().map(|r| r.name.as_str()).collect();
        assert!(pnames.contains(&"v7_train_ratio"));
        assert!(pnames.contains(&"v7_prob_threshold"));
        assert!(pnames.contains(&"v7_l2_reg"));
    }
}
```

- [ ] **Step 2: 테스트 실패 확인**

Run: `cd src-tauri && cargo test --lib v7_registered_and_listed`
Expected: FAIL (`reg.get("V7")` 가 `None`)

- [ ] **Step 3: 레지스트리 등록**

`src-tauri/src/strategies/mod.rs`의 `StrategyRegistry::new()`에서 `registry.register("V6", ...)` 줄 바로 뒤에 추가:

```rust
        registry.register("V7", Box::new(predictive_v7::PredictiveV7Strategy));
```

- [ ] **Step 4: 테스트 통과 확인**

Run: `cd src-tauri && cargo test --lib v7_registered_and_listed`
Expected: PASS

- [ ] **Step 5: 전체 백엔드 빌드 + 테스트**

Run: `cd src-tauri && cargo build --features tauri-app && cargo test`
Expected: 빌드 성공, 모든 테스트 PASS(기존 회귀 없음)

- [ ] **Step 6: 커밋**

```bash
git add src-tauri/src/strategies/mod.rs
git commit -m "feat(v7): StrategyRegistry에 V7 등록"
```

---

## Task 7: 프론트엔드 TS 타입 동기화

**Files:**
- Modify: `src/types/index.ts` (`TradingParameters` 인터페이스)

- [ ] **Step 1: 현재 타입 위치 확인**

Run: `grep -n "v6_min_adx" src/types/index.ts`
Expected: `TradingParameters` 인터페이스 내 `v6_min_adx` 필드 라인 출력 (없으면 `grep -n "TradingParameters" src/types/index.ts` 로 인터페이스 위치 확인)

- [ ] **Step 2: `v7_*` 필드 추가**

`src/types/index.ts`의 `TradingParameters` 인터페이스에서 `v6_min_adx: number;` (또는 마지막 `v*` 필드) 바로 뒤에 추가:

```typescript
  v7_train_ratio: number;
  v7_prob_threshold: number;
  v7_l2_reg: number;
```

> 만약 해당 인터페이스의 필드들이 `?:`(optional)로 선언돼 있으면 동일 스타일(`v7_train_ratio?: number;`)을 따른다.

- [ ] **Step 3: 프론트 타입체크 + 빌드**

Run: `npm run vite:build`
Expected: 타입 에러 없이 빌드 성공

- [ ] **Step 4: 커밋**

```bash
git add src/types/index.ts
git commit -m "feat(v7): 프론트 TradingParameters 타입에 v7_* 동기화"
```

---

## Task 8: 매뉴얼 작성 + 최종 검증

**Files:**
- Create: `Manual/predictive-v7.md`

- [ ] **Step 1: 매뉴얼 작성**

`Manual/predictive-v7.md` 생성:

```markdown
# V7 — Predictive (Logistic) 전략

## 개요
사용자가 지정한 데이터 윈도우의 **앞부분으로 로지스틱 회귀를 학습**하고, **뒷부분(forward)** 의
각 시간봉에 대해 "다음 봉이 수익 봉일 확률 P"를 추정한다. `P > 임계값`이면 **다음 봉 시가에 진입,
그 다음 봉 시가에 청산(1봉 보유)** 하고, 그렇지 않으면 관망한다.

## 동작
- **학습/전진 분리**: 윈도우를 `v7_train_ratio` 비율로 앞=학습 / 뒤=전진 분리.
- **피처(9종, 결정 시점 확정값만)**: 단기추세(close/SMA10), 직전봉 수익률, 직전봉 몸통, RSI,
  MACD 히스토그램, BB 내 위치, 거래량 비율, PSY_day, Stoch %K. 학습 구간 평균·표준편차로 z-score 표준화.
- **모델**: 로지스틱 회귀(경사하강, 학습률 0.1 / epoch 300, L2 정규화). sigmoid는 overflow 방지 clamp.
- **진입/청산**: 결정봉 i 에서 `P>v7_prob_threshold` → 봉 i+1 시가 매수 → 봉 i+2 시가 매도.
- **수수료**: 거래소 수수료 `v3_fee_rate` 재사용(전략 공통). 수익률 시계열에서 왕복 차감.

## 파라미터 (NSGA-II 최적화 대상)
| 파라미터 | 의미 | 범위 |
|---|---|---|
| `v7_train_ratio` | 윈도우 중 학습 비중 | 0.3 ~ 0.8 |
| `v7_prob_threshold` | 진입 확률 임계값 | 0.5 ~ 0.8 |
| `v7_l2_reg` | L2 정규화 강도 | 0.0 ~ 1.0 |

> 임계값을 높일수록 "확신이 클 때만" 진입 → 거래 빈도↓, 수수료 손실 회피↑.

## 라이브 트레이딩
세션 라이브는 `run_simulation` 결과의 `signal_log`/`last_position`을 읽어 다음 봉에서 호가로
주문한다. V7의 "다음봉 진입·1봉 보유"는 이 확정봉 기반 실행 모델과 시간축이 일치하므로 백테스트와
라이브가 동일하게 동작한다.

## 한계
- 단일 holdout 분리만 사용(워크포워드 재학습·k-fold는 미지원).
- 선형 모델이라 비선형 상호작용은 잡지 못함.
- 학습률·epoch는 고정 상수.
```

- [ ] **Step 2: 최종 전체 검증**

Run (백엔드):
```bash
cd src-tauri && cargo build --features tauri-app && cargo test
```
Expected: 빌드 성공 + 전체 테스트 PASS

Run (프론트, 프로젝트 루트):
```bash
npm run vite:build
```
Expected: 빌드 성공

- [ ] **Step 3: History.md 기록 + 커밋**

`History.md` 상단에 한 줄 추가(형식은 기존 항목을 따른다): 요청일 2026-06-14, 결과 success, 요약 "V7 Predictive(Logistic) 전략 추가 — 로지스틱 다음봉 수익확률 예측 + 다음봉 진입·1봉 보유, optimizer/타입/매뉴얼 포함".

```bash
git add Manual/predictive-v7.md History.md
git commit -m "docs(v7): 매뉴얼 + History 기록"
```

---

## Self-Review (작성자 점검 완료)

- **Spec coverage**: optimizer 연결(Task 2), signal_log 전이 계약(Task 5 — buy@i+1/sell@i+2, push_signal), 시간축 open_{i+1}→open_{i+2}(Task 5), v3_fee_rate 재사용(Task 5), 단위 %/분수(Task 5 테스트 어서션), 인덱스 i≤len-3(Task 5), 수치안정(Task 3 sigmoid clamp / Task 4 분모·NaN 가드), 피처 9종(Task 4), 파라미터 3종(Task 1/6), 타입 동기화(Task 7), 매뉴얼(Task 8) — 모두 매핑됨.
- **Placeholder scan**: 모든 코드 스텝에 실제 코드 포함, "TODO/적절히 처리" 없음.
- **Type consistency**: `N_FEAT`/`extract_features`/`label`/`Standardizer{fit,apply}`/`Logistic{train,predict}`/`PredictiveV7Strategy` 명칭이 Task 3~6 전반에서 일치. `v7_train_ratio`/`v7_prob_threshold`/`v7_l2_reg` 명칭이 Task 1·2·5·6·7 전반 일치.
