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
  current_position: "idle" | "holding";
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
  created_at: string;
}

export interface LiveTrade {
  id: number;
  session_id: number;
  ts: string;
  side: "buy" | "sell";
  price: number;
  volume: number;
  fee: number;
  signal: string;
  pnl: number | null;
  pnl_pct: number | null;
  is_real: boolean;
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

// Mirror of Rust TradingParameters (src-tauri/src/models/trading.rs).
// v3_* fields are always present; v5_*/v31_*/v6_*/v7_* have serde(default)
// so they are optional on the wire.
export interface TradingParameters {
  // V3 RegimeAdaptive
  v3_urgent_buy_volume_lo: number;
  v3_urgent_buy_volume_hi: number;
  v3_urgent_buy_volume_pow: number;
  v3_buy_volume_lo: number;
  v3_buy_volume_hi: number;
  v3_buy_volume_pow: number;
  v3_buy_price_drop_lo: number;
  v3_buy_price_drop_hi: number;
  v3_buy_price_drop_pow: number;
  v3_buy_decay_lo: number;
  v3_buy_decay_hi: number;
  v3_buy_decay_pow: number;
  v3_buy_psy_lo: number;
  v3_buy_psy_hi: number;
  v3_buy_psy_pow: number;
  v3_buy_wait_lo: number;
  v3_buy_wait_hi: number;
  v3_buy_wait_pow: number;
  v3_sell_stop_loss_lo: number;
  v3_sell_stop_loss_hi: number;
  v3_sell_stop_loss_pow: number;
  v3_sell_profit_lo: number;
  v3_sell_profit_hi: number;
  v3_sell_profit_pow: number;
  v3_sell_volume_lo: number;
  v3_sell_volume_hi: number;
  v3_sell_volume_pow: number;
  v3_sell_decay_lo: number;
  v3_sell_decay_hi: number;
  v3_sell_decay_pow: number;
  v3_sell_fixed_sl_lo: number;
  v3_sell_fixed_sl_hi: number;
  v3_sell_fixed_sl_pow: number;
  v3_sell_max_hold_lo: number;
  v3_sell_max_hold_hi: number;
  v3_sell_max_hold_pow: number;
  v3_fee_rate: number;
  v3_min_hold_bars: number;
  v3_volume_lookback: number;
  // V5 dual-PSY (serde default)
  v5_buy_psy_hour_lo?: number;
  v5_buy_psy_hour_hi?: number;
  v5_buy_psy_hour_pow?: number;
  v5_buy_psy_day_lo?: number;
  v5_buy_psy_day_hi?: number;
  v5_buy_psy_day_pow?: number;
  v5_sell_psy_hour_lo?: number;
  v5_sell_psy_hour_hi?: number;
  v5_sell_psy_hour_pow?: number;
  v5_sell_psy_day_lo?: number;
  v5_sell_psy_day_hi?: number;
  v5_sell_psy_day_pow?: number;
  // V3.1 trade-value based (serde default)
  v31_urgent_buy_tv_lo?: number;
  v31_urgent_buy_tv_hi?: number;
  v31_urgent_buy_tv_pow?: number;
  v31_buy_tv_lo?: number;
  v31_buy_tv_hi?: number;
  v31_buy_tv_pow?: number;
  v31_buy_price_drop_lo?: number;
  v31_buy_price_drop_hi?: number;
  v31_buy_price_drop_pow?: number;
  v31_buy_decay_lo?: number;
  v31_buy_decay_hi?: number;
  v31_buy_decay_pow?: number;
  v31_buy_psy_lo?: number;
  v31_buy_psy_hi?: number;
  v31_buy_psy_pow?: number;
  v31_buy_wait_lo?: number;
  v31_buy_wait_hi?: number;
  v31_buy_wait_pow?: number;
  v31_sell_stop_loss_lo?: number;
  v31_sell_stop_loss_hi?: number;
  v31_sell_stop_loss_pow?: number;
  v31_sell_profit_lo?: number;
  v31_sell_profit_hi?: number;
  v31_sell_profit_pow?: number;
  v31_sell_tv_lo?: number;
  v31_sell_tv_hi?: number;
  v31_sell_tv_pow?: number;
  v31_sell_decay_lo?: number;
  v31_sell_decay_hi?: number;
  v31_sell_decay_pow?: number;
  v31_sell_fixed_sl_lo?: number;
  v31_sell_fixed_sl_hi?: number;
  v31_sell_fixed_sl_pow?: number;
  v31_sell_max_hold_lo?: number;
  v31_sell_max_hold_hi?: number;
  v31_sell_max_hold_pow?: number;
  v31_fee_rate?: number;
  v31_min_hold_bars?: number;
  v31_volume_lookback?: number;
  v31_cutoff_tv_mult?: number;
  v31_urgent_sell_tv_mult?: number;
  v31_sell_ready_price_rise?: number;
  v31_sell_wait_max?: number;
  // V6 HybridAdaptive (serde default)
  v6_atr_stop_mult?: number;
  v6_atr_trail_mult?: number;
  v6_min_adx?: number;
  // V7 Predictive Logistic (serde default)
  v7_train_ratio?: number;
  v7_prob_threshold?: number;
  v7_l2_reg?: number;
}
