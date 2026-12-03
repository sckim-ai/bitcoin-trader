# 히스토리 계정별 구분 (History Account Scoping)

## TL;DR

**Quick Summary**
`live_trades`에 계정 정보가 없어 Trading History 페이지가 모든 Upbit 계정의 실거래를 합산해서 보여준다. 거래 기록 시점의 `upbit_account_id`를 스냅샷으로 저장하고, 백엔드 쿼리·프론트 필터에 계정 축을 추가한다.

**Deliverables**
- `migrations/018_trade_account.sql` — `live_trades.upbit_account_id` 컬럼 + 백필 + 인덱스
- `insert_trade` INSERT 서브쿼리로 기록 시점 계정 스냅샷 (호출부 15곳 무수정)
- `HistoryFilter.account_id` + 3개 히스토리 쿼리 필터링, CSV에 계정 컬럼
- HistoryPage Account 셀렉터(세션 셀렉터 연동) + 테이블 Account 컬럼
- `Manual/trading-history.md`

**Estimated Effort** — 6 파일 수정 + 2 파일 신규

---

## 배경: 무엇이 문제인가

| 계층 | 계정 구분 |
|------|-----------|
| `upbit_accounts` (014) | 계정 1급 엔티티 |
| `live_sessions.upbit_account_id` | 세션↔계정 연결 ✅ |
| `live_trades` (006) | **없음** — `session_id`만 ❌ |
| `commands/history.rs` | 필터 없음 — `WHERE is_real = 1`만 |
| `HistoryPage.tsx` | Since/Until/Session만, 계정 셀렉터 없음 |

결과적으로 KPI 5종·일별 P/L 차트·트레이드 테이블·CSV 전부 **전 계정 합산**이다.

### 왜 JOIN으로 유도하면 안 되는가

`live_repo::set_session_mode_real`은 `live_sessions.upbit_account_id`를 **덮어쓴다**. 세션 #3이 계정A에서 real로 돌다가 stop → 계정B로 재승격되면, JOIN 방식에서는 계정A 시절 과거 거래까지 계정B 소유로 **소급 변경**된다. 014의 `idx_session_account_running_real` 유니크 인덱스는 *동시점* 제약일 뿐 *시간축* 제약이 아니다.

→ 거래 시점의 계정을 `live_trades`에 스냅샷으로 박아야 한다.

---

## 설계

### 핵심: INSERT 서브쿼리 스냅샷

`insert_trade`는 이미 위치 인자 11개이고 호출부가 프로덕션 7곳 + 테스트 8곳이다. 12번째 인자를 추가하는 대신 INSERT문 안에서 세션의 계정을 조회한다.

```sql
INSERT INTO live_trades (session_id, ..., upbit_account_id)
VALUES (?1, ..., (SELECT upbit_account_id FROM live_sessions WHERE id = ?1))
```

시그니처·호출부 수정 0, 기록 시점 계정 고정.

### 마이그레이션 idempotency

`db/schema.rs`의 러너는 `schema_migrations` 테이블 없이 **매 부팅마다 전체 SQL 재실행** 후 `"duplicate column"` / `"already exists"` 에러만 삼킨다. 018의 백필 `UPDATE`도 매 부팅 실행되므로 `WHERE upbit_account_id IS NULL` 조건으로 재실행 무해성을 확보한다 (009의 `best_return` 백필과 동일 패턴).

### 백필 정책

기존 행은 세션의 현재 계정으로 백필한다. 계정 없이 real로 전환된 세션의 거래는 NULL로 남고 UI에서 "(미지정)"으로 표시한다.

### 계정 라벨 조회

`LiveTrade`에는 `upbit_account_id`만 추가하고, 라벨은 프론트가 `listUpbitAccounts()` 결과로 Map을 만들어 매핑한다 (HistoryPage의 기존 `sessionLabel` 패턴 재사용). CSV만 백엔드 생성물이므로 export 함수에서 `upbit_accounts` id→label을 한 번 조회해 붙인다.

### 범위 제외

- **`user_id` 스코프** — `commands/live_trading.rs`의 `list_sessions(&conn, 1)`이 보여주듯 데스크톱은 단일 유저. YAGNI
- **세션 재승격 이력 테이블** — 스냅샷만으로 향후 무결성 확보됨

---

## 작업 체크리스트

- [x] 1. `src-tauri/migrations/018_trade_account.sql` 신규 — ADD COLUMN + 백필 UPDATE + 인덱스
- [x] 2. `src-tauri/src/db/schema.rs` — `schema_v18` 블록 추가 (기존 패턴)
- [x] 3. `src-tauri/src/models/live.rs` — `LiveTrade.upbit_account_id: Option<i64>`
- [x] 4. `src-tauri/src/db/live_repo.rs` — `insert_trade` INSERT 서브쿼리, `list_trades` SELECT 컬럼
- [x] 5. `src-tauri/src/commands/history.rs` — `HistoryFilter.account_id` + `UNASSIGNED_ACCOUNT` 센티널, 2개 쿼리 필터, CSV account 컬럼(라벨 조회 + RFC4180 이스케이프)
- [x] 6. `src/lib/api.ts` + `src/types/index.ts` — 타입 동기화 (`LiveTrade`도 함께, 테스트 픽스처 1건 수정)
- [x] 7. `src/pages/HistoryPage.tsx` — Account 셀렉터 + 세션 연동 + 테이블 컬럼
- [x] 8. `Manual/trading-history.md` 신규 (`Manual/upbit-accounts.md` 상호 참조)
- [x] 9. 검증 — `cargo build --features tauri-app` exit 0, `npm run vite:build` exit 0

**Critical Path**: 1 → 2 → 3 → 4 → 5 → 6 → 7 (스키마가 모든 상위 계층의 선행 조건)
