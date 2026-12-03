# Trading History (실거래 히스토리)

`/history` 페이지 — 실제 체결된 거래(`is_real = 1`)만 모아 보는 화면. Paper 세션 거래는 여기 나타나지 않는다.

관련 문서: [upbit-accounts.md](./upbit-accounts.md), [auto-trading.md](./auto-trading.md)

---

## 필터

| 필터 | 설명 |
|------|------|
| **Account** | Upbit 계정별 조회. `All` / 각 계정 / `(미지정)` |
| **Session** | 세션별 조회. 계정을 고르면 그 계정 소속 세션만 목록에 나온다 |
| **Since / Until** | UTC 일자 기준 범위. Since 기본값은 90일 전, Until 비우면 무제한 |

계정을 바꿀 때 선택 중이던 세션이 그 계정 소속이 아니면 Session 필터는 자동으로 `All`로 풀린다. 두 필터는 AND로 결합되므로, 그대로 두면 결과가 항상 0건이 되기 때문이다.

**`(미지정)`** 은 계정 없이 real 모드로 전환된 구버전 세션의 거래를 의미한다. 정상 운용에서는 0건이다.

KPI 5종(Realized P/L, Sells, Profit days, Loss days, Total fee), 일별 P/L 차트, 트레이드 테이블은 모두 위 필터 결과 기준으로 계산된다.

## CSV 내보내기

현재 필터 그대로 CSV를 생성한다. UTF-8 BOM이 붙어 한국어 Excel에서 그대로 열린다.

```
id,account,session_id,ts,side,signal,price,volume,fee,pnl,pnl_pct
```

`account`는 계정 라벨(따옴표로 감싸짐). 계정 미지정 거래는 빈 값이다.

---

## 계정 귀속 규칙 (중요)

거래의 계정은 **기록 시점에 스냅샷으로 고정**된다 (`live_trades.upbit_account_id`, 마이그레이션 018).

세션의 `upbit_account_id`는 real 승격(`set_session_mode_real`) 때마다 덮어써진다. 만약 히스토리가 세션을 JOIN해서 계정을 유도했다면, 세션 #3을 계정A에서 돌리다 멈추고 계정B로 재승격하는 순간 **계정A 시절의 과거 거래까지 계정B 소유로 소급 변경**된다. 스냅샷 방식은 이 문제를 원천 차단한다.

- 018 적용 시점의 기존 거래는 **세션의 당시 계정으로 일괄 백필**된다. 그 이전에 계정 간 재승격이 있었다면 그 구간은 정확하지 않을 수 있다 (재승격 이력이 DB에 남지 않기 때문).
- 018 이후 기록된 거래는 항상 정확하다.
- 계정을 삭제하면 거래 행은 남고 화면에 `#id (deleted)`로 표시된다.

## 관련 코드

| 위치 | 역할 |
|------|------|
| `src-tauri/migrations/018_trade_account.sql` | 컬럼 추가 + 백필 + 인덱스 |
| `src-tauri/src/db/live_repo.rs` — `insert_trade` | INSERT 서브쿼리로 계정 스냅샷 |
| `src-tauri/src/commands/history.rs` | `list_real_trades` / `real_pnl_summary` / `export_real_trades_csv` |
| `src/pages/HistoryPage.tsx` | 필터 UI, KPI, 차트, 테이블 |

히스토리 조회는 **데스크톱 전용**이다 (PWA/HTTP 경로 미구현 — `src/lib/api.ts`에서 예외를 던진다).
