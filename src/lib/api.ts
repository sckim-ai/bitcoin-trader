import type {
  Candle,
  DataRange,
  MarketData,
  SimulationResult,
  StrategyInfo,
  ParetoSolution,
  PositionInfo,
  AutoTradeStatus,
  UpdateResult,
  PeriodReport,
  WalkforwardConfig,
  WalkforwardRunSummary,
  WalkforwardRunDetail,
} from "../types";

const isTauri = "__TAURI_INTERNALS__" in window;
const API_BASE = "http://localhost:3741";

// --- Platform-aware invoke ---

async function tauriInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke(cmd, args);
}

// 세션 만료/무효 처리. 토큰을 가진 요청이 401을 받으면(=세션이 죽음) 저장된
// 인증 정보를 지우고 리로드해 로그인 화면으로 자연 복귀시킨다. 여러 동시 요청이
// 동시에 401을 받아도 한 번만 처리되도록 플래그로 가드한다.
let authFailureHandled = false;
function handleAuthFailure() {
  if (authFailureHandled) return;
  authFailureHandled = true;
  localStorage.removeItem("auth_token");
  localStorage.removeItem("auth_user");
  window.location.reload();
}

async function httpGet<T>(path: string, params?: Record<string, string>): Promise<T> {
  const url = new URL(path, API_BASE);
  if (params) {
    for (const [k, v] of Object.entries(params)) {
      url.searchParams.set(k, v);
    }
  }
  const token = localStorage.getItem("auth_token");
  const headers: Record<string, string> = {};
  if (token) headers["Authorization"] = `Bearer ${token}`;

  const res = await fetch(url.toString(), { headers });
  if (!res.ok) {
    // 토큰을 보냈는데 401 → 만료된 세션. 로그인 요청(토큰 없음)은 제외하여
    // "잘못된 자격증명" 에러가 호출자에게 정상 전달되게 한다.
    if (res.status === 401 && token) handleAuthFailure();
    throw new Error(`HTTP ${res.status}: ${await res.text()}`);
  }
  return res.json();
}

async function httpPost<T>(path: string, body: unknown): Promise<T> {
  const token = localStorage.getItem("auth_token");
  const headers: Record<string, string> = { "Content-Type": "application/json" };
  if (token) headers["Authorization"] = `Bearer ${token}`;

  const res = await fetch(`${API_BASE}${path}`, {
    method: "POST",
    headers,
    body: JSON.stringify(body),
  });
  if (!res.ok) {
    if (res.status === 401 && token) handleAuthFailure();
    throw new Error(`HTTP ${res.status}: ${await res.text()}`);
  }
  return res.json();
}

// --- API Functions ---

export async function loadCsvData(
  csvPath: string,
  market: string,
  timeframe: string
): Promise<number> {
  if (isTauri) return tauriInvoke("load_csv_data", { csvPath, market, timeframe });
  // CSV loading is desktop-only
  throw new Error("CSV loading is only available in desktop mode");
}

export async function getCandles(
  market: string,
  timeframe: string,
  limit?: number,
  since?: string,
  until?: string
): Promise<Candle[]> {
  if (isTauri) return tauriInvoke("get_candles", { market, timeframe, limit, since, until });
  const params: Record<string, string> = { market, timeframe };
  if (limit) params.limit = String(limit);
  if (since) params.since = since;
  if (until) params.until = until;
  return httpGet("/api/market/candles", params);
}

export async function getMarketData(
  market: string,
  timeframe: string,
  since?: string | null
): Promise<MarketData[]> {
  if (isTauri) return tauriInvoke("get_market_data", { market, timeframe, since: since ?? null });
  // PWA: build from candles (no server-side indicator endpoint yet)
  throw new Error("Market data with indicators is only available in desktop mode");
}

export async function runSimulation(
  strategyKey: string,
  market: string,
  timeframe: string,
  params: Record<string, number>,
  since?: string | null,
  until?: string | null
): Promise<SimulationResult> {
  if (isTauri)
    return tauriInvoke("run_simulation", {
      strategyKey,
      market,
      timeframe,
      params,
      since: since ?? null,
      until: until ?? null,
    });
  return httpPost("/api/simulation/run", {
    strategy_key: strategyKey,
    market,
    timeframe,
    params,
    since: since ?? null,
    until: until ?? null,
  });
}

export async function simulatePeriods(
  strategyKey: string,
  market: string,
  timeframe: string,
  params: Record<string, number>,
  since: string | null | undefined,
  until: string | null | undefined,
  granularity: "month" | "quarter" | "half" | "year"
): Promise<PeriodReport> {
  if (isTauri)
    return tauriInvoke("simulate_periods", {
      strategyKey,
      market,
      timeframe,
      params,
      since: since ?? null,
      until: until ?? null,
      granularity,
    });
  throw new Error("Period analysis is only available in desktop mode");
}

export async function listStrategies(market?: string): Promise<StrategyInfo[]> {
  if (isTauri) return tauriInvoke("list_strategies", { market: market ?? null });
  const qs = market ? `?market=${encodeURIComponent(market)}` : "";
  return httpGet(`/api/strategies${qs}`);
}

export async function getDataRange(market: string, timeframe: string): Promise<DataRange> {
  if (isTauri) return tauriInvoke("get_data_range", { market, timeframe });
  return httpGet(
    `/api/market/range?market=${encodeURIComponent(market)}&timeframe=${encodeURIComponent(timeframe)}`
  );
}

// Start an optimization run. Returns `run_id` immediately; the actual work
// runs in the background and emits `opt:gen` and `opt:done` events that
// the UI listens to (see OptimizationPage).
export async function startOptimization(
  strategyKey: string,
  market: string,
  timeframe: string,
  config: Record<string, unknown>
): Promise<number> {
  if (isTauri) return tauriInvoke("start_optimization", { strategyKey, market, timeframe, config });
  throw new Error("Optimization is only available in desktop mode");
}

export async function cancelOptimization(): Promise<boolean> {
  if (isTauri) return tauriInvoke("cancel_optimization");
  throw new Error("Optimization is only available in desktop mode");
}

export async function getOptimizationStatus(): Promise<{ running: boolean; run_id?: number; last_generation?: number }> {
  if (isTauri) return tauriInvoke("get_optimization_status");
  throw new Error("Optimization is only available in desktop mode");
}

export interface OptimizationRunSummary {
  id: number;
  strategy_key: string;
  population_size: number;
  generations: number;
  objectives: string;
  constraints: string | null;
  status: string;
  started_at: string;
  completed_at: string | null;
  best_return: number | null;
}

export async function listOptimizationRuns(
  limit: number | null = 50,
): Promise<OptimizationRunSummary[]> {
  if (isTauri) return tauriInvoke("list_optimization_runs", { limit });
  throw new Error("Optimization is only available in desktop mode");
}

export interface OptimizationGenerationView {
  generation: number;
  max_generation: number;
  solutions: ParetoSolution[];
}

/// Fetch one generation of a stored run — passing `null` gets the latest
/// (max) generation. The UI calls this once on Load, then again lazily as
/// the slider scrubs to un-cached generations.
export async function getOptimizationRunGeneration(
  runId: number,
  generation: number | null = null,
): Promise<OptimizationGenerationView> {
  if (isTauri) return tauriInvoke("get_optimization_run_generation", { runId, generation });
  throw new Error("Optimization is only available in desktop mode");
}

export async function deleteOptimizationRun(runId: number): Promise<void> {
  if (isTauri) return tauriInvoke("delete_optimization_run", { runId });
  throw new Error("Optimization is only available in desktop mode");
}

export interface HoldoutMetrics {
  total_return: number;
  win_rate: number;
  total_trades: number;
  max_drawdown: number;
  /** 파라미터 ±5% 섭동 이웃 8개의 같은 구간 수익률 평균 / 최저 */
  robust_mean_return: number;
  robust_min_return: number;
}

/// Re-backtest a batch of optimization solutions on a holdout (out-of-sample)
/// window. Results come back in the same order as `solutions` so the UI can
/// align them with the displayed Pareto front by index. The holdout window
/// never touches the optimization itself — pure post-hoc evaluation.
export async function evaluateHoldout(
  strategyKey: string,
  market: string,
  timeframe: string,
  since: string | null,
  until: string | null,
  solutions: Record<string, number>[],
  slippage: number,
): Promise<HoldoutMetrics[]> {
  if (isTauri)
    return tauriInvoke("evaluate_holdout", {
      strategyKey,
      market,
      timeframe,
      since,
      until,
      solutions,
      slippage,
    });
  throw new Error("Optimization is only available in desktop mode");
}

// Tauri event subscriptions (Tauri-only; web bypasses via HTTP polling).
export async function onOptimizationEvent<T>(event: string, handler: (payload: T) => void): Promise<() => void> {
  if (!isTauri) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  const unlisten = await listen<T>(event, (e) => handler(e.payload));
  return unlisten;
}

// --- Walk-forward validation (desktop only) ---
// Returns `run_id` immediately; progress arrives as `wf:progress`, completion as `wf:done`.
export async function startWalkforward(config: WalkforwardConfig): Promise<number> {
  if (isTauri) return tauriInvoke("start_walkforward", { config });
  throw new Error("Walk-forward validation is only available in desktop mode");
}

export async function cancelWalkforward(): Promise<boolean> {
  if (isTauri) return tauriInvoke("cancel_walkforward");
  throw new Error("Walk-forward validation is only available in desktop mode");
}

export async function listWalkforwardRuns(): Promise<WalkforwardRunSummary[]> {
  if (isTauri) return tauriInvoke("list_walkforward_runs");
  throw new Error("Walk-forward validation is only available in desktop mode");
}

export async function getWalkforwardRun(id: number): Promise<WalkforwardRunDetail> {
  if (isTauri) return tauriInvoke("get_walkforward_run", { id });
  throw new Error("Walk-forward validation is only available in desktop mode");
}

/** `wf:progress` → WalkforwardProgressEvent, `wf:done` → WalkforwardDoneEvent */
export const onWalkforwardEvent = onOptimizationEvent;

export async function getCurrentPrice(market: string): Promise<number> {
  if (isTauri) return tauriInvoke("get_current_price", { market });
  const data = await httpGet<{ price: number }>("/api/market/price", { market });
  return data.price;
}

export async function getBalance(accountId: number, currency: string): Promise<number> {
  if (isTauri) return tauriInvoke("get_balance", { accountId, currency });
  throw new Error("Balance check is only available in desktop mode");
}

export async function getPosition(accountId: number, market: string): Promise<PositionInfo> {
  if (isTauri) return tauriInvoke("get_position", { accountId, market });
  return httpGet("/api/trading/position", { market });
}

// --- Auth API ---

export interface LoginResponse {
  token: string;
  user: { id: number; username: string; role: string };
}

export interface UserInfo {
  id: number;
  username: string;
  role: string;
  created_at: string;
}

export async function login(
  username: string,
  password: string
): Promise<LoginResponse> {
  if (isTauri) return tauriInvoke("login", { username, passwordInput: password });
  return httpPost("/api/auth/login", { username, password });
}

export async function register(
  token: string,
  username: string,
  password: string,
  role: string
): Promise<UserInfo> {
  if (isTauri) return tauriInvoke("register", { token, username, passwordInput: password, role });
  throw new Error("User registration via PWA not yet implemented");
}

export async function logout(token: string): Promise<void> {
  if (isTauri) return tauriInvoke("logout", { token });
  // For PWA, just clear local storage
  localStorage.removeItem("auth_token");
}

export async function listUsers(token: string): Promise<UserInfo[]> {
  if (isTauri) return tauriInvoke("list_users", { token });
  throw new Error("User management via PWA not yet implemented");
}

export async function deleteUser(token: string, userId: number): Promise<void> {
  if (isTauri) return tauriInvoke("delete_user", { token, userId });
  throw new Error("User management via PWA not yet implemented");
}

// --- Notification API ---
// Aligned with the desktop single-user model: no auth token required.
// Backend uses user_id=1 (default admin) like every other command.

export async function saveNotificationConfig(
  channel: string,
  config: string,
  enabled: boolean
): Promise<void> {
  if (isTauri) return tauriInvoke("save_notification_config", { channel, config, enabled });
  throw new Error("Notification config via PWA not yet implemented");
}

export async function testNotification(channel: string): Promise<string> {
  if (isTauri) return tauriInvoke("test_notification", { channel });
  throw new Error("Notification test via PWA not yet implemented");
}

/// Send the 6 trade-notification variants (buy_ready / sell_ready /
/// buy / sell / order_registered / late_fill) so the user can verify
/// formatting in their channel. Goes through the regular runtime path
/// (enabled=0 channels are skipped).
export async function testTradeNotifications(): Promise<string> {
  if (isTauri) return tauriInvoke("test_trade_notifications");
  throw new Error("Trade-notification test is desktop-only");
}

// --- Upbit Keys (OS keychain via Tauri) ---

export interface UpbitKeyStatus {
  has_access: boolean;
  has_secret: boolean;
  /** "keyring" / "env" / "none" — tells the UI where active keys come from. */
  source: "keyring" | "env" | "none";
  /** Surfaced when keyring read fails so we can show "why" instead of just "Not configured". */
  access_error: string | null;
  secret_error: string | null;
}

export async function saveUpbitKeys(accessKey: string, secretKey: string): Promise<void> {
  if (isTauri) return tauriInvoke("save_upbit_keys", { accessKey, secretKey });
  throw new Error("Upbit key management is desktop-only (uses OS keychain)");
}

export async function getUpbitKeyStatus(): Promise<UpbitKeyStatus> {
  if (isTauri) return tauriInvoke("get_upbit_key_status");
  throw new Error("Upbit key management is desktop-only");
}

export async function clearUpbitKeys(): Promise<void> {
  if (isTauri) return tauriInvoke("clear_upbit_keys");
  throw new Error("Upbit key management is desktop-only");
}

/** Returns the number of currencies the account holds — proves keys work. */
export async function testUpbitConnection(): Promise<number> {
  if (isTauri) return tauriInvoke("test_upbit_connection");
  throw new Error("Upbit key management is desktop-only");
}

/**
 * 업비트 API 키 "허용 IP"에 등록해야 하는 공인 IP.
 * 데스크톱/서버 어느 쪽이든 **백엔드가** 조회한다 — 브라우저에서 직접 조회하면
 * PWA 접속자 본인의 IP가 나와서 등록해야 할 값과 달라지기 때문.
 */
export async function getPublicIp(): Promise<string> {
  if (isTauri) return tauriInvoke("get_public_ip");
  const { ip } = await httpGet<{ ip: string }>("/api/public-ip");
  return ip;
}

// --- Egress proxy (Upbit 허용 IP 고정용) ---

export interface ProxyStatus {
  configured: boolean;
  /** 비밀번호가 가려진 표시용 URL. 미설정이면 null. */
  masked_url: string | null;
  /** "keyring" | "env" | "none" */
  source: string;
}

export async function getProxyStatus(): Promise<ProxyStatus> {
  if (isTauri) return tauriInvoke("get_proxy_status");
  return httpGet<ProxyStatus>("/api/proxy");
}

/**
 * 프록시 주소를 저장한다. 저장 전에 실제로 그 프록시를 통해 나가보고,
 * 성공했을 때만 keyring에 기록한다 — 반환값은 프록시를 거쳐 나간 공인 IP
 * (= Upbit "허용 IP"에 등록할 값). 빈 문자열을 넘기면 설정을 해제하고 null.
 */
export async function saveProxyUrl(url: string): Promise<string | null> {
  if (isTauri) return tauriInvoke("save_proxy_url", { url });
  const r = await httpPost<{ egress_ip: string | null }>("/api/proxy", { url });
  return r.egress_ip;
}

// --- Manual market order (post-4A user trigger) ---

export interface ManualOrderArgs {
  market: string;
  side: "buy" | "sell";
  /** "market" (즉시 체결) or "limit" (지정가 등록 — 미체결 가능). */
  ord_type?: "market" | "limit";
  /** market+buy or limit+buy (volume 미지정 시 limit_price로 자동 환산). */
  krw_amount?: number;
  /** sell+any 또는 limit+buy(volume 직접 지정). */
  volume?: number;
  /** limit 주문일 때만 필수. */
  limit_price?: number;
  /** Attribute the resulting fill to a session — writes is_real=1 row to live_trades. */
  session_id?: number;
}

export interface ManualOrderResult {
  uuid: string;
  state: string;
  executed_volume: number;
  side: string;
  market: string;
}

export async function manualMarketOrder(args: ManualOrderArgs): Promise<ManualOrderResult> {
  if (isTauri) return tauriInvoke("manual_market_order", { args });
  throw new Error("Manual order is desktop-only");
}

// --- Trading history (Phase 4C) ---

/** 계정 미지정(NULL) 거래만 보기 위한 센티널. upbit_accounts.id는 1부터 시작. */
export const UNASSIGNED_ACCOUNT = 0;

export interface HistoryFilter {
  /** Upbit 계정 id. `UNASSIGNED_ACCOUNT`면 계정 없이 기록된 거래만. */
  account_id?: number;
  session_id?: number;
  /** RFC3339 or YYYY-MM-DD prefix; inclusive lower bound. */
  since?: string;
  /** Exclusive upper bound. */
  until?: string;
}

export interface HistoryTrade {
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
  /** 거래 시점의 계정 스냅샷. null = 계정 없이 real 전환된 구버전 세션. */
  upbit_account_id: number | null;
}

export interface DailyBucket {
  /** "YYYY-MM-DD" in UTC. */
  date: string;
  trade_count: number;
  realized_pnl: number;
  avg_pnl_pct: number;
}

export async function listRealTrades(filter: HistoryFilter): Promise<HistoryTrade[]> {
  if (isTauri) return tauriInvoke("list_real_trades", { filter });
  throw new Error("history queries are desktop-only in Phase 4C");
}

export async function realPnlSummary(filter: HistoryFilter): Promise<DailyBucket[]> {
  if (isTauri) return tauriInvoke("real_pnl_summary", { filter });
  throw new Error("history queries are desktop-only in Phase 4C");
}

export async function exportRealTradesCsv(filter: HistoryFilter): Promise<string> {
  if (isTauri) return tauriInvoke("export_real_trades_csv", { filter });
  throw new Error("CSV export is desktop-only in Phase 4C");
}

// --- Migration API ---

export interface MigrationResult {
  hour_records: number;
  day_records: number;
  week_records: number;
}

export async function migrateFromCsv(csvDir: string): Promise<MigrationResult> {
  if (isTauri) return tauriInvoke("migrate_from_csv", { csvDir });
  throw new Error("CSV migration is only available in desktop mode");
}

// --- Auto-trading API ---

export async function startAutoTrading(
  market: string,
  strategyKey: string,
  accountId: number
): Promise<string> {
  if (isTauri) return tauriInvoke("start_auto_trading", { market, strategyKey, accountId });
  throw new Error("Auto-trading is only available in desktop mode");
}

export async function stopAutoTrading(): Promise<string> {
  if (isTauri) return tauriInvoke("stop_auto_trading");
  throw new Error("Auto-trading is only available in desktop mode");
}

export async function getAutoTradingStatus(): Promise<AutoTradeStatus> {
  if (isTauri) return tauriInvoke("get_auto_trading_status");
  throw new Error("Auto-trading is only available in desktop mode");
}

// --- Data Update API ---

export async function updateMarketData(
  market: string,
  timeframe: string
): Promise<number> {
  if (isTauri) return tauriInvoke("update_market_data", { market, timeframe });
  throw new Error("Data update is only available in desktop mode");
}

export async function autoUpdateAllMarkets(): Promise<UpdateResult[]> {
  if (isTauri) return tauriInvoke("auto_update_all_markets");
  throw new Error("Data update is only available in desktop mode");
}
