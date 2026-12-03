# Simulation 기간 분석 · 워크포워드 검증 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

## TL;DR
- **Quick Summary**: Simulation 탭에 하위 탭 3개(단일 실행 / 기간 분석 / 워크포워드 검증)를 만든다. 하니스(`tests/walkforward_benchmark.rs`)에만 있던 워크포워드 로직을 라이브러리 `core/walkforward.rs`로 옮겨 앱과 하니스가 같은 코드를 쓴다.
- **Deliverables**: ① 기간 분석(월·분기·반기·연 분해, KPI, 누적·낙폭 차트, 구간 표, 국면 산점도) ② 워크포워드 검증(설정, 진행·취소, DB 저장, 요약 비교·누적·구간 표·산점도) ③ 파라미터 흔들림 · 이전 결과 불러오기 · CSV · Optimization 연결.
- **Estimated Effort**: 1단계 반나절 · 2단계 1 ~ 1.5일 · 3단계 반나절. 사용자 결정: **순서대로(1 → 2 → 3), 반복 6회 기본, 하위 탭**.

**Goal:** 사용자가 앱 안에서 전략의 기간별 holdout 성과를 돌리고 상세 분석한다.

**Architecture:** 기간 분석은 단일 실행 결과를 백엔드에서 시간봉 자산 곡선으로 복원해 달력 구간별로 집계한다. 워크포워드는 하니스 로직을 라이브러리로 옮긴 뒤, 최적화와 같은 백그라운드 태스크 + 취소 토큰 + 이벤트 방식으로 실행하고 구간 결과를 DB에 바로 저장한다. 요약 통계(반복 범위, 짝비교 t)는 프론트의 순수 함수가 구간 행으로 계산한다.

**Tech Stack:** Rust(Tauri 2, rusqlite, rayon), React 19 + Zustand + echarts-for-react, vitest.

**Spec:** 승인된 목업 https://claude.ai/artifact/3ysdsP1vyMQqAjKPg9uvYa (2026-11-01, 사용자 승인 2026-11-02). 아래 "설계 결정"이 목업을 보완한다.

## 설계 결정 (목업 보완, 구현자 판단 금지 항목)
- 기간 분석은 **단일 실행과 같은 데이터 구간(워밍업 없음)과 같은 수수료**를 쓴다 → 기간 분석 누적이 단일 실행 Total Return과 일치해야 한다.
- 워크포워드는 하니스와 같이 **240일 워밍업**, 평가 비용 = 수수료 0.05% + 슬리피지(기본 0.05%), 최적화도 같은 슬리피지(`OptimizerConfig.slippage`).
- 워크포워드 기본값(P*): 학습 누적(2020-01-01 고정 시작), OOS 목적함수 없음, 목적함수 Total Return · Max Drawdown · Monthly Median, 해 선택 Monthly Median 최대, 재설정 3개월, 운용 시작 2022-07-01, **반복 6회**, 인구·세대 100 · 100, 조기 종료 30, 12개월당 최소 거래 1(V8·V9 계열도 동일).
- 구간 경계는 UTC 달력 월 기준. 구간 수익 = 구간 시작 직전 봉 종가 대비.
- 상승 포착률 = Σ(단순 보유 ≥ 0 구간의 전략 수익) ÷ Σ(그 구간 단순 보유 수익) × 100, 하락 방어율 = (1 − Σ(단순 보유 < 0 구간 전략 수익) ÷ Σ(그 구간 단순 보유 수익)) × 100. 해당 구간이 없으면 `null`.
- 짝비교 t = 같은 구간끼리 (전략 − 기준) 반복 평균 차이의 평균 ÷ (표준편차 ÷ √구간 수). 기준 = 선택한 첫 번째 전략.

## Global Constraints
- 데스크톱 전용: `api.ts`의 새 함수는 PWA에서 `throw new Error("... only available in desktop mode")`(최적화와 같은 문구 형식).
- Tauri 커맨드는 `lib.rs` `invoke_handler![]`에 등록, 타입은 `src/types/index.ts`와 Rust 모델 일치.
- `Mutex<Connection>` 잠금은 `.await`/스레드 이동 전에 해제. 워크포워드 데이터는 잠금 안에서 미리 로드하고, 결과 저장은 워커 전용 `Connection::open(local_db_path())`.
- 마이그레이션은 `src-tauri/migrations/020_walkforward.sql` + `db/schema.rs`에 기존 패턴(“already exists” 무시)으로 등록.
- 백엔드 변경은 **사본에서 먼저 컴파일·테스트**한 뒤 실제 트리에 반영(tauri dev 상시 구동 → 저장 즉시 재시작, 라이브 세션 포함).
- UI 문구 한국어, 숫자 열은 tabular-nums. 기존 컴포넌트(`Card`, `Button`, `Select`, `NumberInput`, `MetricCard`) 사용.
- 커밋은 사용자가 요청할 때만. 각 Task 끝의 "체크포인트"는 검증 명령 통과까지.
- 기존 테스트 기준선: `cargo test` 266 통과 / 25 실패(기존 픽스처·프록시) / 14 무시 — 실패 수가 늘면 안 된다.

## Review Focus
1. **거래가 없는 구간·전략**: 구간 수익 0%, NaN/Infinity 없음, 포착률 분모 0이면 `null` → 화면 “—”. (Task 1 테스트 `no_trades_gives_zero_rows`)
2. **데이터 범위 밖 기간**: Since/Until에 데이터가 없거나 워크포워드 학습 시작이 데이터 시작보다 이르면 패닉 대신 한국어 오류 반환. (Task 4 `build_folds_rejects_start_before_data`, Task 2 빈 구간 오류)
3. **실행 중 취소**: 완료된 (전략, 반복) 구간은 DB에 남고 상태 `cancelled`, 화면은 부분 결과를 표시. (Task 6 `cancel_keeps_saved_folds`)
4. **중복 실행**: 워크포워드 실행 중 다시 시작하면 거부(“이미 실행 중인 검증이 있습니다”). (Task 6)
5. **구간 경계에 걸친 보유**: 구간 시작 시 보유 중이면 직전 종가 기준으로 이어서 계산하고, 경계 비용은 하니스 `chain_boundary_costs` 규칙. (Task 1 `open_position_spans_boundary`, Task 4 `chain_costs_match_harness`)

---

## File Structure
| 파일 | 책임 |
|---|---|
| `src-tauri/src/core/period_analysis.rs` (신규) | 시간봉 자산 곡선 복원, 달력 구간 집계, 요약 지표 |
| `src-tauri/src/core/walkforward.rs` (신규) | 구간 생성(고정 길이/누적), 데이터 로드, 해 선택 규칙, 운용 평가, 경계 비용, 전략 1개 실행 루프 |
| `src-tauri/src/db/walkforward_repo.rs` (신규) | 워크포워드 run/fold 저장·조회 |
| `src-tauri/migrations/020_walkforward.sql` (신규) | `walkforward_runs`, `walkforward_folds` |
| `src-tauri/src/commands/walkforward.rs` (신규) | start / cancel / list / get 커맨드, 진행 이벤트 |
| `src-tauri/src/commands/simulation.rs` (수정) | `simulate_periods` 추가, 데이터 로드 헬퍼 공유 |
| `src-tauri/src/models/analysis.rs` (신규) | 기간·워크포워드 직렬화 타입 |
| `src-tauri/src/state.rs`, `lib.rs`, `db/mod.rs`, `db/schema.rs`, `core/mod.rs`, `models/mod.rs`, `commands/mod.rs` (수정) | 등록 |
| `src-tauri/tests/walkforward_benchmark.rs` (수정) | 라이브러리 함수 호출로 교체(출력 형식 유지) |
| `src/lib/api.ts`, `src/types/index.ts` (수정) | API·타입 |
| `src/stores/simulationStore.ts` (수정) | 하위 탭, 기간 분석 상태 |
| `src/stores/walkforwardStore.ts` (신규) | 워크포워드 설정·진행·결과 |
| `src/lib/walkforwardStats.ts` (+ `.test.ts`) (신규) | 반복·구간 행 → 요약 통계 (순수 함수) |
| `src/components/simulation/PeriodAnalysis.tsx` (신규) | 기간 분석 화면 |
| `src/components/simulation/WalkforwardPanel.tsx`, `WalkforwardResults.tsx` (신규) | 설정·진행 / 결과 |
| `src/pages/SimulationPage.tsx`, `src/pages/OptimizationPage.tsx` (수정) | 하위 탭, 연결 버튼 |
| `Manual/simulation.md` (수정), `History.md` | 문서 |

---

## 1단계 — 기간 분석

### Task 1: 기간 집계 코어

**Files:**
- Create: `src-tauri/src/core/period_analysis.rs`, `src-tauri/src/models/analysis.rs`
- Modify: `src-tauri/src/core/mod.rs`, `src-tauri/src/models/mod.rs`
- Test: `period_analysis.rs` 내 `#[cfg(test)] mod tests`

**Interfaces:**
- Consumes: `strategies::trend_band_v8::positions_from_trades(len, &SimulationResult) -> Vec<bool>` (pub(crate)).
- Produces:
  - `pub enum Granularity { Month, Quarter, Half, Year }` (serde `lowercase`)
  - `pub fn bar_equity(data: &[MarketData], pos: &[bool], fee: f64) -> Vec<f64>` — 봉 i 종가 기준 자산(시작 1.0). 보유 중 `close[i]/close[i-1]` 곱, 포지션이 바뀌는 봉에서 `(1 - fee)` 곱.
  - `pub fn period_report(data: &[MarketData], result: &SimulationResult, fee: f64, g: Granularity) -> PeriodReport`
  - `models::analysis::{PeriodRow { start: String, end: String, ret: f64, bh: f64, trades: usize, wins: usize, max_dd: f64 }, EquityPoint { ts: String, strategy: f64, bh: f64 }, PeriodSummary { cum: f64, bh_cum: f64, max_dd: f64, bh_max_dd: f64, worst: f64, best: f64, beat: usize, up_capture: Option<f64>, down_defense: Option<f64> }, PeriodReport { rows: Vec<PeriodRow>, equity: Vec<EquityPoint>, summary: PeriodSummary }}` — 수익·낙폭은 %, `equity`는 일 단위(UTC 일 마지막 봉)로 줄인 값.

- [ ] **Step 1: 실패 테스트 작성**
  - `bar_equity_matches_engine_total_return`: 합성 상승·하락 데이터 + `TrendBandV8Strategy::new()` 결과로 `bar_equity` 마지막 값 −1을 %로 바꾼 값이 `result.total_return`과 1e-6 이내.
  - `quarters_bucket_by_calendar`: 2023-01-01부터 200일 시간봉 → `Quarter` 행 3개, 첫 행 `start == "2023-01-01"`, 각 행 수익을 곱하면 전체 누적과 1e-9 이내.
  - `no_trades_gives_zero_rows`: 항상 미보유 → 모든 `ret == 0.0`, `up_capture`·`down_defense` 계산은 단순 보유 부호에 따라 `Some(0.0)`/`Some(100.0)`, NaN 없음.
  - `open_position_spans_boundary`: 분기 경계를 넘어 보유한 거래 → 두 분기 수익의 곱이 그 거래 구간 가격 비율과 같음.
  - `capture_ratios_formula`: 손으로 만든 2개 구간(단순 보유 +10%/−10%, 전략 +5%/−2%) → `up_capture == Some(50.0)`, `down_defense == Some(80.0)`.
- [ ] **Step 2:** `cargo test --release --features tauri-app --lib period_analysis` → 컴파일 실패 확인
- [ ] **Step 3:** 위 시그니처 구현. 구간 키는 `timestamp`의 UTC 연·월에서 계산(분기 = (월−1)/3, 반기 = (월−1)/6).
- [ ] **Step 4:** 같은 명령 → 5개 통과
- [ ] **체크포인트**: 사본에서 `cargo build --features tauri-app` 성공

### Task 2: `simulate_periods` 커맨드 · API

**Files:**
- Modify: `src-tauri/src/commands/simulation.rs`, `src-tauri/src/lib.rs`, `src/lib/api.ts`, `src/types/index.ts`

**Interfaces:**
- Consumes: Task 1 `period_report`, `Granularity`.
- Produces:
  - `fn load_sim_data(conn, market, timeframe, since, until) -> Result<Vec<MarketData>, String>` — 기존 `run_simulation` 본문의 데이터 로드를 그대로 옮긴 헬퍼, 두 커맨드가 공유.
  - `#[tauri::command] pub fn simulate_periods(strategy_key: String, market: String, timeframe: String, params: HashMap<String, f64>, since: Option<String>, until: Option<String>, granularity: Granularity, state: State<'_, AppState>) -> Result<PeriodReport, String>` — 수수료는 `params.v3_fee_rate.max(v31_fee_rate)`(단일 실행과 동일). 데이터가 2봉 미만이면 `Err("선택한 기간에 데이터가 없습니다")`.
  - TS: `simulatePeriods(strategyKey, market, timeframe, params, since, until, granularity: "month"|"quarter"|"half"|"year"): Promise<PeriodReport>`, 타입 `PeriodRow`·`EquityPoint`·`PeriodSummary`·`PeriodReport`.

- [ ] **Step 1:** `run_simulation`이 `load_sim_data`를 쓰도록 바꾸고 `simulate_periods` 추가, `invoke_handler![]` 등록
- [ ] **Step 2:** 사본에서 `cargo build --release --features tauri-app` 성공, 기존 `cargo test` 기준선 유지
- [ ] **Step 3:** `api.ts`·`types/index.ts` 추가 후 실제 트리 `npm run vite:build` 성공
- [ ] **체크포인트**: 백엔드 실제 트리 반영(서버 재시작 안내)

### Task 3: 하위 탭 + 기간 분석 화면

**Files:**
- Create: `src/components/simulation/PeriodAnalysis.tsx`
- Modify: `src/pages/SimulationPage.tsx`, `src/stores/simulationStore.ts`

**Interfaces:**
- Consumes: Task 2 `simulatePeriods`, 타입.
- Produces:
  - 스토어: `subTab: "single" | "period" | "walkforward"`, `setSubTab`, `granularity`, `periodReport: PeriodReport | null`, `periodLoading`, `runPeriodAnalysis(): Promise<void>`(현재 전략·파라미터·기간 사용).
  - `SimulationPage`: 상단 고정 컨트롤 아래 하위 탭 버튼 3개(목업 문구: “단일 실행”, “기간 분석”, “워크포워드 검증”). URL `?tab=period|walkforward`로 초기 탭 지정.
  - `PeriodAnalysis`: 구간 단위 Select, KPI 6개(누적 · 최대 낙폭 · 최악 구간 · 단순 보유보다 나은 구간 수 · 상승 포착률 · 하락 방어율), 누적 로그 축 차트(전략 vs 단순 보유), 낙폭 차트, 구간 표(차이 색: 초록/빨강), 국면 산점도(x 단순 보유, y 전략, 대각선) — 모두 echarts.
  - 단일 실행 탭 버튼 “기간 분석으로 보기”: 탭 전환 + `runPeriodAnalysis()`.

- [ ] **Step 1:** 스토어·탭 구현, 단일 실행 탭은 기존 화면 그대로 렌더
- [ ] **Step 2:** `PeriodAnalysis` 구현, `null` 지표는 “—”
- [ ] **Step 3:** `npm run vite:build` 성공, `npx eslint` 신규 경고 0
- [ ] **Step 4 (사용자 확인 요청)**: V9-BB 2022-07-01 ~ 2026-09-30 단일 실행 Total Return과 기간 분석 누적이 같은지 화면에서 확인 요청
- [ ] **체크포인트**: History.md · `Manual/simulation.md` 기간 분석 절

---

## 2단계 — 워크포워드 검증

### Task 4: 워크포워드 라이브러리 + 하니스 이전

**Files:**
- Create: `src-tauri/src/core/walkforward.rs`
- Modify: `src-tauri/src/core/mod.rs`, `src-tauri/tests/walkforward_benchmark.rs`, `src-tauri/src/models/analysis.rs`
- Test: `walkforward.rs` 내 tests

**Interfaces:**
- Consumes: `optimizer::{Nsga2Optimizer, Window, Individual, optimizable_ranges, perturb}`, `day_psy_store::load_market_data`.
- Produces (하니스 동작을 그대로 옮기고, 스크래치 하니스의 `WF_ANCHOR`·`median`·`random` 규칙 포함):
  - `pub fn add_months(d: NaiveDate, m: i32) -> NaiveDate`
  - `pub enum SelectRule { P25, Return, Robust, Oos, Balanced, WrMatch { tol: f64, floor: f64 }, Median, Random }` + `impl FromStr`(“p25”, “return”, “robust”, “oos”, “balanced”, “wr_match”, “median”, “random”)
  - `pub struct WalkforwardConfig { pub strategies: Vec<String>, pub market: String, pub deploy_start: NaiveDate, pub end: NaiveDate, pub train_months: i32, pub anchor: Option<NaiveDate>, pub oos_months: i32, pub test_months: i32, pub repeats: usize, pub optimizer: OptimizerConfig, pub min_trades_per_year: usize, pub select: SelectRule, pub slippage: f64, pub warmup_days: i64 }` (serde)
  - `pub struct Fold { pub is_start: NaiveDate, pub oos_start: NaiveDate, pub test_start: NaiveDate, pub test_end: NaiveDate }`
  - `pub fn build_folds(cfg: &WalkforwardConfig, data_start: NaiveDate) -> Result<Vec<Fold>, String>` — 학습 시작 < `data_start`면 `Err("학습 시작 {날짜}이 데이터 시작 {날짜}보다 이릅니다")`
  - `pub struct FoldData { pub train: (Vec<MarketData>, usize), pub oos: Option<(Vec<MarketData>, usize)>, pub test: Vec<MarketData>, pub test_idx: usize, pub bh: f64 }`
  - `pub fn load_fold_data(conn: &Connection, market: &str, folds: &[Fold], warmup_days: i64) -> Result<Vec<FoldData>, String>`
  - `pub fn select<'a>(pop: &'a [Individual], rule: &SelectRule, strategy: &dyn Strategy, train: &[MarketData], months: (f64, f64)) -> &'a Individual`
  - `pub struct TestResult { ret, trades, wins, max_dd, start_hold, end_hold }`, `pub fn evaluate_test(strategy, params, data, test_idx, cost) -> TestResult`
  - `pub struct FoldOutcome { pub test: TestResult, pub bh: f64, pub is_return: f64, pub params: HashMap<String, f64> }`, `pub fn chain_boundary_costs(rows: &mut [FoldOutcome], cost: f64)`
  - `pub fn run_repeat(strategy: &dyn Strategy, key: &str, folds: &[Fold], data: &[FoldData], cfg: &WalkforwardConfig, cancel: &AtomicBool, on_fold: &mut dyn FnMut(usize)) -> Option<Vec<FoldOutcome>>` — 취소되면 `None`, 각 구간 끝에 `on_fold(index)`. 12개월당 최소 거래를 학습 개월 수에 비례 환산(하니스와 동일). 최적화 슬리피지는 항상 `cfg.slippage`로 덮어써 평가 비용과 맞추고(`optimizer.slippage = cfg.slippage`), 운용 평가 비용 = 0.0005 + `cfg.slippage`.

- [ ] **Step 1: 실패 테스트**
  - `build_folds_rolling`: 시작 2022-07-01, 학습 24, OOS 6, 운용 3, 끝 2023-01-01 → 2개, 첫 `is_start == 2020-01-01`
  - `build_folds_anchored`: `anchor = 2020-01-01` → 모든 `is_start == 2020-01-01`
  - `build_folds_rejects_start_before_data`: `data_start = 2021-01-01`, 학습 시작 2020-01-01 → `Err`
  - `chain_costs_match_harness`: 하니스 주석의 경계 비용 규칙(직전 끝 보유 ≠ 이번 시작 보유면 편도 1회, 마지막 보유 청산 1회) 3구간 예시
  - `select_median_picks_max_monthly_median`, `select_random_stays_in_front`
- [ ] **Step 2:** `cargo test --release --features tauri-app --lib walkforward` → 실패 확인
- [ ] **Step 3:** 하니스 함수들을 옮겨 구현(본문 그대로, `assert!` → `Err`)
- [ ] **Step 4:** 테스트 통과
- [ ] **Step 5:** 하니스가 라이브러리를 호출하도록 교체(환경변수·보고서 형식 유지, `WF_ANCHOR` 추가). `cargo test --release --features tauri-app --test walkforward_benchmark --no-run` 성공, `WF_SET=v9 WF_REPEATS=1 WF_POP=20 WF_GEN=5 WF_DEPLOY_START=2026-01-01 WF_TEST_MONTHS=3 WF_TRAIN_MONTHS=24 WF_OOS_MONTHS=6` 실행이 보고서를 끝까지 출력
- [ ] **체크포인트**: 사본 `cargo test` 기준선 유지

### Task 5: DB 테이블 · 저장소

**Files:**
- Create: `src-tauri/migrations/020_walkforward.sql`, `src-tauri/src/db/walkforward_repo.rs`
- Modify: `src-tauri/src/db/schema.rs`, `src-tauri/src/db/mod.rs`

**Interfaces:**
- Produces:
  - 테이블 `walkforward_runs(id INTEGER PK, created_at TEXT DEFAULT CURRENT_TIMESTAMP, status TEXT NOT NULL, config_json TEXT NOT NULL, finished_at TEXT)`, `walkforward_folds(id INTEGER PK, run_id INTEGER NOT NULL REFERENCES walkforward_runs(id) ON DELETE CASCADE, strategy_key TEXT NOT NULL, repeat INTEGER NOT NULL, fold_index INTEGER NOT NULL, test_start TEXT NOT NULL, test_end TEXT NOT NULL, ret REAL NOT NULL, bh REAL NOT NULL, trades INTEGER NOT NULL, wins INTEGER NOT NULL, max_dd REAL NOT NULL, params_json TEXT NOT NULL)` + 인덱스 `(run_id, strategy_key, repeat)`
  - `insert_run(conn, config_json: &str) -> rusqlite::Result<i64>`, `set_run_status(conn, id, status: &str) -> Result<()>`(완료·취소·실패 시 `finished_at` 기록), `insert_repeat(conn, run_id, strategy_key, repeat, folds: &[Fold], outcomes: &[FoldOutcome]) -> Result<()>`(트랜잭션 1회), `list_runs(conn) -> Result<Vec<WalkforwardRunSummary>>`, `get_run(conn, id) -> Result<WalkforwardRunDetail>`
  - `models::analysis::{WalkforwardRunSummary { id, created_at, status, config_json, strategies: Vec<String> }, WalkforwardFoldRow { strategy_key, repeat, fold_index, test_start, test_end, ret, bh, trades, wins, max_dd, params: HashMap<String,f64> }, WalkforwardRunDetail { summary: WalkforwardRunSummary, folds: Vec<WalkforwardFoldRow> }}`
  - 앱 시작 시 `status = 'running'`인 run을 `interrupted`로(최적화와 같은 위치)
- [ ] **Step 1: 실패 테스트** `repo_roundtrip`(in-memory DB에 마이그레이션 적용 → run 1개, 반복 2개 저장 → `get_run` 구간 행 수·값 일치, `params` 복원), `cascade_delete`
- [ ] **Step 2 ~ 4:** 실패 확인 → 구현 → 통과
- [ ] **체크포인트**: 사본 빌드·테스트 기준선

### Task 6: 워크포워드 커맨드

**Files:**
- Create: `src-tauri/src/commands/walkforward.rs`
- Modify: `src-tauri/src/commands/mod.rs`, `src-tauri/src/state.rs`, `src-tauri/src/lib.rs`, `src/lib/api.ts`, `src/types/index.ts`

**Interfaces:**
- Consumes: Task 4 전체, Task 5 저장소.
- Produces:
  - `state.rs`: `pub struct WalkforwardHandle { pub cancel_token: Arc<AtomicBool>, pub run_id: i64 }`, `AppState.walkforward: Mutex<Option<WalkforwardHandle>>` (`AppState::empty()`에도 추가)
  - `start_walkforward(config: WalkforwardConfig, app_handle, state) -> Result<i64, String>` — 실행 중이면 `Err("이미 실행 중인 검증이 있습니다")`. 잠금 안에서 데이터 시작일 조회·`build_folds`·`load_fold_data` 후 잠금 해제 → `tauri::async_runtime::spawn`에서 전략 × 반복마다 `run_repeat`, 완료한 반복을 워커 커넥션으로 `insert_repeat`, 이벤트 `wf:progress { run_id, strategy_key, repeat, fold, total_folds, done_units, total_units }`, 끝나면 상태(`completed`/`cancelled`/`failed`) 기록 + 이벤트 `wf:done { run_id, status }`, 핸들 제거
  - `cancel_walkforward(state) -> Result<bool, String>`, `list_walkforward_runs(state) -> Result<Vec<WalkforwardRunSummary>, String>`, `get_walkforward_run(id: i64, state) -> Result<WalkforwardRunDetail, String>`
  - TS: `startWalkforward(config)`, `cancelWalkforward()`, `listWalkforwardRuns()`, `getWalkforwardRun(id)`, `onWalkforwardEvent` (기존 `onOptimizationEvent` 재사용), 타입 `WalkforwardConfig`(snake_case 필드, Rust와 일치)·`WalkforwardFoldRow`·`WalkforwardRunSummary`·`WalkforwardRunDetail`
- [ ] **Step 1: 실패 테스트** (`commands/walkforward.rs` 내, 커맨드 본문을 `fn run_worker(...)`로 분리해 테스트) `cancel_keeps_saved_folds`: 합성 데이터 + V8, 반복 2회 중 첫 반복 후 취소 → DB에 반복 1개 구간만, 상태 `cancelled`
- [ ] **Step 2 ~ 4:** 실패 확인 → 구현 → 통과
- [ ] **Step 5:** 사본 `cargo build --release --features tauri-app`, `cargo test` 기준선 → 실제 트리 반영, `npm run vite:build`
- [ ] **체크포인트**: 서버 재시작 안내

### Task 7: 워크포워드 화면

**Files:**
- Create: `src/stores/walkforwardStore.ts`, `src/lib/walkforwardStats.ts`, `src/lib/walkforwardStats.test.ts`, `src/components/simulation/WalkforwardPanel.tsx`, `src/components/simulation/WalkforwardResults.tsx`
- Modify: `src/pages/SimulationPage.tsx`

**Interfaces:**
- Consumes: Task 6 API·타입.
- Produces:
  - `walkforwardStats.ts`: `summarize(rows: WalkforwardFoldRow[], baseline: string): StrategySummary[]` — `StrategySummary { key, cumMean, cumMin, cumMax, worstFold, foldSharpe, winRate, tradesPerRepeat, tVsBaseline: number | null, folds: { start, bh, mean }[] }`. 누적 = 반복마다 구간 수익 복리 → 평균·최소·최대. 구간 평균 = 같은 `fold_index`의 반복 평균.
  - 스토어: `config`(설계 결정의 P* 기본값, 반복 6), `running`, `progress`, `runId`, `detail`, `start()`, `cancel()`, `load(id)`, `refreshList()`; 이벤트 구독은 `SimulationPage` 마운트 시.
  - `WalkforwardPanel`: 목업 설정 패널(전략 다중 선택 칩, 학습 구간 누적/24/12개월, OOS 목적함수 사용 안 함/최근 6개월, 재설정 1/3/6개월/안 함(=운용 기간 전체 1구간), 운용 시작, 반복, 해 선택, 비용 0.1/0.2%, 인구·세대, 목적함수 칩) + 예상 시간 + 진행률 + 취소.
  - `WalkforwardResults`: 요약 비교 표(목업 열 순서), 누적 로그 축(평균 선 + 최소~최대 띠), 구간 표(색), 국면 산점도.
- [ ] **Step 1: 실패 테스트** (`npm run test`): `summarize`가 손으로 만든 2전략 × 2반복 × 3구간 입력에서 `cumMean`·`cumMin`·`cumMax`·`worstFold`·`tVsBaseline`(기준은 `null`) 기대값과 1e-9 이내, 반복 1개면 범위 = 평균.
- [ ] **Step 2 ~ 4:** 실패 확인 → 구현 → 통과
- [ ] **Step 5:** `npm run vite:build`, eslint 신규 경고 0
- [ ] **Step 6 (사용자 확인 요청)**: V9-BB 반복 1회 짧은 검증을 앱에서 실행해 진행률·취소·결과 표시 확인 요청
- [ ] **체크포인트**: History.md, `Manual/simulation.md` 워크포워드 절

---

## 3단계 — 분석 · 연결

### Task 8: 파라미터 흔들림 · 이전 검증 · CSV

**Files:**
- Modify: `src/components/simulation/WalkforwardResults.tsx`, `src/stores/walkforwardStore.ts`, `src/lib/walkforwardStats.ts`(+ test)

**Interfaces:**
- Produces: `paramDrift(rows, strategy, param): { start: string, mean: number, min: number, max: number }[]`(반복 간 범위), 결과 화면 파라미터 Select + 막대·범위 차트, “이전 검증 불러오기” 목록(`listWalkforwardRuns`), “CSV 내보내기”(구간 행 전체, `OptimizationPage.handleExportCsv`와 같은 Blob 방식), “최근 구간 파라미터를 프리셋으로 저장”(`SavePresetDialog` 재사용, 마지막 구간·첫 반복 파라미터).
- [ ] **Step 1:** `paramDrift` 테스트(반복 2개 값 → min/max/mean) 작성·실패 확인
- [ ] **Step 2:** 구현·통과, 화면 연결, `npm run vite:build`

### Task 9: Optimization → 기간 검증 연결

**Files:**
- Modify: `src/pages/OptimizationPage.tsx`, `src/pages/SimulationPage.tsx`

**Interfaces:**
- Consumes: `handleApplyToSimulation`(기존), 스토어 `setSubTab`, `runPeriodAnalysis`.
- Produces: 해 행에 “기간별 검증” 버튼 → `applyOptimizedParams` 후 `navigate("/simulation?tab=period")`, SimulationPage가 `tab=period` 진입 시 자동 `runPeriodAnalysis()`.
- [ ] **Step 1:** 구현, `npm run vite:build`
- [ ] **Step 2 (사용자 확인 요청)**: 최적화 해에서 버튼 → 기간 분석 화면 자동 실행 확인

### Task 10: 마무리 검증 · 문서

- [ ] 사본·실제 트리 `cargo build --features tauri-app`, `cargo test`(기준선 + 신규 통과), `npm run vite:build`, `npm run test`
- [ ] 하니스 스모크 실행(Task 4 Step 5 명령)으로 출력 형식 유지 확인
- [ ] `Manual/simulation.md` 최종 정리(하위 탭 3개, 지표 정의 표 — 목업 “분석 지표” 표와 같은 정의), History.md 기록
- [ ] 이 계획서를 `plans/archive/[complete]20261102_Simulation_Period_Walkforward.md`로 이동

## Dependencies · Critical Path
- 1단계: Task 1 → 2 → 3 (독립 배포 가능)
- 2단계: Task 4 → 5 → 6 → 7 (Task 5는 Task 4와 병렬 가능, Task 6은 둘 다 필요)
- 3단계: Task 8은 Task 7 이후, Task 9는 Task 3 이후(2단계와 무관)
- **Critical Path**: Task 4(하니스 이전) → Task 6(백그라운드 실행·취소) — 가장 위험. 하니스 출력이 바뀌면 지금까지의 검증 기록과 비교할 수 없게 되므로 Task 4 Step 5를 반드시 통과시킨다.
