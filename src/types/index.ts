// Mirror of Rust types from src-tauri/src/models/

export interface Candle {
  timestamp: string;
  open: number;
  high: number;
  low: number;
  close: number;
  volume: number;
}

export interface IndicatorSet {
  sma_10: number;
  sma_25: number;
  sma_60: number;
  rsi: number;
  macd: number;
  macd_signal: number;
  macd_histogram: number;
  bollinger_upper: number;
  bollinger_middle: number;
  bollinger_lower: number;
  atr: number;
  adx: number;
  di_plus: number;
  di_minus: number;
  stoch_k: number;
  stoch_d: number;
  psy_hour: number;
  psy_day: number;
  /** V15-ML 학습 모델의 롱 / 숏 목표 비중(0 ~ 1). 시간봉에만 붙고, 신호가 없으면 0. */
  ml_signal?: number;
  ml_short_signal?: number;
}

export interface MarketData {
  candle: Candle;
  indicators: IndicatorSet;
}

export interface TradeRecord {
  buy_index: number;
  sell_index: number;
  buy_price: number;
  sell_price: number;
  pnl_pct: number;
  hold_bars: number;
  buy_signal: string;
  sell_signal: string;
  buy_timestamp: string;
  sell_timestamp: string;
  /** 숏(V15-ML)이면 "short". 숏도 buy_* = 진입(빌려서 매도), sell_* = 청산(되사서 상환)으로 시간순. */
  side?: "long" | "short";
  /** 자금 대비 규모. 롱 1, 숏은 v15_short_size. */
  weight?: number;
}

export interface DataRange {
  market: string;
  timeframe: string;
  count: number;
  min_timestamp?: string;
  max_timestamp?: string;
}

export interface SignalEvent {
  index: number;
  timestamp: string;
  signal_type: string;
  price: number;
  position: number;
}

export interface SimulationResult {
  total_return: number;
  market_return: number;
  max_drawdown: number;
  total_trades: number;
  win_rate: number;
  // serde_json serializes Rust f64::INFINITY / NaN as JSON `null`, so these
  // ratio metrics (zero-denominator cases) can arrive as null on the wire.
  profit_factor: number | null;
  avg_trade_return: number;
  max_consecutive_losses: number;
  buy_signals: number;
  sell_signals: number;
  last_position: number;
  last_buy_price: number;
  last_set_volume: number;
  last_signal_type: string;
  last_hold_bars: number;
  last_entry_rsi: number;
  last_highest_since_buy: number;
  trades: TradeRecord[];
  signal_log: SignalEvent[];
  sharpe_ratio: number | null;
  sortino_ratio: number | null;
  calmar_ratio: number | null;
  annual_return: number;
}

export interface ParameterRange {
  name: string;
  min: number;
  max: number;
  step: number;
}

export interface StrategyInfo {
  key: string;
  name: string;
  ranges: ParameterRange[];
  defaults: Record<string, number>;
}

export interface GenerationResult {
  generation: number;
  best_return: number;
  best_win_rate: number;
  front_size: number;
}

export interface ParetoSolution {
  objectives: number[];
  parameters: Record<string, number>;
  /// Full metric snapshot — includes metrics not selected as NSGA-II
  /// objectives so the Solutions table can render every column. Backend
  /// returns `{}` for rows persisted before migration 004.
  metrics?: Record<string, number>;
  rank: number;
  crowding_distance: number;
}

export interface PositionInfo {
  status: string;
  buy_price: number;
  buy_volume: number;
  pnl_pct: number;
}

export interface AutoTradeStatus {
  running: boolean;
  market: string;
  strategy: string;
  last_signal: string;
  last_check: string;
}

export interface AutoTradeLog {
  timestamp: string;
  level: string;
  message: string;
}

export interface AutoTradeEvent {
  side: string;
  market: string;
  price: number;
  volume: number;
  pnl: number | null;
  signal: string;
  strategy: string;
}

export interface UpdateResult {
  market: string;
  timeframe: string;
  new_candles: number;
}

// ─── Live Trading (Phase 1) ───

export interface Preset {
  id: number;
  user_id: number;
  name: string;
  strategy_key: string;
  params_json: string;
  source: string;
  source_run_id: number | null;
  market: string | null;
  timeframe: string | null;
  since_ts: string | null;
  until_ts: string | null;
  /** total_return % at the time the preset was saved (static baseline). */
  baseline_return: number | null;
  /** total_trades at the time the preset was saved. */
  baseline_trades: number | null;
  created_at: string;
}

export interface SavePresetArgs {
  name: string;
  strategy_key: string;
  market: string;
  timeframe?: string;
  since_ts?: string;
  until_ts?: string;
  partial_params: Record<string, number>;
  source?: string;
  source_run_id?: number;
  baseline_return?: number;
  baseline_trades?: number;
}

export interface UpbitAccount {
  id: number;
  user_id: number;
  label: string;
  enabled: boolean;
  created_at: string;
  has_access_key: boolean;
  has_secret_key: boolean;
  has_running_session: boolean;
  /** 계정 전용 Discord webhook. null이면 Settings의 글로벌 webhook을 fallback으로 사용. */
  discord_webhook_url?: string | null;
}

export interface LiveSession {
  id: number;
  user_id: number;
  label: string;
  preset_id: number;
  market: string;
  mode: "paper" | "real";
  status: "running" | "stopped";
  initial_capital: number;
  start_ts: string;
  real_started_at: string | null;
  last_cycle_ts: string | null;
  last_signal: string | null;
  current_position: "idle" | "holding" | "short";
  current_buy_price: number | null;
  current_buy_volume: number | null;
  current_equity: number | null;
  /** Cumulative return % from real_started_at onward (closed trades only). */
  live_return: number;
  /** Daily realized loss % threshold — auto-stop when today's loss exceeds. */
  max_daily_loss_pct: number;
  /** Daily real-sell count threshold — auto-stop on reach. */
  max_daily_trades: number;
  /** Per-session BUY cap in KRW. null = no cap (full balance). */
  max_order_krw: number | null;
  upbit_account_id: number | null;
  account_label: string | null;
  /** 알림 전송 경로에서만 사용. UI에 표시하지 않음. */
  account_discord_webhook?: string | null;
  /** (Deprecated) 016 boolean 토글. 새 UI는 notify_account_ids 사용. */
  notify_discord?: boolean;
  /** Paper 세션 알림을 fan-out할 Upbit 계정 ID 목록. [] = 알림 off. */
  notify_account_ids?: number[];
  /** 실거래 숏 허용 (V15-ML). 켜면 real 모드에서 숏 신호에 코인빌리기로 실제로 빌려서 판다. */
  real_short?: boolean;
  /** 숏 한 건에 빌릴 금액 상한 (KRW). null = 상한 없음. */
  max_short_krw?: number | null;
  created_at: string;
}

/** 세션이 만든 코인빌리기 대여 한 건 (끝나지 않은 것만 조회된다). */
export interface LendingPosition {
  id: number;
  session_id: number;
  lending_uuid: string | null;
  currency: string;
  borrowed_volume: number;
  collateral_krw: number;
  sold_volume: number;
  sold_krw: number;
  /** requested = 빌리기 요청 확인 전, open = 대여 진행 중 */
  state: "requested" | "open" | "closed" | "failed";
  opened_at: string;
  expire_at: string | null;
  /** 마지막 사이클에 본 LTV (0 ~ 1). */
  last_ltv: number | null;
}

export interface LiveTrade {
  id: number;
  session_id: number;
  ts: string;
  /** short = 숏 진입(빌려서 매도), cover = 숏 청산(되사서 상환). 실거래 행은 "실거래 숏 허용" 세션에서만 나온다. */
  side: "buy" | "sell" | "short" | "cover";
  price: number;
  volume: number;
  fee: number;
  signal: string;
  pnl: number | null;
  pnl_pct: number | null;
  is_real: boolean;
  /** 거래 시점의 계정 스냅샷 (018). null = 계정 없이 real 전환된 구버전 세션. */
  upbit_account_id: number | null;
}

export interface CreateSessionArgs {
  label: string;
  preset_id: number;
  market: string;
  initial_capital: number;
  /** Optional per-session BUY cap in KRW. Null/omitted = no cap. */
  max_order_krw?: number | null;
  /** paper 세션 Discord 알림 토글. real은 항상 알림이 가므로 무관. 기본 false. */
  notify_discord?: boolean;
}

export interface SessionCycleOutput {
  session_id: number;
  new_completed_trades: number;
  latest_signal: string;
  current_position: string;
  current_equity: number;
}

export interface TickData {
  market: string;
  price: number;
  change_pct: number;
  volume_24h: number;
  ts_ms: number;
}

export interface PeriodRow {
  start: string;
  end: string;
  ret: number;
  bh: number;
  trades: number;
  wins: number;
  max_dd: number;
}

export interface EquityPoint {
  ts: string;
  strategy: number;
  bh: number;
}

export interface PeriodSummary {
  cum: number;
  bh_cum: number;
  max_dd: number;
  bh_max_dd: number;
  worst: number;
  best: number;
  beat: number;
  up_capture: number | null;
  down_defense: number | null;
}

export interface PeriodReport {
  rows: PeriodRow[];
  equity: EquityPoint[];
  summary: PeriodSummary;
}

// --- Walk-forward (Rust: core::walkforward, models::analysis) ---

/**
 * 학습 front에서 해를 고르는 규칙. 값 없는 규칙은 소문자 문자열,
 * WrMatch만 객체 `{ wr_match: { tol, floor } }` — 문자열 "wr_match"는 역직렬화되지 않는다.
 */
export type SelectRule =
  | "p25"
  | "return"
  | "robust"
  | "oos"
  | "balanced"
  | "median"
  | "random"
  | { wr_match: { tol: number; floor: number } };

/** Rust `OptimizerConfig`. 워크포워드에서는 `min_trades`·`slippage`를 fold마다 덮어쓴다. */
export interface WalkforwardOptimizerConfig {
  population_size: number;
  generations: number;
  crossover_rate: number;
  mutation_rate: number;
  objectives: string[];
  min_win_rate: number;
  min_trades: number;
  min_return: number;
  patience: number;
  slippage?: number;
  /** 숏(코인빌리기 공매도)을 탐색에 포함. V15-ML에만 영향. */
  allow_short?: boolean;
  /** 숏을 포함할 때 평가에 쓰는 숏 규모(자금 대비, 0.1 ~ 0.837). 없으면 0.5. */
  short_size?: number;
}

/** 날짜는 "YYYY-MM-DD". */
export interface WalkforwardConfig {
  strategies: string[];
  market: string;
  deploy_start: string;
  end: string;
  train_months: number;
  /** 있으면 IS 시작 고정(확장 윈도우, train_months 무시) */
  anchor: string | null;
  oos_months: number;
  test_months: number;
  repeats: number;
  optimizer: WalkforwardOptimizerConfig;
  /** 12개월 기준 최소 거래 수 (fold 학습 개월 수에 비례 환산) */
  min_trades_per_year: number;
  select: SelectRule;
  /** 편도 슬리피지(비율) — 최적화와 운용 평가 양쪽 */
  slippage: number;
  warmup_days: number;
}

/** fold 한 행. ret·bh·max_dd는 비율(0.05 = 5%), repeat·fold_index는 0부터. */
export interface WalkforwardFoldRow {
  strategy_key: string;
  repeat: number;
  fold_index: number;
  test_start: string;
  test_end: string;
  ret: number;
  bh: number;
  trades: number;
  wins: number;
  max_dd: number;
  params: Record<string, number>;
}

export interface WalkforwardRunSummary {
  id: number;
  created_at: string;
  /** running | completed | cancelled | failed | interrupted */
  status: string;
  /** 실행 생성 시 저장한 WalkforwardConfig 원문 JSON */
  config_json: string;
  /** fold가 저장된 전략 키(알파벳순) */
  strategies: string[];
}

export interface WalkforwardRunDetail {
  summary: WalkforwardRunSummary;
  folds: WalkforwardFoldRow[];
}

/** `wf:progress` — fold 하나가 끝날 때마다. repeat·fold는 0부터. */
export interface WalkforwardProgressEvent {
  run_id: number;
  strategy_key: string;
  repeat: number;
  fold: number;
  total_folds: number;
  done_units: number;
  total_units: number;
}

/** `wf:done` */
export interface WalkforwardDoneEvent {
  run_id: number;
  status: "completed" | "cancelled" | "failed";
  error: string | null;
}
