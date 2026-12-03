# 전략 버전 공정 비교 및 최적 버전 선정 (워크포워드)

## TL;DR
- **Quick Summary**: 전략 버전(V3~V7)을 비교할 공정한 방법이 없었다. 테스트 실행 환경을 복구하고, 워크포워드 하니스를 만들고, V5 본체를 부품별 옵션으로 일반화해 V5.1·V6 부품과 신규 부품(국면 RSI·ATR 청산)을 분리 실험했다. 결론은 **기존 V5가 최적**이라 V8은 만들지 않았다.
- **Deliverables**: `build.rs` 테스트 manifest 링크, `tests/walkforward_benchmark.rs`, `tests/strategy_fingerprint.rs`, `V5Opts`/`EnhancedAdaptiveVariant`, UI 추천 해·OOS 겹침 경고, V3.1/V7 `[실험적]` 표시, 매뉴얼
- **Estimated Effort**: 1일 (벤치마크 계산 약 2.5시간)

## 체크리스트
### Phase 0 — 검증 인프라
- [x] `cargo test` STATUS_ENTRYPOINT_NOT_FOUND 수정. 원인은 GNU 툴체인에서 tauri 리소스(manifest)가 bin에만 링크되던 것 → 테스트 타깃 + lib 단위 테스트에도 링크
- [x] OOS/Holdout 구간이 학습 구간과 겹치면 UI 경고
### Phase 1 — 워크포워드 하니스
- [x] 12개월 학습 → 3개월 테스트, 23 fold(2021-01 ~ 2026-10), 반복·선택 규칙·슬리피지 설정
- [x] 보고서: OOS 누적·월환산·fold Sharpe·짝비교 t값·fold별 표
### Phase 2 — V8 후보
- [x] `V5Opts`(relative / fix_urgent_set_volume / early_exits / atr_exits / regime_period)로 V5 본체 일반화. 지문 테스트로 기존 5개 전략 출력이 동일함을 확인
- [x] 후보 13종 + 선택 규칙 3종 측정 → V5를 이긴 후보 없음 → **V8 미등록**
### Phase 3 — 정리
- [x] V3.1(t = −2.45), V7(학습 구간 최고 22%)을 `[실험적]`으로 표시
- [x] 최적화 화면 `★ 추천` = p25 규칙
- [x] 매뉴얼: walkforward-benchmark.md(신규), V5·V5.1·optimization-holdout 갱신

## 의존성
Phase 0(테스트 실행) → Phase 1(하니스) → Phase 2(측정) → Phase 3(정리)

## 원본 보고서
[walkforward_20261026/](walkforward_20261026/) — 1_versions, 2_ablation, 3_top5_8reps_p25, 4_select_robust, 5_select_return

## 남은 과제 (미진행)
- 최적화 1회의 결과 분산이 매우 크다(같은 설정의 3회 반복 묶음이 +388%와 −0.1%로 갈림). 여러 해를 함께 운용하는 앙상블이나 다중 실행 합의로 분산을 줄이는 방법을 검토할 것
- 테스트 픽스처가 오래돼 기존 테스트 25건이 실패한다. 마이그레이션 015·018을 빠뜨린 `setup_db` 계열과, 머신 프록시 환경변수를 읽는 upbit 프록시 테스트다. 제품 코드 문제는 아니다
