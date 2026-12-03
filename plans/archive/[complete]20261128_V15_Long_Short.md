# V15-ML 롱 + 숏 (코인빌리기 공매도)

## TL;DR
- **Quick Summary**: V15-ML이 롱 신호 외에 숏 신호도 쓰도록 확장한다. 시뮬레이션·최적화·기간 분석·워크포워드·라이브(페이퍼)가 숏 포지션을 같은 회계로 처리한다. 최적화에는 "숏 포함" 설정을 둔다.
- **Deliverables**
  1. `ml_signal.py`가 숏 목표 비중(`short_signal`)도 기록
  2. 전략 V15-ML: `v15_short`(0/1), `v15_short_in`, `v15_short_out`, `v15_short_size`, `v15_borrow_fee_day`
  3. 부호 있는 포지션 회계(롱 +1 / 숏 −1), 거래 기록에 `side`·`weight`
  4. 최적화 설정 `allow_short`
  5. 라이브: 페이퍼 세션은 숏 진입·청산을 기록·알림. 실거래 세션은 숏 신호를 알림만 하고 주문하지 않음
  6. 화면: 파라미터, 거래 표시, 차트 마커, 최적화 체크박스
- **Estimated Effort**: 1일
- **범위 밖 (다음 단계)**: 실거래 대여·상환 주문. API 키에 코인빌리기 권한이 생겨야 실제 응답으로 검증할 수 있다.

## 설계 결정
| 항목 | 결정 | 이유 |
|---|---|---|
| 숏 신호 | 롱 설정 48개의 거울상, 같은 방식(분기마다 직전 12개월 상위 5개)으로 선택 | 연구(`short_ml.py`)에서 검증한 방식 그대로 |
| 포지션 전환 | 롱 ↔ 숏 직접 전환 없음. 한 봉은 반드시 미보유를 거침 | 실거래에서 상환과 신규 진입이 두 단계라 한 봉에 묶지 않음 |
| 숏 규모 | 자금의 `v15_short_size`(기본 0.5), 최적화 대상 아님 | 클수록 학습 구간 수익이 커져 최적화가 상한으로 몰림. 강제상환 여유를 정하는 위험 설정 |
| 이용수수료 | `v15_borrow_fee_day`(기본 하루 0.05%), 최적화 대상 아님 | 거래소가 정하는 비용 |
| 거래 기록 | `buy_*` = 진입, `sell_*` = 청산(시간순 유지), `side` = long / short, `weight` = 자금 대비 규모 | 기존 소비처(월별 집계, 자산 계산)가 시간순을 가정 |
| 라이브 거래 행 | 숏 진입 `short`, 숏 청산 `cover` (새 side 값) | buy / sell로 집계하는 기존 코드가 숏을 잘못 세지 않게 함 |
| 기존 전략 영향 | 롱 전용 결과는 수치가 완전히 같아야 함 | `tests/strategy_fingerprint.rs`로 확인 |

## 체크리스트
### 1. 신호 (Python + DB)
- [x] `ml_signal.py`: 숏 설정 48개, 숏 순수익(이용수수료 포함), 숏 비중 선택, `short_signal` 기록, `--report`에 롱 + 숏
- [x] 마이그레이션 022: `ml_signals.short_signal`
- [x] `attach_ml_signal`: `indicators.ml_short_signal`
### 2. 회계·전략 (Rust)
- [x] `TradeRecord.side` / `weight`, `ShortTerms`, `result_from_signed`, `signed_positions_from_trades`
- [x] 신호 어휘: `short` / `short hold` / `cover`
- [x] V15-ML 상태 기계 + 파라미터 5개 + `v15_out ≤ v15_in` 보정
- [x] `simulate_window`, `monthly_block_returns`, `period_analysis`, `walkforward::evaluate_test`
### 3. 최적화
- [x] `OptimizerConfig.allow_short`, 범위 선택(`optimizable_ranges_for`)
- [x] 명령·워크포워드 설정 전달, 실행 기록에 저장
### 4. 라이브
- [x] 페이퍼: 거래 행(short / cover), 포지션 `short`, 자산 계산(weight), 알림
- [x] 실거래: 숏 신호는 주문 없이 알림 1회
### 5. 화면
- [x] 타입, 시뮬레이션 거래 표·신호 색, 라이브 차트 마커·세션 표, 최적화 "숏 포함" 체크박스
### 6. 검증·문서
- [x] `cargo test`, `cargo build --features tauri-app`, 프런트 타입 검사
- [x] 실제 DB 신호로 Rust 시뮬레이션 수치를 Python 연구 수치와 대조
- [x] Manual, History

## 의존성 / Critical Path
1 → 2 → (3, 4) → 5 → 6. 백엔드는 사본에서 작업·테스트 후 한 번에 반영한다(앱이 `tauri dev`로 실행 중이고 실거래 세션이 있어 재시작을 1회로 줄임).

## 결과 (2026-11-28)
- 전 항목 완료. 실거래 대여·상환 주문은 범위 밖으로 남김(API 키 코인빌리기 권한 필요).
- 검증 수치와 사용법: Manual/strategy-v15-ml.md
