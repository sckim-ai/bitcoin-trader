# Market Data 동기화

Upbit에서 BTC/ETH 캔들 데이터를 받아 SQLite에 저장. hour/day/week 3종.

## 자동 동작

### 시작 시 + 60초 주기 백그라운드 업데이트
앱 구동 직후 `services/market_updater::run_loop`이 별도 스레드에서 시작.
- 대상: `KRW-BTC`, `KRW-ETH` × `hour`/`day`/`week` (총 6쌍)
- 한 사이클 끝나면 60초 sleep 후 반복
- 별도 SQLite 연결 사용 (Tauri 메인 스테이트와 분리)

### sync_market 동작
각 (market, timeframe)에 대해 두 단계로 진행:
1. **Forward sync**: Upbit에서 최신 200개 fetch → `INSERT OR IGNORE`
2. **Back-fill**: DB의 `MIN(timestamp)`이 `2020-01-01T00:00:00`보다 늦으면 그 시점부터 거꾸로 페이지네이션해서 채움

→ 부분만 받아진 경우(예: 200개만 있던 BTC/hour)도 다음 사이클에 자동 복구.

## 수동 트리거

### LiveTrading 페이지 — Refresh 버튼
`auto_update_all_markets` 호출. 6쌍 모두 `sync_market` 실행.

### DataLoad 페이지 — 마켓/타임프레임 변경
`marketDataStore.loadCandles`이 캔들 조회 후 비어있으면 `update_market_data` 호출.

## 차트 높이 (창 사이즈 추종)

DataLoad 페이지 차트는 viewport 사이즈에 따라 자동으로 fill됨:
- 페이지 wrapper: `flex flex-col gap-6 h-full` — 헤더와 summary cards row는 `shrink-0`, chart Card는 `flex-1 min-h-0`. `min-h-0`이 핵심 — flex item의 기본 `min-height: auto`가 콘텐츠 기반이라 이 트릭 없이는 자식의 명시 높이가 fold되지 않음.
- CandlestickChart 컨테이너 div: `w-full h-full` — 부모 카드의 content-box를 100% 채움.
- 차트 사이즈 동기화: 기존 `window.resize` 이벤트 대신 `ResizeObserver`로 컨테이너의 width/height 변화 모두 lightweight-charts에 전파. 부모 flex 변화, 사이드바 폭 변동, 다른 패널 mount/unmount 등도 자동 추종.

## 차트 X축 라벨

`CandlestickChart`는 `timeframe` prop을 받아 lightweight-charts 옵션을 분기:
- `hour`: `timeVisible=true`, x축 `MM-DD HH:00`, crosshair `YYYY-MM-DD HH:00`
- `day`/`week`: `timeVisible=false`, x축/crosshair 모두 `YYYY-MM-DD`

## 데이터 조회 범위 (기간 기반)

`get_candles`는 `limit?`, `since?`, `until?` 세 옵셔널을 받음. 백엔드는 `csv_import::load_candles_range`로 위임 — `WHERE timestamp >= since AND timestamp <= until ORDER BY timestamp ASC`. `since`/`until`은 사전적 비교(lexical)라 `YYYY-MM-DD` 형식만으로도 ISO-8601 timestamp prefix와 정확히 매칭됨.

- DataLoad 페이지: **"Since" date input** — 기본값은 오늘 - 1년. 사용자가 시작일을 임의로 변경 가능. 끝 시점은 항상 현재(미래 row가 DB에 없어 자연스럽게 cap됨).
- 시뮬레이션/최적화 호출자는 셋 다 `None`/`undefined`로 호출해 전체 데이터 사용.
- HTTP `/api/market/candles?since=...&until=...&limit=...`도 동일하게 지원.

## Live Price (캔들 완성 전 실시간 표시)

DataLoad 페이지에서 2초 간격으로 `get_current_price(KRW-{market})` 폴링 → `livePrice` state.
`CandlestickChart`는 `livePrice` prop을 받아 마지막 봉을 `series.update()`로 업데이트:
- close = livePrice
- high = max(기존 high, livePrice)
- low = min(기존 low, livePrice)

**중요:** `get_current_price`는 ticker 엔드포인트(인증 불필요)를 호출하지만, 기존엔 `create_client()`가 `UPBIT_ACCESS_KEY` 미설정 시 Err 반환해서 폴링이 조용히 실패했음. → `create_public_client()`로 분리해서 키 없이도 동작.

새 봉 생성은 백그라운드 업데이터(60초 주기)에 맡김. 30초 주기로 `refreshCandles`가 DB 재조회 → 백그라운드 UPSERT 결과(아래)를 차트에 반영.

`fittedRef`로 첫 로드만 `fitContent()` → 백그라운드 갱신 시 차트 스크롤 점프 방지.

## In-progress 캔들 갱신 (UPSERT)

Upbit는 진행 중인 봉(현재 시간)도 부분 OHLCV로 반환. 기존 `INSERT OR IGNORE`는 같은 timestamp가 이미 있으면 새 값을 무시 → **방금 닫힌 봉도 부분 데이터로 고정**되는 버그.

→ `INSERT ... ON CONFLICT(market, timeframe, timestamp) DO UPDATE SET open/high/low/close/volume = excluded.*`로 변경. 닫힌 캔들은 값이 동일해서 사실상 no-op, in-progress 봉만 매 fetch마다 갱신.

## 일봉 PSY(`day_psy`) 기준 — 마감된 일봉만 사용

시간봉의 `psy_day`는 **그 봉 시작 시점에 이미 마감된 가장 최근 일봉**의 PSY(period 10)다
(`indicators::day_psy_ref_date` = 봉의 UTC 날짜 − 1일).

- Upbit 일봉은 **KST 09:00(= 00:00Z)** 에 시작·마감한다. 예: 09-28 일봉 = 09-28 09:00 ~ 09-29 09:00 KST.
- 따라서 KST 00:00~08:59 봉은 **전전날** 일봉을, 09:00 이후 봉은 전날 일봉을 참조한다.
- `refresh_day_psy`는 DB상 **마지막 일봉을 참조하지 않는다**(형성 중이거나 앱 종료로 갱신이 멈춘 값일 수 있음). 다음 일봉이 저장돼 마감이 확인된 뒤 채운다. `day_psy`는 write-once라 미확정 값이 한 번 기록되면 영구히 남기 때문.

**2026-09-29 이전 동작(버그)**: "KST 전날 일봉"을 참조해 KST 00~09시 봉 9개가 **형성 중인 일봉**을 봤다.
- 백테스트: 그날 09시에 마감된 일봉 = 최대 9시간 **미래 정보** → 성과 과대평가.
- 라이브: 봉이 저장된 순간의 미완성 일봉 값이 기록돼 하루 안에서 값이 제각각이었고, 새 봉이 들어올 때마다 그날 전체 봉의 값이 바뀌어 **과거 매수 신호가 생겼다 사라지는 리페인트** 발생. 실제 사례: Short_200%(paper)에서 05시 "매수 체결" → 08시 "매도 체결" 알림이 왔지만 해당 거래는 기록에 남지 않음.
- 마이그레이션 `019_day_psy_closed_candle.sql`이 기존 hour 봉 `day_psy`를 1회 초기화하고, 첫 sync에서 새 기준으로 재계산된다. **이 변경 이전에 만든 프리셋/최적화 결과는 미래 정보가 포함된 수치**이므로 재검증이 필요하다.

**확인 쿼리**: 날짜(UTC)별로 `day_psy` 값이 1개여야 정상.
```sql
SELECT date(timestamp), COUNT(DISTINCT day_psy) FROM market_data
WHERE market='ETH' AND timeframe='hour' GROUP BY 1 HAVING COUNT(DISTINCT day_psy) > 1;
```

참고: 일봉 PSY가 우연히 정확히 0.0이면 warmup과 같은 규칙으로 NULL(→ 그날 psy_day 조건 불충족)이 된다(예: ETH 2026-08-19).

## 트러블슈팅

### 특정 마켓의 데이터가 부분만 있을 때
백그라운드 업데이터가 한 사이클(최대 1분 + Upbit 페이지네이션 시간)이면 자동 백필. 즉시 채우려면 LiveTrading 페이지의 Refresh 버튼.

### Upbit 레이트 리밋
요청 사이 150~200ms sleep. 한 사이클이 90초 가량 걸릴 수 있음.

### DB 위치
`%LOCALAPPDATA%/bitcoin-trader/bitcoin_trader.db` (프로젝트 밖 — Tauri file watcher 무한루프 방지)
