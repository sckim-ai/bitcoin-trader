# 최적화 과적합 완화 (IS/OOS 균형 극대화)

## TL;DR
- **Quick Summary**: IS/OOS 수익이 반비례하는 Pareto front(과적합) 해소. 옵티마이저 비용/제약/탐색을 바로잡고, 구간 균형을 직접 목적함수로 추가하며, V5 구조적 결함을 고친 V5.1 전략을 신설.
- **Deliverables**: optimizer.rs 개선(수수료 고정·step 양자화·SBX·OOS 제약·월별 블록 목적함수), 섭동 강건성 평가, V5.1 전략, 매뉴얼.
- **Estimated Effort**: 1일

## 단계별 체크리스트

### 1단계 — 최적화 위생 (V5 결과 불변)
- [x] 수수료(`v3_fee_rate`, `v31_fee_rate`)를 최적화 대상에서 제외 (시뮬레이션 편집기에는 유지)
- [x] 미사용 `v3_volume_lookback`(V3/V5), `v31_volume_lookback`(V3.1/V6) 범위 제거
- [x] OOS 구간에도 `min_trades` 제약 (구간 길이 비례 환산)
- [x] `ParameterRange.step` 그리드 양자화 (초기화·교차·변이)

### 2단계 — 균형 목적함수
- [x] 월별 블록 수익: `monthly_p25`, `monthly_median`, `monthly_positive`
- [x] `oos_min_monthly` = min(IS 월환산, OOS 월환산)
- [x] 프론트 `ALL_METRICS` 노출

### 3단계 — 탐색 품질 / 강건성
- [x] SBX 교차(η=15, 변수별) + 변이 확률 1/n
- [x] Evaluate Holdout 시 파라미터 ±5% 섭동 8회 → `robust_mean` / `robust_min`

### 4단계 — V5.1 전략 (신규, V5 parity 유지)
- [x] 상대 거래량(vol / SMA(vol, lookback)) 임계값 `v51_*_vr_lo/hi`
- [x] urgent buy도 `set_volume` 갱신
- [x] 고정 손절·최대 보유를 `min_hold_bars`보다 먼저 판정
- [x] pow 제거(선형 보간), 수수료 비최적화 → 차원 축소
- [x] Registry 등록, 프론트 타입 동기화

## 의존성 / Critical Path
1 → 2 → 3 (모두 optimizer.rs) → 4 (독립, 1의 양자화/수수료 고정 혜택을 받음)

## 검증
- `cargo build --features tauri-app`, `cargo test --no-run`(실행 환경 이슈), `npm run vite:build`
