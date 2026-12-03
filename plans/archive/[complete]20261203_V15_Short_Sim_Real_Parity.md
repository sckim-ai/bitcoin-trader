# V15-ML 숏: 시뮬레이션 = 실거래 일치 구현 계획

> 실행: superpowers:executing-plans (이 세션에서 순차 실행). 단계는 `- [ ]` 체크박스.

## TL;DR
- Quick Summary: 숏 규모 상한 · 진입 LTV · 자체 청산 · 강제청산 규칙을 한 곳에 정의해 시뮬레이션 · 페이퍼 · 실거래가 같은 규칙으로 동작하게 하고, 최적화에서 숏 규모를 지정한다.
- Deliverables:
  1. 숏 규모 상한 0.837(거래소 최대 LTV 0.85 기준) — 시뮬레이션 · 실거래 공통
  2. 시뮬레이션 · 페이퍼의 자체 청산(봉 종가)과 강제청산(봉 고가, 수수료 1%)
  3. 실거래: 규모 0.594 초과 허용(진입 LTV 상향), 자체 청산 기준을 대여별 진입 LTV로 계산
  4. 최적화 화면의 숏 규모 입력(고정값, 해에 저장)
- Estimated Effort: 태스크 5개 · M

**Spec:** 사용자 요청(2026-12-03): "실거래와 동일하게", "최대가 0.85배라면 이거까지만 적용", "강제 청산도 구현", "최적화도 숏 규모 지정". 자체 청산 기준은 같은 날 사용자 선택: "0.80 유지 + 큰 규모만 상향".
**Architecture:** 대여 조건 상수와 규칙 함수를 `strategies/trend_band_v8.rs`의 `ShortTerms` 옆에 둔다(전략 계층은 `services`에 의존하지 않는다). 회계 두 곳(`result_from_signed`, `bar_equity`)이 `ShortTerms::stop`으로 같은 청산 판정을 쓰고, `real_short`는 같은 상수 · 함수로 금액과 청산 기준을 계산한다.
**Non-goals:** 워크포워드 화면의 숏 규모 입력(0.5 유지), 계정 한도 3,000만 원의 시뮬레이션 반영(시뮬레이션 자금은 상대값), 이용수수료 누적분의 LTV 반영, 추가 담보 · 추가 대여.

## Global Constraints
- 거래소 조건(2026-11-29 · 12-03 실측): 최대 진입 LTV 0.85, 강제청산 LTV 0.95(수수료 1%), 이용수수료 하루 0.05%.
- 규칙:
  - 숏 규모 상한 = 0.85 × 0.99(KRW 잔고 중 담보로 쓰는 비율) × 0.995(환산 가격 여유) = 0.8372925
  - 진입 LTV = max(0.60, 규모 / 0.99)
  - 자체 청산 LTV = max(0.80, 진입 LTV + 0.05)
  - 청산(자체 · 강제) 뒤에는 전략이 그 숏 구간을 벗어날 때까지 미보유 (실거래 현재 동작과 동일)
- 규모 0.594 이하의 기존 결과는 바뀌지 않아야 한다(과거 숏 최대 역행 +17.3% < 자체 청산 +33.3%).
- `src-tauri` 수정은 스크래치 사본에서 하고 정각을 피해 한 번에 반영한다(앱 재시작 1회). 실거래 세션 53(규모 0.5) 실행 중.

## Evidence
- `src-tauri/src/strategies/trend_band_v8.rs#ShortTerms` — `{ size, fee_day }`, `ShortTerms::of(params)`.
- `src-tauri/src/strategies/trend_band_v8.rs#result_from_signed` — 봉별 복리 회계, 숏은 `short_rel`(진입가 기준 선형), 거래 기록 생성.
- `src-tauri/src/strategies/trend_band_v8.rs#signed_positions_from_trades` — 거래에서 포지션 복원(`sell_index` 봉은 미보유).
- `src-tauri/src/core/period_analysis.rs#bar_equity` — 같은 회계의 자산 곡선판. `period_report`가 복원한 포지션으로 호출.
- `src-tauri/src/core/walkforward.rs#evaluate_test` — 숏 순손익 `short_net`(가격 · 일수 · 비용).
- `src-tauri/src/models/trading.rs#TradeRecord::growth` — `pnl_pct` 기반(월별 블록 · 세션 자산).
- `src-tauri/src/services/session_engine.rs` 242행 — 페이퍼 거래 행은 `t.sell_price` · `t.pnl_pct` · `t.sell_signal` 그대로 기록.
- `src-tauri/src/services/real_short.rs#short_sizing`, `#cover_reason`, `ENTRY_LTV` · `COVER_LTV` · `LIMIT_MARGIN`.
- `src-tauri/src/core/optimizer.rs#optimizable_ranges_for` — 숏 스위치를 min = max 고정 범위로 두는 방식. 고정 범위는 해의 파라미터에 저장된다. `FIXED_PARAMS`에 `v15_short_size`.
- `src-tauri/src/commands/optimization.rs` 326 · 340 · 399 · 849행, `src-tauri/src/core/walkforward.rs` 396행 — `optimizable_ranges_for` 호출부.
- `src/pages/OptimizationPage.tsx` 229 · 267 · 715행, `src/stores/optimizationStore.ts#allowShort`.
- 실측: `scratchpad/dev/tests/short_mae_check.rs`(역행 폭), `short_size_check.rs`(규모별 수익), `lending_limit_probe.rs`(신청 테스트).
- 실행 명령(스크래치 사본): `cargo test --features tauri-app --lib <이름>`, `cargo test --release --test <파일> -- --ignored --nocapture`, `cargo check --features tauri-app --all-targets`. 프론트: `npx vitest run <파일>`(PowerShell, `D:\`), `npx tsc -b`.

## Critical Path
Task 1 → Task 2 → Task 3 → Task 5. Task 4는 Task 1 뒤 독립.

### Task 1: 대여 규칙의 단일 정의
- Complexity: design — 세 계층이 공유할 인터페이스를 정한다
- Validation mode: tdd
- Depends on: []
- Shared files: `trend_band_v8.rs`(Task 2)
- Files: Modify `src-tauri/src/strategies/trend_band_v8.rs`, `src-tauri/src/strategies/ml_signal.rs`(범위 0.1 ~ 0.85, step 0.05)
- Interfaces (Produces):
  ```rust
  pub const ENTRY_LTV: f64 = 0.60;  pub const MAX_LTV: f64 = 0.85;
  pub const LIQUIDATION_LTV: f64 = 0.95;  pub const LIQUIDATION_FEE: f64 = 0.01;
  pub const COLLATERAL_SHARE: f64 = 0.99;  pub const LIMIT_MARGIN: f64 = 0.995;
  pub const MAX_SHORT_SIZE: f64 = MAX_LTV * COLLATERAL_SHARE * LIMIT_MARGIN;
  pub fn entry_ltv(size: f64) -> f64;      // max(0.60, size / 0.99)
  pub fn cover_ltv(entry_ltv: f64) -> f64; // max(0.80, entry + 0.05)
  pub struct ShortStop { pub price: f64, pub fee: f64, pub label: &'static str } // "liquidation" | "ltv_cover"
  impl ShortTerms { pub fn stop(&self, entry: f64, bar: &Candle) -> Option<ShortStop>; }
  ```
  `ShortTerms::of`는 규모를 `MAX_SHORT_SIZE`로 자른다.
- Acceptance: 규모 1.0 → 0.8372925. 규모 0.5 진입 100 → 강제청산가 158.33, 자체 청산 133.33. 규모 0.837 진입 100 → 강제청산가 112.33, 자체 청산 105.91.
- Verification: `cargo test --features tauri-app --lib trend_band_v8` 통과
- Full code: no
- [x] Step 1: 테스트(위 Acceptance 수치) → 구현 → 통과

### Task 2: 시뮬레이션 회계에 청산 반영
- Complexity: integration — 회계 경로 3곳
- Validation mode: tdd + regression
- Depends on: [Task 1]
- Shared files: `trend_band_v8.rs`
- Files: Modify `trend_band_v8.rs#result_from_signed`, `core/period_analysis.rs#bar_equity`, `core/walkforward.rs#evaluate_test`
- Acceptance:
  - 강제청산: 거래 기록 `sell_price` = max(시가, 청산가), `pnl_pct`에 −1% 포함, `sell_signal` = `liquidation`. 자체 청산: 종가, `ltv_cover`.
  - 청산 뒤 전략 포지션이 −1로 유지되는 동안 `last_position` = 0, 봉 수익 0.
  - `bar_equity` 마지막 값 = `result_from_signed`의 `total_return`(청산 포함 데이터).
  - 실DB 회귀: 실행 216 최고 해, 규모 0.5 → 누적 +2,458.9%(수수료 0.05%) · +2,109.4%(슬리피지 포함) 불변.
- Verification: `cargo test --features tauri-app --lib trend_band_v8 period_analysis`, `cargo test --release --test short_size_check -- --ignored --nocapture`, `--test v15_short_check`
- Full code: no
- [x] Step 1: 합성 데이터 테스트(강제청산 · 자체 청산 · 미도달) → 구현 → 통과
- [x] Step 2: 실DB 회귀 수치 대조

### Task 3: 실거래 금액과 청산 기준
- Complexity: integration — 실제 주문 경로
- Validation mode: tdd + 실계정 신청 테스트(대여를 만들지 않음)
- Depends on: [Task 1]
- Files: Modify `src-tauri/src/services/real_short.rs`
- Interfaces: `short_sizing`은 시그니처 유지. 빌릴 금액 ≤ 잔고 × `MAX_SHORT_SIZE`, 담보 = min(빌릴 금액 / 0.60, 잔고 × 0.99). `cover_reason(sim_position, ltv, cover_at, age_days, max_days)` — `cover_at`은 대여의 진입 LTV(빌린 수량 × 진입가 / 담보)로 계산한 `cover_ltv`.
- Acceptance: 잔고 100만 · 규모 1.0 → 빌릴 금액 837,292 · 담보 990,000. 규모 0.5는 기존과 같은 값. 최대 금액이 신청 테스트를 통과하고 LTV 0.86은 거절.
- Verification: `cargo test --features tauri-app --lib real_short`, `--test lending_limit_probe -- --ignored --nocapture`
- 복구: 반영 뒤 문제 시 `git revert`로 되돌린다(앱 재시작 1회). 열린 대여가 있으면 업비트 앱에서 직접 상환 가능.
- Full code: no
- [x] Step 1: 테스트 수정 · 추가 → 구현 → 통과
- [x] Step 2: 실계정 신청 테스트 대조

### Task 4: 최적화의 숏 규모 지정
- Complexity: integration — 설정 → 탐색 범위 → 해 저장 → 화면
- Validation mode: tdd + ui
- Depends on: [Task 1]
- Files: Modify `models/config.rs#OptimizerConfig`(`short_size: f64`, 기본 0.5), `core/optimizer.rs#optimizable_ranges_for`(두 번째 인자를 `Option<f64>`로: `Some(규모)` = 숏 포함 + 규모 고정 범위), 호출부 4곳, `commands/optimization.rs`(요청 필드 `short_size`, 실행 기록 `constraints`), `src/stores/optimizationStore.ts`, `src/pages/OptimizationPage.tsx`, `src/types/index.ts`
- Acceptance: 숏 포함 시 해의 파라미터에 `v15_short_size`가 지정값으로 들어간다. 숏 미포함이면 없다. 화면: "숏 포함"을 켜면 "숏 규모" 입력(0.1 ~ 0.837) 표시, 실행 기록을 불러오면 그 실행의 규모로 복원.
- Verification: `cargo test --features tauri-app --lib optimizer`, `npx tsc -b`
- Full code: no
- [x] Step 1: 범위 테스트 → 백엔드 구현 → 통과
- [x] Step 2: 화면 입력 · 전송 · 복원

### Task 5: 통합 검증 · 반영 · 문서
- Depends on: [Task 2, Task 3, Task 4]
- [x] `cargo check --features tauri-app --all-targets`, 관련 lib 테스트, `tsc -b`
- [x] 실DB 실측표: 규모 0.5 / 0.594 / 0.7 / 0.837 / 1.0의 누적 수익 · MDD · 청산 건수
- [x] 저장소 반영(정각 회피) → 앱 기동 확인
- [x] `Manual/strategy-v15-ml.md`, `Manual/auto-trading.md`, `History.md`

## 결과 (2026-12-03 20:09 KST 반영)
- 단위 테스트: lib 218건 중 209 통과. 실패 9건은 기존 결함(픽스처에 마이그레이션 015 · 018 미적용 8건, 로컬 프록시 환경 의존 1건). 신규 11건 통과.
- 실DB 회귀: 규모 0.5 → +2,458.9% / +2,109.4%(슬리피지 포함)로 수정 전과 같음. 규모 1.0 · 0.85 → 0.837로 계산(+3,559.3%, 자체 청산 12건, 강제청산 0건).
- 실계정 신청 테스트(대여를 만들지 않음): 최대 규모 금액(빌릴 금액 8,372,925 / 담보 9,900,000, LTV 0.846) 통과. LTV 0.88 이상 `invalid_lending_ratio` 거절. LTV 0.86은 통과(거래소 표시 LTV 0.8499…).
- 미검증: 화면 직접 확인(최적화 숏 규모 입력, 청산 사유 표시), 규모 0.594 초과의 실제 대여, 전체 통합 테스트(`--test '*'`).
- 계획과 달라진 점: `Manual/optimization.md`는 없는 파일이라 최적화 설명을 `Manual/strategy-v15-ml.md`에 적음. 화면의 청산 사유 표시(`강제청산` · `LTV 청산`)를 시뮬레이션 거래 표와 라이브 차트 마커에 추가.
