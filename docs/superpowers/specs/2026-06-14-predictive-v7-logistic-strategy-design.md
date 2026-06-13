# V7 — Predictive (Logistic) 전략 설계

> 작성일: 2026-06-14
> 상태: 설계 확정 (구현 전)

## TL;DR

- **무엇을**: 사용자가 지정한 데이터 윈도우의 앞부분으로 로지스틱 회귀를 학습해, 뒷부분(forward) 각 시간봉의 `P(close > open)`를 추정하고, `P > 임계값`이면 그 봉 **시가 매수 → 종가 매도**, 아니면 관망하는 새 전략(`V7`).
- **왜 단순한가**: 새 파일 1개(`strategies/predictive_v7.rs`) + 레지스트리 1줄 등록 + `TradingParameters`에 `v7_*` 4개 추가. `Strategy` 트레이트만 구현하면 백테스트·NSGA-II 최적화·holdout·라이브가 전부 **기존 흐름으로 자동 동작**. 최적화/holdout 인프라 변경 0.
- **예상 작업량**: 중간. Rust 전략 구현(로지스틱 GD 포함) + 파라미터 추가 + 테스트 + 매뉴얼. 프론트는 전략 선택 목록에 V7이 자동 노출되므로 추가 작업 최소.

## 배경 / 동기

기존 전략(V3/V3.1/V5/V6)은 모두 **규칙 기반 상태머신**이다. 본 전략은 성격이 다른 **예측 기반(분류) 전략**으로, "직전까지의 데이터로 다음 봉이 양봉일 확률을 추정해 확신이 높을 때만 인트라바 베팅"한다. CLAUDE.md에 V4(ML) 자리가 있으나 미구현 상태이며, 본 전략은 그와 별개로 `V7`로 추가한다.

## 핵심 함정 — Look-ahead(시점) 문제

"다음 시간봉 시가에 매수, 종가에 매도"를 현실에서 실행하려면, 예측은 **그 봉의 시가가 결정되는 순간 이미 알 수 있는 정보로만** 이뤄져야 한다. 그 봉 자체의 high/low/close를 피처로 쓰면 미래를 보고 베팅하는 것이라 백테스트만 환상적이고 실거래는 손실이다. 따라서:

- 봉 `i`를 매매할지 결정할 때 쓰는 피처는 **봉 `i-1`까지의 종가 정보 + 봉 `i`의 시가(open)** 만 사용한다. (open은 진입 시점에 이미 관측됨)
- z-score 표준화 통계(평균·표준편차)와 로지스틱 가중치는 **학습 구간에서만** 산출한다(데이터 누수 차단).

## 아키텍처

### 통합 방식 (인프라 변경 0)

- 새 파일: `src-tauri/src/strategies/predictive_v7.rs`
- `src-tauri/src/strategies/mod.rs`의 `StrategyRegistry::new()`에 `registry.register("V7", Box::new(predictive_v7::PredictiveV7Strategy));` 추가
- `Strategy` 트레이트의 `run_simulation` / `get_latest_signal` / `parameter_ranges`만 구현
- `src-tauri/src/models/trading.rs`의 `TradingParameters`에 `v7_*` 필드 추가 (기존 `v3_*` 패턴과 동일)

### 두 단계 학습의 분리

| 단계 | 무엇을 학습/탐색 | 어디서 |
|---|---|---|
| NSGA-II 하이퍼파라미터 탐색 | `prob_threshold`, `train_ratio`, `l2_reg`, `fee_rate` | 최적화 in-sample 윈도우 |
| 로지스틱 가중치(w, b) 적합 | 피처 계수 | `run_simulation` 호출마다 내부 경사하강 |

NSGA-II는 숫자 하이퍼파라미터만 다루고(`TradingParameters`), 로지스틱 가중치는 `run_simulation` 안에서 매 호출 적합되므로, 기존 최적화/holdout 파이프라인을 그대로 쓴다.

## 데이터 흐름

### `run_simulation(data, params)` 내부 절차

1. **분리**: `data`를 `v7_train_ratio`로 앞(=학습) / 뒤(=forward) 분리. 인덱스 `split = floor(len * train_ratio)`.
2. **학습 구간**: 각 봉의 피처 벡터와 라벨을 만들고, 피처별 평균·표준편차를 계산해 z-score 표준화 통계를 확정한 뒤, 로지스틱 가중치를 경사하강(L2 정규화)으로 적합.
3. **forward 구간**: 각 봉 `i`마다 학습된 통계로 피처를 표준화 → `P = sigmoid(w·x + b)` 계산 → `P > prob_threshold`면 그 봉 시가 매수·종가 매도, 아니면 관망.
4. **집계**: forward 구간의 봉 수익 시퀀스로 기존 `SimulationResult` 지표(total_return, win_rate, sharpe, sortino, max_drawdown, profit_factor 등) 계산.

### 라벨

```
y_i = 1 if close_i > open_i else 0
```

### 피처 (9종 고정, 전부 봉 i 진입 시점에 관측 가능)

1. 갭: `(open_i - close_{i-1}) / close_{i-1}`
2. 직전봉 수익률: `(close_{i-1} - close_{i-2}) / close_{i-2}`
3. 직전봉 몸통: `(close_{i-1} - open_{i-1}) / open_{i-1}`
4. RSI (봉 `i-1`)
5. MACD 히스토그램 (봉 `i-1`)
6. BB 내 위치: `(close_{i-1} - bollinger_middle) / (bollinger_upper - bollinger_lower)` (분모 0 가드)
7. 거래량 비율: `volume_{i-1} / volume_{i-2}` (분모 0 가드)
8. PSY_day (봉 `i-1`)
9. Stoch %K (봉 `i-1`)

> 모든 피처는 학습 구간 평균·표준편차로 z-score 표준화. 표준편차 0인 피처는 0으로 처리.

### 로지스틱 회귀 (Rust 순수 구현, 의존성 없음)

- `P = sigmoid(w·x + b)`, `sigmoid(z) = 1 / (1 + e^{-z})`
- 손실: 로지스틱 손실 + `l2_reg * ||w||²`
- 최적화: 배치 경사하강, **학습률 0.1 / epoch 300회 고정 상수**
- 가중치 초기값 0

### 수익 계산

- 매매한 봉 `i`: `bar_return = (close_i - open_i) / open_i - v7_fee_rate` (왕복 수수료)
- 관망한 봉: `bar_return = 0`
- 누적: `total_return = prod(1 + bar_return) - 1` (기존 전략과 동일한 복리 방식)

## 파라미터 (`parameter_ranges` / NSGA-II 튜닝)

| 파라미터 | 의미 | min | max | step |
|---|---|---|---|---|
| `v7_train_ratio` | 윈도우 중 학습 비중 | 0.3 | 0.8 | 0.05 |
| `v7_prob_threshold` | 진입 확률 임계값 | 0.5 | 0.8 | 0.01 |
| `v7_l2_reg` | L2 정규화 강도 | 0.0 | 1.0 | 0.01 |
| `v7_fee_rate` | 왕복 수수료 | 0.0 | 0.005 | 0.0001 |

학습률·epoch는 상수 고정(0.1 / 300). 임계값을 높게 최적화하면 "확신 클 때만 진입"이 되어 평균 변동폭이 수수료보다 작은 봉을 자연 회피한다.

> **필드 추가 방식**: 기존 `v31_*`/`v6_*`와 동일하게 각 `v7_*` 필드에 `#[serde(default = "d_v7_...")]`를 붙이고 default 함수를 추가하며, `impl Default for TradingParameters`에도 초기값을 넣는다. 이렇게 해야 `v7_*`가 없는 구버전 설정 JSON도 역직렬화된다.

## 라이브 트레이딩 (`get_latest_signal`)

1. 전달된 이력 전체로 로지스틱 적합 (z-score 통계 포함).
2. 가장 최근 마감봉까지의 피처로 다음 봉의 `P` 계산.
3. 포지션이 없고 `P > prob_threshold`면 `SignalType::Buy`, `confidence = Some(P)`, `metadata["prob"] = P`.
4. 포지션 보유 시 같은 봉 종가 시점에 `SignalType::Sell`.
5. 그 외 `SignalType::Hold`.

> 기존 전략이 `confidence`를 사용하지 않던 것과 달리, V7은 **P를 confidence로 노출**해 UI/알림에서 활용 가능.

## 에러 처리 / 엣지 케이스

- 데이터가 학습+예측에 부족하면(예: `data.len() < 60` 또는 split 후 한쪽이 비면) 빈 `SimulationResult::default()` 반환 (기존 전략의 `data.len() < 30` 가드와 동일 패턴).
- 분모 0 가드: BB 폭 0, 직전 거래량 0, `close_{i-2}` 0 등은 해당 피처를 0으로.
- 표준편차 0 피처는 표준화 시 0.

## 테스트 계획

- **Look-ahead 차단 테스트**: 피처 계산이 봉 `i`의 high/low/close를 참조하지 않음을 보장 (피처 함수는 `i-1`까지의 슬라이스 + `open_i`만 입력받도록 시그니처 설계).
- **누수 차단 테스트**: z-score 통계·로지스틱 가중치가 학습 구간에서만 산출되는지 (forward 구간 데이터를 바꿔도 학습 결과 불변).
- **학습 능력 테스트(합성 데이터)**: "직전봉이 양봉이면 다음봉도 양봉" 패턴을 인위적으로 심은 합성 시계열에서, 해당 피처 가중치가 양수로 학습되고 forward 수익이 양수인지 검증.
- **회귀 가드**: 기존 `cargo test` 전부 통과.

### 완료 기준 (체크리스트)

- [ ] `cargo build --features tauri-app` 성공
- [ ] `cargo test` 통과 (신규 + 기존)
- [ ] `npm run vite:build` 성공 (프론트 타입 에러 없음 — `TradingParameters` 타입 동기화)
- [ ] 프론트 전략 목록에 `V7` 노출 확인
- [ ] `Manual/predictive-v7.md` 작성

## 범위 밖 (YAGNI)

- 워크포워드 재학습 / k-fold 교차검증 (향후 확장 후보)
- 기대수익(확률×크기) 기반 진입 규칙 (지금은 확률 임계값만)
- 그래디언트 부스팅 등 비선형 모델
- 학습률·epoch의 파라미터화
- 프론트 전용 V7 시각화(별도 차트) — 기존 공통 결과 UI 재사용

## 영향 받는 파일

| 파일 | 변경 |
|---|---|
| `src-tauri/src/strategies/predictive_v7.rs` | 신규 — 전략 구현 + 테스트 |
| `src-tauri/src/strategies/mod.rs` | `V7` 레지스트리 등록 1줄 |
| `src-tauri/src/models/trading.rs` | `TradingParameters`에 `v7_*` 4필드 추가 |
| `src/types/index.ts` | `TradingParameters` 타입 동기화 (`v7_*`) |
| `Manual/predictive-v7.md` | 신규 매뉴얼 |
