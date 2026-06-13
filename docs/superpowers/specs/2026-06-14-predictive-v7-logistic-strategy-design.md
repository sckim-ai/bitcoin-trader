# V7 — Predictive (Logistic) 전략 설계

> 작성일: 2026-06-14
> 상태: 설계 확정 (구현 전) — 코드리뷰 반영 rev.2

## TL;DR

- **무엇을**: 사용자가 지정한 데이터 윈도우의 앞부분으로 로지스틱 회귀를 학습해, 뒷부분(forward) 각 시간봉에 대해 "다음 봉이 수익 봉일 확률" `P`를 추정하고, `P > 임계값`이면 **다음 봉 진입 → 1봉 보유 후 청산**하는 새 전략(`V7`).
- **변경 범위(인프라)**: "변경 0"이 아니다. 신규 전략 파일 + 레지스트리 등록 + `TradingParameters` `v7_*` 필드 + **`optimizer.rs`의 `get_parameter`/`set_parameter` 이름 등록**(누락 시 NSGA-II가 조용히 무시) + `src/types/index.ts` 타입 동기화가 필요하다. 최적화 루프 자체와 holdout 로직은 재사용한다.
- **예상 작업량**: 중간. Rust 전략 구현(로지스틱 GD 포함) + 파라미터/optimizer 연결 + 테스트 + 매뉴얼.

## 배경 / 동기

기존 전략(V3/V3.1/V5/V6)은 모두 **규칙 기반 상태머신**이다. 본 전략은 성격이 다른 **예측 기반(분류) 전략**으로, "직전까지의 데이터로 다음 봉이 수익 봉일 확률을 추정해 확신이 높을 때만 베팅"한다.

## 핵심 함정 1 — Look-ahead(시점) 문제

봉을 매매할지 결정할 때 쓰는 피처는 **결정 시점에 이미 확정된 정보로만** 이뤄져야 한다. 그 봉(또는 미래 봉)의 high/low/close를 피처로 쓰면 미래를 보고 베팅하는 것이라 백테스트만 환상적이고 실거래는 손실이다. z-score 표준화 통계와 로지스틱 가중치는 **학습 구간에서만** 산출한다(데이터 누수 차단).

## 핵심 함정 2 — 백테스트와 라이브의 시간축 일치 (확정 결정사항)

라이브 세션 루프([session_engine.rs:122](../../../src-tauri/src/services/session_engine.rs))는 `filter_confirmed_candles`로 형성 중 봉을 버리고 **마감된 봉만** 본다. 따라서 "봉 i 안에서 시가매수·종가매도"(인트라바 왕복)는 라이브에서 재현 불가하다. **백테스트와 라이브를 동일하게** 맞추기 위해 V7의 실행 의미를 다음으로 못박는다:

> **결정은 봉 `i`(확정봉)까지의 피처로 → 봉 `i+1` 시가에 진입 → 봉 `i+2` 시가에 청산(1봉 보유).**

청산을 `open_{i+2}`로 두는 이유: 라이브는 매수·매도 모두 호가(orderbook best_bid, maker)로 체결되고([session_engine.rs:496-508](../../../src-tauri/src/services/session_engine.rs)) 매도는 다음 사이클에 나간다. `close_{i+1}` 청산은 **실현 불가한 백테스트 프록시**이므로 채택하지 않는다. `open_{i+1}→open_{i+2}`는 매수·매도가 모두 "다음 봉 시가 부근 체결"이라 라이브 프록시 수준이 동일 → 백테스트≡라이브. 이는 기존 전략이 따르는 "확정봉 신호 → 다음 봉 체결" 모델과 같은 클래스다.

## 라이브 계약 — `signal_log` / `last_*` (중요)

세션 라이브는 `get_latest_signal`이 아니라 **`run_simulation` 결과의 `signal_log`와 `last_*` 필드**로 실거래 신호를 해석한다([session_engine.rs:140](../../../src-tauri/src/services/session_engine.rs) `run_simulation` → [:256](../../../src-tauri/src/services/session_engine.rs) `last_signal_from_simulation(&result)` → [:285](../../../src-tauri/src/services/session_engine.rs) `signal_log` 영속화). 따라서 V7의 `run_simulation`은 기존 전략과 동일하게 다음을 반드시 채운다:

- `signal_log`: **전이 로그**(기존 `core::engine::push_signal`은 신호 타입이 **바뀔 때만** append — 매 봉 상태가 아님). V7은 buy 전이를 봉 `i+1`, sell 전이를 봉 `i+2`에 기록(서로 다른 index라야 단일-position 모델에서 두 전이가 표현됨)
- `last_position` (0/1), `last_buy_price`, `last_signal_type`, `trades`(`TradeRecord`)

`get_latest_signal`도 트레이트 요구상 구현하되(백테스트 페이지 단건 조회 호환), 라이브 정합성의 단일 출처는 `run_simulation`이다.

## 아키텍처

### 통합 지점

| 파일 | 변경 |
|---|---|
| `src-tauri/src/strategies/predictive_v7.rs` | 신규 — 전략 구현 + 단위 테스트 |
| `src-tauri/src/strategies/mod.rs` | `registry.register("V7", Box::new(predictive_v7::PredictiveV7Strategy));` |
| `src-tauri/src/models/trading.rs` | `TradingParameters`에 `v7_*` 필드 (serde default + `Default` impl) |
| `src-tauri/src/core/optimizer.rs` | `get_parameter`/`set_parameter`에 `v7_*` 이름 등록 (+ roundtrip 테스트) |
| `src/types/index.ts` | `TradingParameters` 타입에 `v7_*` 동기화 |
| `Manual/predictive-v7.md` | 신규 매뉴얼 |

> session_engine은 수수료로 `v3_fee_rate`를 쓰므로(아래 수수료 항목), V7이 `v3_fee_rate`를 재사용하면 **session_engine 변경 불필요**.

### 두 단계 학습의 분리

| 단계 | 무엇을 학습/탐색 | 어디서 |
|---|---|---|
| NSGA-II 하이퍼파라미터 탐색 | `v7_train_ratio`, `v7_prob_threshold`, `v7_l2_reg` | 최적화 in-sample 윈도우 (`get/set_parameter` 경유) |
| 로지스틱 가중치(w, b) 적합 | 피처 계수 | `run_simulation` 호출마다 내부 경사하강 |

## 데이터 흐름

### 결정 인덱스 / 학습-전진 분리 (off-by-one 명시)

- **결정 인덱스 `i`**: 봉 `i`까지 확정된 시점의 결정. 유효 범위 `1 ≤ i ≤ len-3` (피처는 `i, i-1`을, 진입은 `open_{i+1}`, 청산은 `open_{i+2}`를 필요로 함 → `i+2 ≤ len-1`).
- **라벨** `y_i = 1 if open_{i+2} > open_{i+1} else 0` (실현 가능한 1봉 보유 수익이 양인가).
- `split = floor(len * v7_train_ratio)` (양쪽 모두 최소 표본 보장하도록 clamp).
- **학습 표본**: `i ∈ [1, split)`.
- **전진(거래 결정) 표본**: `i ∈ [split, len-3]`. 결정 `i`가 참이면 **봉 `i+1` 시가 진입 → 봉 `i+2` 시가 청산**.

### 피처 (9종 고정, 전부 결정 시점 `i`에 확정된 값)

1. 단기 추세: `close_i / sma_10_i - 1`
2. 직전 봉 수익률: `(close_i - close_{i-1}) / close_{i-1}`
3. 직전 봉 몸통: `(close_i - open_i) / open_i`
4. RSI (봉 `i`)
5. MACD 히스토그램 (봉 `i`)
6. BB 내 위치: `(close_i - bollinger_middle) / (bollinger_upper - bollinger_lower)`
7. 거래량 비율: `volume_i / volume_{i-1}`
8. PSY_day (봉 `i`)
9. Stoch %K (봉 `i`)

> 미래 봉(`i+1`, `i+2`)의 어떤 값도 피처에 쓰지 않는다(진입가·청산가·라벨 전용). 학습 구간 평균·표준편차로 z-score 표준화하며, 표준편차 0 피처는 0으로 처리.

### 로지스틱 회귀 (Rust 순수 구현, 의존성 없음)

- `P = sigmoid(w·x + b)`, `sigmoid(z) = 1/(1+e^{-z})`, **`z`는 `[-30, 30]`로 clamp**(overflow 방지)
- 손실: 로지스틱 손실 + `v7_l2_reg * ||w||²` (**bias `b`는 L2에서 제외**)
- 최적화: 배치 경사하강, **학습률 0.1 / epoch 300회 고정 상수**, 가중치 초기값 0
- **수치 안정성**: 피처 계산 결과가 `NaN`/`inf`이거나 분모(BB 폭, `volume_{i-1}`, `close_{i-1}`)가 0이면 해당 피처를 0으로 대체

### 진입 규칙 / 수익 단위 (% vs 분수 명시)

- 결정 `i`에서 `P > v7_prob_threshold`면 봉 `i+1` 시가 진입 → 봉 `i+2` 시가 청산, 아니면 관망.
- **`TradeRecord.pnl_pct`는 분수(gross, 수수료 미차감)**: `(open_{i+2} - open_{i+1}) / open_{i+1}` (예: 0.01 = 1%). `buy_price = open_{i+1}`, `sell_price = open_{i+2}`. 기존 전략 규약과 동일.
- **수익률 시계열(메트릭용)**: 거래한 봉은 `pnl_pct - 2 * v3_fee_rate`(왕복 1회), 관망 봉은 0.
- **`SimulationResult` 단위**: `total_return`·`market_return`·`annual_return`·`avg_trade_return`은 **퍼센트(×100)**, `win_rate`도 퍼센트, `max_drawdown`도 퍼센트. 기존 전략과 동일하게 계산 로직 재사용.

## 수수료 (Issue 해소)

session_engine은 paper trade·equity 계산에 `params.v3_fee_rate`를 쓴다([:157](../../../src-tauri/src/services/session_engine.rs), [:224](../../../src-tauri/src/services/session_engine.rs), equity는 `(1 + pnl_pct - 2*fee)`). **V7도 `v3_fee_rate`를 그대로 재사용**한다(거래소 수수료는 전략이 아니라 계정 속성이므로 의미상으로도 자연스럽다). 따라서:

- `v7_fee_rate`는 **신설하지 않는다** (파라미터 1개 절감, 라이브/백테스트 수수료 자동 일치).
- V7 `run_simulation`의 수익률 시계열도 `v3_fee_rate`로 차감 → session_engine equity와 동일 기준.

## 파라미터 (`parameter_ranges` / NSGA-II 튜닝)

| 파라미터 | 의미 | min | max | step |
|---|---|---|---|---|
| `v7_train_ratio` | 윈도우 중 학습 비중 | 0.3 | 0.8 | 0.05 |
| `v7_prob_threshold` | 진입 확률 임계값 | 0.5 | 0.8 | 0.01 |
| `v7_l2_reg` | L2 정규화 강도 | 0.0 | 1.0 | 0.01 |

학습률·epoch는 상수 고정(0.1 / 300). 임계값을 높게 최적화하면 "확신 클 때만 진입"이 되어 평균 변동폭이 수수료보다 작은 봉을 자연 회피한다. 세 파라미터 모두 `get_parameter`/`set_parameter`에 등록한다.

> **필드 추가 방식**: 기존 `v31_*`/`v6_*`와 동일하게 각 `v7_*` 필드에 `#[serde(default = "d_v7_...")]`를 붙이고 default 함수를 추가하며, `impl Default for TradingParameters`에도 초기값을 넣는다. 구버전 설정 JSON 호환을 위해 필수.

## 라이브 트레이딩 동작 요약

1. 세션 사이클이 확정봉 전체로 `run_simulation` 실행.
2. V7은 윈도우 앞부분으로 로지스틱 적합 → 뒷부분 각 결정봉의 `P`로 봉 단위 position/transition 산출 → `signal_log`/`last_position`/`last_buy_price`/`trades` 채움.
3. 세션 엔진이 `last_signal_from_simulation`으로 마지막 전이를 읽어 다음 봉에서 주문(또는 paper 기록).
4. `get_latest_signal`은 `confidence = Some(P)`, `metadata["prob"] = P`로 P를 노출(UI/알림 활용 가능).

## 에러 처리 / 엣지 케이스

- 데이터 부족(`data.len() < 60` 또는 split 후 학습/전진 한쪽이 빔) → 빈 `SimulationResult::default()` 반환(기존 가드 패턴).
- 분모 0·`NaN`/`inf` 피처 → 0 처리 (위 수치 안정성 항목).
- 표준편차 0 피처 → 표준화 시 0.

## 테스트 계획

- **Look-ahead 차단**: 피처 함수가 미래 봉(`i+1`)이나 결정봉의 미확정 값을 참조하지 않음을 시그니처/테스트로 강제.
- **누수 차단**: z-score 통계·로지스틱 가중치가 학습 구간에서만 산출 — 전진 구간 데이터를 바꿔도 학습 결과 불변.
- **학습 능력(합성 데이터)**: "직전 봉이 양봉이면 다음 봉도 양봉" 패턴을 심은 합성 시계열에서 해당 피처 가중치가 양수로 학습되고 전진 수익이 양수.
- **signal_log 전이**: V7 `run_simulation`이 buy/sell 전이와 `last_position`/`last_buy_price`를 정확히 생성.
- **optimizer roundtrip**: `set_parameter(name, v)` 후 `get_parameter(name) == v`가 세 `v7_*` 모두 성립.
- **단위**: `total_return`은 %, `TradeRecord.pnl_pct`는 분수임을 어서션.
- **회귀 가드**: 기존 `cargo test` 전부 통과.

### 완료 기준 (체크리스트)

- [ ] `cargo build --features tauri-app` 성공
- [ ] `cargo test` 통과 (신규 + 기존)
- [ ] `npm run vite:build` 성공 (프론트 타입 에러 없음 — `v7_*` 타입 동기화)
- [ ] 프론트 전략 목록에 `V7` 노출 + `list_strategies()`의 V7 기본값이 0이 아니라 의도한 값으로 내려옴
- [ ] NSGA-II 결과 `parameters`에서 `v7_*` 값이 실제로 변함
- [ ] V7 `signal_log`가 buy/sell 전이를 생성
- [ ] 라이브(다음봉 진입·1봉 보유) 세션 사이클 동작 확인
- [ ] `Manual/predictive-v7.md` 작성

## 범위 밖 (YAGNI)

- 워크포워드 재학습 / k-fold 교차검증
- 기대수익(확률×크기) 기반 진입 규칙
- 그래디언트 부스팅 등 비선형 모델
- 학습률·epoch의 파라미터화
- 인트라바(동일 봉 시가→종가) 완벽 재현 — 라이브 불가하여 "다음봉 진입·1봉 보유"로 대체
- 전략별 fee accessor 추가 — `v3_fee_rate` 재사용으로 불필요
- 프론트 전용 V7 시각화 — 기존 공통 결과 UI 재사용
