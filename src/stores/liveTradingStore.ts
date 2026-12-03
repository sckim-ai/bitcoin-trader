import { create } from "zustand";
import type { LiveSession, LiveTrade, MarketData, Preset, SignalEvent, TickData } from "../types";
import {
  listPresets,
  listSessions,
  listSessionTrades,
  getSessionSignalLog,
  createSession as apiCreateSession,
  startSession as apiStart,
  stopSession as apiStop,
  deleteSession as apiDelete,
  deletePreset as apiDeletePreset,
  toggleSessionMode as apiToggleMode,
  emergencyStopAllReal as apiEmergencyStop,
  setSessionNotifyDiscord as apiSetNotifyDiscord,
  setSessionNotifyAccountIds as apiSetNotifyAccountIds,
  subscribeTicks,
  getRecentLiveLogs,
} from "../lib/live";
import { getMarketData, autoUpdateAllMarkets } from "../lib/api";

/// Live log ring-buffer size. Matches what the panel used to keep locally.
const MAX_LOG_LINES = 200;

/// 다음 `loadMarketData` 조회 전에 Upbit 동기화가 필요한지. 화면 상태가 아니라서 스토어 밖에 둔다.
let marketSyncWanted = false;

interface LiveTradingState {
  sessions: LiveSession[];
  presets: Preset[];
  tradesBySession: Record<number, LiveTrade[]>;
  /// Market-keyed most-recent tick snapshot. Updated by the tick subscription.
  ticks: Record<string, TickData>;
  loading: boolean;
  marketData: MarketData[] | null;
  /// `marketData`의 조회 시작 시각. null이면 전체 이력.
  marketDataSince: string | null;
  loadingMarketData: boolean;
  /// Per-candle signal log derived by replaying a session's preset on the
  /// visible window. Keyed by session.id.
  signalsBySession: Record<number, SignalEvent[]>;
  /// Sessions whose markers / signals should be hidden from the chart. An
  /// empty array means every session is visible — that's why we track the
  /// negative ("hidden") set: new sessions show up by default, no sync needed.
  hiddenSessionIds: number[];
  /// Live cycle log lines, oldest first. Lives here rather than in
  /// LiveLogPanel so leaving the page doesn't throw the buffer away —
  /// `subscribeEvents` re-seeds it from the log file on every mount, which
  /// also fills in whatever was logged while the page was unmounted.
  logLines: string[];

  refreshAll: () => Promise<void>;
  refreshSessions: () => Promise<void>;
  refreshPresets: () => Promise<void>;
  refreshTrades: (sessionId: number) => Promise<void>;
  /// `since`(ISO 날짜)를 주면 조회 창의 시작을 바꾼다. 생략하면 Upbit 동기화 후 같은 창을 다시 읽는다.
  loadMarketData: (since?: string) => Promise<void>;
  loadAllSessionTrades: () => Promise<void>;
  loadSessionSignals: (sessionId: number, since: string) => Promise<void>;

  createSession: (args: Parameters<typeof apiCreateSession>[0]) => Promise<void>;
  startSession: (id: number) => Promise<void>;
  stopSession: (id: number) => Promise<void>;
  deleteSession: (id: number) => Promise<void>;
  deletePreset: (id: number) => Promise<void>;
  /// Promote (paper → real) or demote (real → paper). Backend enforces
  /// multi-real=1 and API key presence; errors propagate to the caller.
  toggleSessionMode: (id: number, mode: "paper" | "real", upbitAccountId?: number) => Promise<void>;
  /// Stop all running real sessions. Returns affected ids for the caller
  /// to surface in a toast.
  emergencyStopAllReal: () => Promise<number[]>;
  /// paper 세션의 Discord 알림 토글. real 세션은 항상 알림이 가므로 호출이 무해.
  /// optimistic update — 백엔드 실패 시 이전 값으로 롤백.
  setSessionNotifyDiscord: (id: number, value: boolean) => Promise<void>;
  /// Paper 세션의 알림 fan-out 계정 목록 갱신. 빈 array면 알림 off.
  /// optimistic update + 실패 시 롤백.
  setSessionNotifyAccountIds: (id: number, accountIds: number[]) => Promise<void>;

  toggleSessionVisibility: (id: number) => void;
  setAllSessionsVisible: (visible: boolean) => void;
  /// 화면 정리용. 파일이 원본이라 다음 마운트 때 다시 채워진다.
  clearLogs: () => void;

  subscribeEvents: () => Promise<() => void>;
}

export const useLiveTradingStore = create<LiveTradingState>((set, get) => ({
  sessions: [],
  presets: [],
  tradesBySession: {},
  ticks: {},
  loading: false,
  marketData: null,
  marketDataSince: null,
  loadingMarketData: false,
  signalsBySession: {},
  hiddenSessionIds: [],
  logLines: [],

  loadMarketData: async (since) => {
    // `since`가 오면 창만 바꾼다(DB 조회만). 없으면 새로고침: Upbit에서 최신 봉을 받은 뒤 같은 창을 다시 읽는다.
    if (since) set({ marketDataSince: since });
    else marketSyncWanted = true;
    // 진행 중인 실행이 아래 루프에서 새 요청까지 처리한다.
    if (get().loadingMarketData) return;
    set({ loadingMarketData: true });
    try {
      let fetched: string | null;
      do {
        if (marketSyncWanted) {
          marketSyncWanted = false;
          // Best-effort: pull the latest hourly bars from Upbit so the chart
          // reflects current market state. Ignore failure (offline / rate-limit)
          // — we still render whatever's already in the local DB.
          try { await autoUpdateAllMarkets(); } catch { /* offline-safe */ }
        }
        // 화면에 보이는 창(`since` ~ 현재)만 받는다. 전체 이력(6만 봉)을 매시간 받지 않는다.
        fetched = get().marketDataSince;
        set({ marketData: await getMarketData("ETH", "hour", fetched) });
      } while (marketSyncWanted || fetched !== get().marketDataSince);
    } finally {
      set({ loadingMarketData: false });
    }
  },

  loadAllSessionTrades: async () => {
    const ids = get().sessions.map((s) => s.id);
    const results = await Promise.all(
      ids.map(async (id) => [id, await listSessionTrades(id)] as const),
    );
    const map: Record<number, LiveTrade[]> = {};
    for (const [id, trades] of results) map[id] = trades;
    set({ tradesBySession: map });
  },

  loadSessionSignals: async (sessionId, _since) => {
    // Read-only: scheduler is the single writer of signal_log/trades. We
    // just paint whatever it most recently persisted. Fresh sessions show
    // empty until the next hourly cycle — accepted trade-off for removing
    // the dual-cycle race that produced duplicate trade rows.
    try {
      const cached = await getSessionSignalLog(sessionId);
      set((s) => ({
        signalsBySession: { ...s.signalsBySession, [sessionId]: cached },
      }));
    } catch (e) {
      console.warn("loadSessionSignals failed", sessionId, e);
    }
  },

  refreshAll: async () => {
    set({ loading: true });
    try {
      await Promise.all([get().refreshSessions(), get().refreshPresets()]);
    } finally {
      set({ loading: false });
    }
  },

  refreshSessions: async () => {
    const sessions = await listSessions();
    set({ sessions });
  },

  refreshPresets: async () => {
    const presets = await listPresets();
    set({ presets });
  },

  refreshTrades: async (sessionId) => {
    const trades = await listSessionTrades(sessionId);
    set((s) => ({ tradesBySession: { ...s.tradesBySession, [sessionId]: trades } }));
  },

  createSession: async (args) => {
    await apiCreateSession(args);
    await get().refreshSessions();
  },

  startSession: async (id) => {
    await apiStart(id);
    await get().refreshSessions();
  },

  stopSession: async (id) => {
    await apiStop(id);
    await get().refreshSessions();
  },

  deleteSession: async (id) => {
    await apiDelete(id);
    await get().refreshSessions();
    // Drop the deleted session from the hidden set so the array doesn't
    // accumulate stale ids over time.
    set((s) => ({ hiddenSessionIds: s.hiddenSessionIds.filter((x) => x !== id) }));
  },

  setSessionNotifyDiscord: async (id, value) => {
    // optimistic update — 토글 응답성이 중요(체크박스가 즉시 반응).
    const prev = get().sessions;
    set({
      sessions: prev.map((s) => (s.id === id ? { ...s, notify_discord: value } : s)),
    });
    try {
      await apiSetNotifyDiscord(id, value);
    } catch (e) {
      // 롤백 후 에러 재전파.
      set({ sessions: prev });
      throw e;
    }
  },

  setSessionNotifyAccountIds: async (id, accountIds) => {
    const prev = get().sessions;
    set({
      sessions: prev.map((s) =>
        s.id === id ? { ...s, notify_account_ids: accountIds } : s,
      ),
    });
    try {
      await apiSetNotifyAccountIds(id, accountIds);
    } catch (e) {
      set({ sessions: prev });
      throw e;
    }
  },

  toggleSessionVisibility: (id) => {
    set((s) => ({
      hiddenSessionIds: s.hiddenSessionIds.includes(id)
        ? s.hiddenSessionIds.filter((x) => x !== id)
        : [...s.hiddenSessionIds, id],
    }));
  },

  setAllSessionsVisible: (visible) => {
    if (visible) {
      set({ hiddenSessionIds: [] });
    } else {
      set((s) => ({ hiddenSessionIds: s.sessions.map((x) => x.id) }));
    }
  },

  clearLogs: () => set({ logLines: [] }),

  deletePreset: async (id) => {
    await apiDeletePreset(id);
    await get().refreshPresets();
  },

  toggleSessionMode: async (id, mode, upbitAccountId) => {
    await apiToggleMode(id, mode, upbitAccountId);
    await get().refreshSessions();
  },

  emergencyStopAllReal: async () => {
    const ids = await apiEmergencyStop();
    await get().refreshSessions();
    return ids;
  },

  subscribeEvents: async () => {
    const unsubs: Array<() => void> = [];

    // Tauri session events (same as before)
    if ("__TAURI_INTERNALS__" in window) {
      const { listen } = await import("@tauri-apps/api/event");
      const u1 = await listen<{ session_id?: number }>("session:update", (e) => {
        get().refreshSessions();
        // The hourly cycle has rolled in a fresh candle and a new signal_log
        // entry. Refresh marketData too so the strip can paint the new bar —
        // otherwise marketData stays frozen at mount time and signal
        // transitions occurring after mount have no candle slot to colour.
        get().loadMarketData();
        // Pull the freshly persisted trades so candle markers update in the
        // same paint. Scheduler is now the single writer (see loadSessionSignals
        // — refresh_session_cycle was removed to eliminate the dual-cycle
        // race that duplicated paper trade rows).
        get().loadAllSessionTrades();
        const sid = e.payload?.session_id;
        if (sid != null) get().loadSessionSignals(sid, "");
      });
      const u2 = await listen<{ session_id: number }>("session:log", (e) => {
        console.debug("session:log", e.payload);
      });

      // 로그 파일이 durable한 원본 — 먼저 tail로 시딩한 뒤 스트림을 붙인다.
      // 순서가 중요: 반대로 하면 시딩 결과가 스트림으로 받은 줄을 덮어쓴다.
      // 페이지를 떠나 있는 동안 쌓인 줄도 이 시딩에서 함께 채워진다.
      try {
        set({ logLines: await getRecentLiveLogs(MAX_LOG_LINES) });
      } catch (e) {
        console.warn("getRecentLiveLogs failed", e);
      }
      const u3 = await listen<string>("live:log", (e) => {
        set((s) => {
          const next = [...s.logLines, e.payload];
          return { logLines: next.length > MAX_LOG_LINES ? next.slice(-MAX_LOG_LINES) : next };
        });
      });
      unsubs.push(u1, u2, u3);
    }

    // Market ticks (Tauri event OR SSE fallback)
    const unsubTicks = await subscribeTicks((tick) => {
      set((s) => ({ ticks: { ...s.ticks, [tick.market]: tick } }));
    });
    unsubs.push(unsubTicks);

    return () => { unsubs.forEach((fn) => fn()); };
  },
}));

/// Derive current equity and unrealized P/L for a session using the latest tick.
/// baseEquity = "Start 시점 자본 × (1 + live_return)" — 사용자가 실제 라이브로
/// 운용한 결과 자본만 반영. (백엔드의 current_equity는 since~now 통합이라
/// baseline+live가 섞여 있어 화면에 그대로 쓰면 "Live=0%인데 Equity=+800%" 같은
/// 모순이 발생함. live_return 기반으로 통일해 모든 컬럼이 같은 시간축을 가짐.)
/// holding 중에는 baseEquity 전체가 코인으로 변환된 것으로 보고 가격 비율을 적용.
export function deriveSessionPnl(session: LiveSession, tick: TickData | undefined) {
  const baseEquity = session.initial_capital * (1 + (session.live_return ?? 0) / 100);
  // 숏(V15-ML 페이퍼): 빌린 수량이 고정이라 미실현 손익 = 수량 × (진입가 − 현재가).
  // 수량은 초기 자본 기준으로 잡혀 있으므로 현재 자산 규모로 환산한다.
  if (session.current_position === "short" && tick != null
      && session.current_buy_price != null && session.current_buy_price > 0
      && session.current_buy_volume != null && session.initial_capital > 0) {
    const pnl = session.current_buy_volume * (session.current_buy_price - tick.price)
      * (baseEquity / session.initial_capital);
    const currentEquity = baseEquity + pnl;
    return {
      currentEquity,
      unrealizedPnl: pnl,
      unrealizedPnlPct: baseEquity > 0 ? (pnl / baseEquity) * 100 : 0,
      pnlPctSinceStart: currentEquity / session.initial_capital * 100 - 100,
    };
  }
  if (session.current_position !== "holding" || tick == null
      || session.current_buy_price == null || session.current_buy_price <= 0) {
    return {
      currentEquity: baseEquity,
      unrealizedPnl: 0,
      unrealizedPnlPct: 0,
      pnlPctSinceStart: baseEquity / session.initial_capital * 100 - 100,
    };
  }
  const ratio = tick.price / session.current_buy_price;
  const currentEquity = baseEquity * ratio;
  return {
    currentEquity,
    unrealizedPnl: baseEquity * (ratio - 1),
    unrealizedPnlPct: (ratio - 1) * 100,
    pnlPctSinceStart: currentEquity / session.initial_capital * 100 - 100,
  };
}
