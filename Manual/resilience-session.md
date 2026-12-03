# 화면 복구 & 세션 유지 (Resilience)

운영 중 "페이지가 갑자기 날아감(백지화)"과 "장시간 유휴 후 먹통" 두 증상을 막기 위한 3중 방어.

## 1. 전역 에러 경계 — 백지화 방지
- 파일: [src/components/ErrorBoundary.tsx](../src/components/ErrorBoundary.tsx), [src/main.tsx](../src/main.tsx)
- **문제**: React 18 `createRoot`는 렌더 중 예외가 하나라도 던져지면 루트 트리 전체를 언마운트 → `#root`가 비어 화면이 하얗게 날아감. 라이브 tick/이벤트 구독이 사용자 조작과 무관하게 계속 상태를 갱신하므로, 유휴 중에도 비정상 데이터가 방아쇠가 될 수 있음.
- **동작**: `<App/>`을 `ErrorBoundary`로 감쌈. 예외 발생 시 백지 대신 복구 UI("다시 시도" = 경계 리셋, "새로고침" = 리로드)를 표시.
- **원인 추적**: 예외 발생 시 스택을 콘솔과 `localStorage["last_render_error"]`에 저장. 백지/복구 후에도 DevTools에서 `JSON.parse(localStorage.last_render_error)`로 어느 컴포넌트가 throw했는지 확인 가능.

## 2. 전역 401 처리 — 만료 후 자연 복귀 (PWA/HTTP)
- 파일: [src/lib/api.ts](../src/lib/api.ts) `handleAuthFailure`
- **문제**: 세션 만료 후에도 프론트 `user`는 localStorage에 남아 화면은 살아있어 보이지만 모든 API가 401로 실패.
- **동작**: `httpGet`/`httpPost`에서 **토큰을 가진 요청**이 401을 받으면 인증 정보를 정리하고 리로드 → 로그인 화면으로 복귀. 로그인 요청(토큰 없음)은 제외해 "잘못된 자격증명" 에러가 정상 표시됨. 동시 요청이 함께 401을 받아도 리로드는 1회만.

## 3. 세션 슬라이딩 갱신 — 활동 기준 만료 (백엔드)
- 파일: [src-tauri/src/auth/session.rs](../src-tauri/src/auth/session.rs) `validate_session`
- **문제(기존)**: 세션 만료가 **로그인 시점 기준 24h 고정** — 활발히 쓰는 사용자도 24h 후 강제 만료.
- **동작(변경)**: 검증 성공 시 남은 수명이 **12h 미만**이면 만료를 `now+24h`로 연장. 결과: 활동 중인 세션은 죽지 않고, **진짜 24h 유휴일 때만** 만료. 12h 임계값 덕분에 UPDATE는 요청당이 아니라 최대 12h당 1회.
- 데스크톱(Tauri IPC)은 세션 미들웨어를 거치지 않으므로 이 항목은 주로 PWA(HTTP) 경로에 적용됨.

## 조정 포인트
- 유휴 만료 시간: `session.rs`의 `Duration::hours(24)`(생성/연장), `Duration::hours(12)`(갱신 임계값).
- 두 값의 관계: 임계값 < 만료시간 이어야 슬라이딩이 동작.
