-- 018_trade_account.sql
-- 거래 기록에 계정을 스냅샷으로 고정. live_trades는 지금까지 session_id만 갖고
-- 있어서 히스토리가 전 계정 합산으로만 보였다.
--
-- 세션의 upbit_account_id는 재승격(set_session_mode_real) 때마다 덮어써지므로,
-- JOIN으로 계정을 유도하면 과거 거래가 새 계정으로 소급 귀속된다. 거래 시점의
-- 계정을 여기에 박아 두는 것이 유일하게 안전한 방법.

-- ALTER ADD COLUMN은 idempotent가 아니므로 schema.rs에서 "duplicate column" swallow.
ALTER TABLE live_trades
    ADD COLUMN upbit_account_id INTEGER REFERENCES upbit_accounts(id);

-- 기존 행 백필. 러너가 매 부팅 전체 SQL을 재실행하므로 IS NULL 조건으로
-- 재실행 무해성 확보 (009 best_return 백필과 동일 패턴).
UPDATE live_trades
SET upbit_account_id = (
    SELECT ls.upbit_account_id FROM live_sessions ls WHERE ls.id = live_trades.session_id
)
WHERE upbit_account_id IS NULL;

CREATE INDEX IF NOT EXISTS idx_live_trades_account ON live_trades(upbit_account_id, ts);
