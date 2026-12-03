-- 023_real_short.sql
-- V15-ML 실거래 숏(Upbit 코인빌리기). 세션이 만든 대여 한 건이 한 행이다.
-- 대여의 유무·수량·LTV는 매 사이클 Upbit에서 읽고, 여기에는 "이 대여가 이 세션의 것"이라는 사실과
-- 매도·되사기 진행분만 남긴다(앱이 중간에 재시작돼도 이어가기 위해).
--
-- CREATE를 ALTER보다 먼저 둔다: 러너가 매 부팅 전체 SQL을 다시 돌리고, 두 번째부터는 ALTER가
-- "duplicate column"으로 배치를 끊는다.
CREATE TABLE IF NOT EXISTS lending_positions (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id        INTEGER NOT NULL REFERENCES live_sessions(id) ON DELETE CASCADE,
    borrow_identifier TEXT NOT NULL UNIQUE,   -- 빌리기 요청 식별자 (보내기 전에 기록)
    lending_uuid      TEXT,                   -- 요청이 done이 되면 채워진다
    currency          TEXT NOT NULL,
    borrowed_volume   REAL NOT NULL DEFAULT 0,
    collateral_krw    REAL NOT NULL,
    sold_volume       REAL NOT NULL DEFAULT 0,
    sold_krw          REAL NOT NULL DEFAULT 0, -- 매도 대금 (평균가 = sold_krw / sold_volume)
    bought_volume     REAL NOT NULL DEFAULT 0,
    bought_krw        REAL NOT NULL DEFAULT 0,
    state             TEXT NOT NULL DEFAULT 'requested', -- requested / open / closed / failed
    fee_krw           REAL,                   -- 이용수수료 (담보에서 원화로 차감된 금액)
    last_ltv          REAL,                   -- 마지막 사이클에 본 LTV (화면 표시용)
    opened_at         TEXT NOT NULL,
    expire_at         TEXT,
    closed_at         TEXT
);
CREATE INDEX IF NOT EXISTS idx_lending_positions_session ON lending_positions(session_id, state);

-- 세션별 "실거래 숏 허용" 스위치(기본 꺼짐)와 숏 금액 상한(NULL = 상한 없음).
ALTER TABLE live_sessions ADD COLUMN real_short INTEGER NOT NULL DEFAULT 0;
ALTER TABLE live_sessions ADD COLUMN max_short_krw REAL;
