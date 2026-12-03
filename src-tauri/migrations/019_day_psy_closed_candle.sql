-- day_psy 참조 기준 변경: "KST 전일" → "마감된 최근 일봉" (indicators::day_psy_ref_date).
-- 기존 값은 KST 00~09시 봉이 형성 중 일봉(미래 정보)을 참조하므로 1회 초기화하고,
-- refresh_day_psy(market_updater 첫 sync)가 새 기준으로 재계산한다.
--
-- 1회성 보장: 모든 마이그레이션은 부팅마다 execute_batch로 재실행된다. 두 번째부터는
-- 아래 CREATE TABLE이 "already exists"로 실패 → batch가 중단돼 UPDATE는 실행되지 않고,
-- 로더가 그 에러를 무시한다.
CREATE TABLE _migration_019_day_psy_reset (done INTEGER);
UPDATE market_data SET day_psy = NULL WHERE timeframe = 'hour';
