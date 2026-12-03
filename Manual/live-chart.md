# 라이브 차트 (Live Chart)

## 개요
Live Trading 페이지 상단의 KRW-ETH 캔들차트와 신호 스트립차트입니다. 여러 페이퍼/실거래 세션의 매매 마커를 한 화면에서 동시에 비교할 수 있습니다.

## 화면 구성

### 1. 날짜 범위 선택
- 헤더 우측 `From` 날짜 입력 — 차트가 이 시점부터 현재까지 표시
- 기본값: 최근 3개월
- `From`을 직접 바꾸면 차트가 새 창에 맞춰집니다(fit). 한 화면에 들어가는 봉 수에는 한계가 있어(봉 간격 최소 0.5px, 넓은 화면에서 약 4 ~ 5개월) 그보다 긴 창은 최근 구간부터 보이고, 나머지는 왼쪽으로 끌어서 봅니다.
- 라이브 tick으로 마지막 봉만 갱신될 때는 fit이 일어나지 않아 사용자가 잡은 줌/팬이 보존됨

#### 왼쪽 자동 확장 (2026-12-01)
차트를 오른쪽으로 끌거나 줌아웃해서 **첫 봉 왼쪽의 빈 곳이 보이면 과거 구간이 자동으로 채워집니다.** `From`을 손으로 고칠 필요가 없습니다.
- 빈 곳이 5봉 넘게 보이면 `From`이 창 길이만큼 뒤로 밀립니다(2배씩: 3 → 6 → 12개월 …, 한 번에 최소 30일). 헤더의 `From`도 같이 바뀌어 지금 어디까지 불러왔는지 보여 줍니다.
- 확장 중에는 보던 화면 위치가 그대로 유지됩니다(맞춤 없음). 불러온 뒤에도 빈 곳이 남으면(많이 줌아웃한 상태) 찰 때까지 이어서 불러옵니다.
- DB의 첫 봉(ETH 시간봉 2019-12-28)에 닿으면 더 불러오지 않습니다.
- 다시 좁히려면 `From`을 직접 최근 날짜로 바꾸면 됩니다.

**조회 방식**: 앱은 `From` ~ 현재 구간만 읽습니다(`get_market_data`의 `since`). 이전에는 화면에 3개월만 보여도 전체 이력(약 6만 봉 × 지표 20개)을 마운트 때와 매시 정각마다 통째로 받았습니다. 지금은 조회량·메모리·차트 시리즈 크기가 모두 보고 있는 구간에 비례합니다.
- 창이 바뀌면 그 창을 통째로 다시 읽습니다(조각을 이어 붙이지 않음). 지표가 한 번에 계산되어 이음매가 없습니다.
- SMA60·볼린저가 첫 봉부터 그려지도록 `From`보다 5일 앞서 읽고, 화면에는 `From` 이후만 내보냅니다.
- 매시 갱신(`session:update`)은 Upbit에서 최신 봉을 받은 뒤 같은 창만 다시 읽습니다. 창 변경(자동 확장, `From` 수정)은 DB만 읽고 Upbit를 부르지 않습니다.

### 2. 세션 표시 토글바 (칩)
차트 카드 상단에 가로로 나열된 색 칩 버튼들:
- **세션별 칩**: 색 사각형 + 세션 라벨. 각 세션은 10색 팔레트(주황/노랑/라일락/갈색/진보라/마젠타/진주황/골드/회색/진회색)에서 고정 색 부여
- 캔들 상승봉(초록), 매도-수익(파랑), 매도-손실(빨강) 색은 의미 색으로 점유되어 세션 팔레트에서 제외됨 — 어느 행이 어느 의미인지 헷갈리지 않음
- **클릭 → 토글**: 보임/숨김 전환 (숨김 시 칩이 흐려짐)
- **All / None 버튼**: 모든 세션 일괄 표시/숨김

### 3. Signal session 드롭다운
신호 스트립차트(캔들 하단 색띠)에 그려질 단일 세션을 선택. **현재 보이는(visible) 세션만** 옵션으로 표시됨. 보이는 세션이 없거나 현재 선택이 숨김 처리되면 자동으로 첫 보이는 세션으로 폴백.

### 4. 캔들차트 마커
- **매수**: 봉 아래 위쪽 화살표 (▲), 세션 고유 색, 라벨 = 세션명
- **매도**: 봉 위 아래쪽 화살표 (▽), 위→아래 두 줄 표시
  - 위쪽: 세션명 (세션 고유 색)
  - 아래쪽: 수익률 + 화살표 — 수익=파랑(`+1.93%`) / 손실=빨강(`−0.47%`)
  - 화살표 색은 수익률 마커의 색과 동일 → 한눈에 수익/손실 판독 가능
- 실거래 마커는 라벨에 `(R)` 표시 + 크기 2배
- 숏 거래(V15-ML)는 라벨 뒤에 "숏"(진입) / "숏청산"이 붙고, **롱 거래와 반대쪽**에 찍힙니다: 숏 진입은 봉 아래(↓), 숏청산은 봉 위(↑ + 수익률). 롱 ↔ 숏 전환은 인접한 두 봉에 연달아 찍히는데(매도 → 숏, 숏청산 → 매수), 같은 쪽에 두면 글자가 겹치기 때문입니다. 화살표 방향은 주문 방향(매도 ↓, 매수 ↑) 그대로입니다.
- 숏청산 마커의 수익률은 **빌려 판 금액 대비**((진입가 − 청산가) / 진입가 − 이용수수료)입니다. 페이퍼 숏청산에는 자금 대비 값을 괄호로 함께 적습니다: `+28.74% (자금 +14.37%)`. 자금 대비 = 수익률 × 숏 규모(`v15_short_size`, 기본 0.5)이고, Sessions 테이블의 Live와 같은 기준입니다(Live는 여기서 왕복 매매 수수료를 더 뺍니다). 실거래 숏청산에는 붙지 않습니다(빌린 금액이 진입 시점 KRW 잔고 기준이고 그 잔고가 거래 행에 없음). 2026-12-03 추가.

### 5. 신호 스트립차트
캔들차트 바닥의 색띠 — 선택된 세션의 봉별 신호 상태:
- 회색 = ready, 연두 = buy ready, 진한 초록 = buy
- 노랑 = hold, 주황 = sell ready, 빨강 = sell
- 숏(V15-ML, 숏을 켠 프리셋): 자홍 = short(숏 진입), 파랑 = short hold(숏 유지), 청록 = cover(숏 청산). 2026-11-28: 숏 유지에 범례가 없고 색이 Cover와 비슷해 구분되지 않던 것을 고쳤습니다.

### 5-1. V15 신호 띠와 기준 (V15-ML 세션만)
Signal session 드롭다운에서 V15-ML 세션을 고르면 차트 위에 한 줄, 캔들과 거래량 사이에 띠 하나가 더 나옵니다. 매수·매도(숏 진입·청산)의 기준이 되는 값과 그 값이 기준을 넘었는지를 보는 용도입니다.

- **위 한 줄**: `V15 신호  롱 0.0 [청산 기준 미만] 진입 ≥ 0.4 · 청산 < 0.2   숏 1.0 [진입 기준 이상] 진입 ≥ 0.2`
  - 숫자는 최신 신호 값(0 ~ 1, 선택된 설정 5개 중 몇 개가 그 방향인지)입니다. 매시 :02에 갱신됩니다.
  - 배지는 기준 대비 위치입니다: **진입 기준 이상**(미보유면 진입) / **유지 구간**(이미 보유 중이면 유지, 미보유면 진입 안 함) / **청산 기준 미만**(보유 중이면 청산).
  - 기준은 그 세션 프리셋의 `v15_in` · `v15_out` · `v15_short_in` · `v15_short_out`이고, **엔진이 실제로 쓰는 값**으로 보여 줍니다. 청산 기준을 진입 기준보다 높게 넣었으면 진입 기준과 같은 값으로 표시됩니다("청산 기준도 같음").
  - 프리셋에서 숏을 껐으면 "숏 꺼짐"으로 나오고 숏 막대는 그리지 않습니다.
- **띠**: 봉마다 롱 신호는 위로(초록), 숏 신호는 아래로(자홍) 뻗는 막대입니다. 실선이 진입 기준, 점선이 청산 기준입니다.
  - 막대가 진하면 진입 기준 이상, 중간이면 유지 구간, 흐리면 청산 기준 미만입니다.
  - 초록 막대가 실선을 넘은 봉에서 매수, 점선 아래로 내려간 봉에서 매도가 나옵니다. 숏도 같은 방식입니다. 롱 ↔ 숏은 한 봉 쉬고 바뀝니다.
- 다른 전략 세션을 고르면 띠와 줄은 사라지고 캔들 영역이 원래 크기로 돌아갑니다.

### 6. 인디케이터 토글
좌측 상단 ToggleChip — SMA / BB / Volume 표시 ON/OFF.

## 세션 추가/제거

### Sessions 테이블
화면 하단 "Live Trading — Paper Sessions" 카드:
- **Show 컬럼 체크박스**: 칩 토글바와 동일한 효과. 어느 쪽에서 토글하든 양쪽에 즉시 반영됨
- 색 사각형은 칩과 같은 색으로 표시되어 어느 행이 어느 마커/스트립인지 식별 가능
- **Live 컬럼**: Start 시점 이후 청산된 거래의 자금 대비 누적 수익률. 숏은 숏 규모만큼만 반영합니다. 예: 숏 규모 0.5에서 숏청산 +28.74% → Live +14.32%(= 0.5 × (28.74% − 왕복 수수료 0.1%)). 차트 마커의 수익률(포지션 대비)과 값이 다른 이유입니다.

### 새 세션 만들기
"New Session" 버튼 → 프리셋 + 라벨 + 초기자본 입력. 생성 즉시 토글바와 테이블에 자동 추가되며 **기본값 visible**.

### 세션 삭제
세션을 지우면 hiddenSessionIds 배열에서도 자동 정리되어 stale ID가 누적되지 않습니다.

## 내부 동작 상세

### 색 안정성
색은 정렬된 `sessionIds` 배열의 인덱스로 결정됩니다. 토글로 일부를 숨겨도 팔레트 계산 입력은 **전체 세션 ID 리스트**를 그대로 사용하므로 색이 재배치되지 않습니다.

### 가시성 상태 저장 위치
- `useLiveTradingStore`의 `hiddenSessionIds: number[]`
- 페이지 재진입 시 유지되며, localStorage 영속화는 하지 않음 (브라우저 새로고침 시 모두 visible로 리셋)

### 신호 스트립이 단일 세션인 이유
스트립은 봉 단위 단일 색을 칠하는 히스토그램입니다. 여러 세션의 신호를 한 줄에 겹치면 색이 섞여 판독 불가능해집니다. 멀티 세션은 캔들차트 마커로 표현하고, 정밀한 봉별 신호는 **한 세션씩** 비교하는 워크플로를 권장합니다.

### 데이터 갱신 흐름 (single-writer)
시뮬레이션 사이클 실행은 **hourly scheduler 단일 경로**로만 일어납니다.
- Scheduler가 매시 정각 cycle 실행 → DB에 trades + signal_log 갱신 → `session:update` 이벤트 emit
- Frontend는 이벤트를 받으면 read-only로 `getSessionSignalLog` + `loadAllSessionTrades` 만 호출 (cycle 재실행 없음)
- 마운트 시점이 hour 경계에 맞지 않는 신규 세션은 첫 사이클까지 빈 차트를 보일 수 있음 — 다음 정각에 자동 채워짐

### Live log 패널
화면 하단 collapse 카드 — REAL cycle 진행 상황을 실시간 스트림으로 표시.
- backend의 `live_log!` 매크로가 stderr + 파일(`%LOCALAPPDATA%/bitcoin-trader/logs/live_<YYYY-MM-DD>.log`) + UI broadcast 채널 셋 다에 같은 라인을 보냄
- 모든 라인에 동일한 `HH:MM:SS.mmm KST` prefix
- prefix별 색: `[real BUY]`=초록 / `[real SELL]`=빨강 / `[real cycle]`=하늘 / `[pending_tracker]`=보라 / `[realcycle]`=호박 / `[order_executor]`=노랑
- 200줄 ring buffer, 새 라인이 오면 자동 스크롤
- Pause 버튼: 자동 스크롤 일시정지하고 과거 라인 검토 가능. Resume 시 자동 스크롤 복구
- Clear 버튼: 화면만 비움 (파일 로그는 보존). 다음 페이지 진입 시 파일에서 다시 채워짐

#### 로그 영속성 (탭 이동 · 재시작 후에도 유지)
로그 버퍼는 컴포넌트가 아니라 `liveTradingStore.logLines`에 있고, 라이브 페이지에 진입할 때마다 **파일 tail로 재시딩** 후 실시간 스트림을 붙입니다.
- **다른 탭 갔다 옴**: 스토어 버퍼가 유지되고, 재시딩으로 자리를 비운 동안 쌓인 라인까지 채워짐
- **앱 재시작**: `get_recent_live_logs(200)` 커맨드가 로그 파일에서 마지막 200줄을 복원
- **며칠 만에 재시작**: 오늘자 파일부터 **최대 30일**까지 하루씩 거슬러 올라가며 200줄이 찰 때까지 이어 붙입니다. 앱이 꺼져 있던 날(파일 없음)은 건너뛰므로, 일주일 만에 켜도 마지막으로 돌던 날의 로그가 그대로 복원됩니다.
- **날짜 구분선**: 로그 한 줄에는 `HH:MM:SS.mmm KST`만 있어 여러 날이 섞이면 전부 오늘 것처럼 보입니다. 그래서 파일이 바뀌는 지점마다 `──────── YYYY-MM-DD ────────` 구분선이 들어갑니다(구분선도 200줄 예산에 포함).

> 이전에는 **오늘 + 어제 2개 파일만** 봤습니다. "KST 자정 직후 재시작"만 상정한 폴백이라, 앱이 이틀 이상 꺼져 있으면 디스크에 로그가 멀쩡히 있어도 패널이 빈 채로 떴습니다(2026-09-18 수정).

재시딩이 필요한 이유는 UI broadcast 채널(`tokio::sync::broadcast`)이 **구독 이후 라인만** 전달하기 때문입니다. 과거 라인의 유일한 기록은 로그 파일이므로, 시딩(`await`) → 리스너 등록 **순서**를 지켜야 스트림으로 받은 라인이 시딩 결과에 덮이지 않습니다.

관련 코드: [read_recent_lines](../src-tauri/src/core/file_logger.rs) / [get_recent_live_logs](../src-tauri/src/commands/live_trading.rs) / [subscribeEvents](../src/stores/liveTradingStore.ts)

### 매수 한도 옵션 (BUY cap)
새 세션 생성 시 "BUY Cap (KRW)" 입력 필드:
- **비워두면 (기본)**: 매수 시 Upbit 계좌 전체 KRW × 0.9995 사용 — 다중 REAL 세션 운용 시 첫 매수가 전 자본 동원 가능
- **값 입력**: 매수마다 `min(잔고, 한도) × 0.9995`로 제한. 매도는 항상 보유 전량
- DB: `live_sessions.max_order_krw REAL` (NULL=무제한). 기존 세션은 자동으로 NULL=무제한
- 추후 SessionTable에서 한도 변경(`set_session_order_cap` 커맨드) 가능 — UI 추가 예정

### 마커 시간 정합성 (paper ↔ R 봉 정렬)
한 번의 매수 결정에서 발생한 paper marker와 R 마커가 차트에서 **같은 봉에 stack**됩니다.
- paper ts = strategy의 buy transition 봉 timestamp (signal_log.last)
- R ts (동기 booking) = `data.last().candle.timestamp` (= 같은 transition 봉)
- R ts (비동기 late booking) = `placed_at - 1h`을 정시 floor (= 그 cycle이 평가했던 confirmed 봉)
- limit 발사 가격은 봉의 close가 아닌 **execution-time current_price** — 즉시 체결 가능성 ↑, "결정→실행" 시간 갭 최소화

### 분할 fill 합침 (R 마커가 봉당 1개로 보이는 이유)
REAL 매수/매도는 `execute_split_buy/sell`에서 50만원 임계로 N chunk로 갈라져 발사됩니다. 같은 결정에서:
- 일부 chunk는 같은 cycle 내 done → `real_buy`/`real_sell` row
- 일부 chunk는 wait → 다음 cycle에 `pending_order_tracker`가 done을 잡아 `real_buy_late`/`real_sell_late` row 추가

DB엔 두 row가 남지만 (집계/감사 목적 보존), 차트는 [mergeSplitFills.ts](../src/components/live/charts/mergeSplitFills.ts)가 같은 `(ts, side, is_real)`을 한 마커로 합쳐 표시합니다. 가격은 volume 가중평균, volume/fee/pnl은 합계, pnl_pct는 volume 가중평균(같은 buy_price 기준 fill이면 평균 매도가 대비 손익률과 수학적으로 동일).

분할 매수의 평균진입가도 backend에서 누적됩니다 — `weighted_avg_buy` 헬퍼([session_engine.rs](../src-tauri/src/services/session_engine.rs))가 sync booking과 late booking에서 모두 호출되어 `live_sessions.current_buy_price`가 가중평균으로 갱신됩니다. 이 평균이 다음 매도의 pnl_pct 기준이 되므로, chunk 가격이 갈려도 손익률이 정확.

### pnl_pct 단위 (분수형 single source of truth)
`live_trades.pnl_pct` 컬럼은 **분수형**(예: 0.0194 = 1.94%)으로 저장합니다. paper 전략의 `(sell - buy) / buy`와 동일 단위. real sell 두 경로(sync/late)도 분수형으로 통일. 화면 표시 시 일률 ×100을 적용해 `+1.94%` 같은 라벨로 그립니다. 로그(`[real SELL] (P/L: ...%)`)와 알림 embed는 호출부에서 표시 시점에 `× 100.0` 적용. `pnl` 컬럼은 KRW 절대값이며 회로차단기(`today_realized_pnl_pct`)는 이쪽을 사용 — 분리 보존.

### 확정 봉 정책 (closed-bar policy)
차트에 표시되는 매수/매도 마커, 신호 스트립, 실거래 주문 결정 모두 **마감된 봉만**으로 평가됩니다.
- [session_engine.rs](../src-tauri/src/services/session_engine.rs) `run_session_cycle`이 cycle 진입 즉시 `filter_confirmed_candles`로 미마감 현재 봉을 잘라내고 그 결과로만 strategy를 시뮬레이션
- 따라서 "16:00봉이 형성 중"인 16:30 시점에 사이클이 돌면 16:00봉은 평가에서 제외 → 15:00봉까지가 기준
- 17:00 정각이 지난 다음 사이클부터 16:00봉이 마감된 데이터로 평가에 포함됨 → 차트 마커도 그때 박힘
- 페이퍼/실거래 모두 같은 확정 윈도우 사용 → "차트엔 매수 화살표가 보이는데 세션은 buy ready / idle" 같은 갭 발생 안 함
- 트레이드오프: "이 봉 끝나면 살 것 같다" 미리보기는 표시되지 않음 — 신호 안정성(미마감 봉의 tick 출렁임에 마커가 깜빡이지 않음)과 일관성 우선

이 단방향 흐름은 이전 `refresh_session_cycle` IPC 명령이 별도 SQLite connection으로 같은 세션의 cycle을 동시 실행하던 race condition을 제거합니다 (live_trades에 paper trade row가 ×2로 쌓이던 증상).

## 관련 파일
- [src/pages/LiveTradingPage.tsx](../src/pages/LiveTradingPage.tsx) — 칩 토글바 및 select 로직, 창(`rangeStart`)과 왼쪽 확장(`extendRange`)
- [src/components/live/CandleChart.tsx](../src/components/live/CandleChart.tsx) — 마커 필터링, 창 맞춤(효과 6), 왼쪽 끝 감지(효과 7)
- [src-tauri/src/commands/data.rs](../src-tauri/src/commands/data.rs) — `get_market_data`(`since`)
- [src/components/live/SessionTable.tsx](../src/components/live/SessionTable.tsx) — Show 체크박스 컬럼
- [src/components/live/charts/sessionPalette.ts](../src/components/live/charts/sessionPalette.ts) — 의미 색(초/파/빨) 회피 10색 팔레트 + `colorFor` 안정 매핑
- [src/stores/liveTradingStore.ts](../src/stores/liveTradingStore.ts) — `hiddenSessionIds` 상태
