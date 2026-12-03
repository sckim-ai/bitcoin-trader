import { create } from "zustand";
import type {
  SelectRule,
  WalkforwardConfig,
  WalkforwardDoneEvent,
  WalkforwardProgressEvent,
  WalkforwardRunDetail,
  WalkforwardRunSummary,
} from "../types";
import {
  cancelWalkforward,
  getWalkforwardRun,
  listWalkforwardRuns,
  onWalkforwardEvent,
  startWalkforward,
} from "../lib/api";
import { reconcileRunning } from "../lib/walkforwardStats";
import { useSimulationStore } from "./simulationStore";

/** 설정 패널의 선택지. config는 여기서 파생한다. */
export interface WalkforwardOpts {
  strategies: string[];
  /** cum = 2020-01~ 누적, 24/12 = 최근 N개월 롤링 */
  learn: "cum" | 24 | 12;
  oos: 0 | 6;
  /** 재설정 주기(개월). 0 = 재설정 안 함 (운용 기간 전체 1구간) */
  reset: 0 | 1 | 3 | 6;
  deployStart: string;
  repeats: number;
  select: SelectRule;
  /** 비용 선택: 0.1% → 슬리피지 0.0005, 0.2% → 0.0015 */
  slippage: number;
  popGen: [number, number];
  /** 숏 포함(1) / 미포함(0) — V15-ML에만 영향 */
  allowShort: 0 | 1;
  /** 숏을 포함할 때 평가에 쓰는 숏 규모(자금 대비, 0.1 ~ 0.837). 탐색하지 않고 이 값으로 고정 */
  shortSize: number;
}

const BASE_OBJECTIVES = ["total_return", "max_drawdown", "monthly_median"];
const OOS_OBJECTIVES = ["total_return", "oos_return"];

const firstOfMonth = () => {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-01`;
};

export const monthsBetween = (from: string, to: string) => {
  const [fy, fm] = from.split("-").map(Number);
  const [ty, tm] = to.split("-").map(Number);
  return Math.max(1, (ty - fy) * 12 + (tm - fm));
};

export function buildConfig(o: WalkforwardOpts, market: string): WalkforwardConfig {
  const end = firstOfMonth();
  const objectives = o.oos > 0 ? OOS_OBJECTIVES : BASE_OBJECTIVES;
  return {
    strategies: o.strategies,
    market,
    deploy_start: o.deployStart,
    end,
    train_months: o.learn === "cum" ? 24 : o.learn,
    anchor: o.learn === "cum" ? "2020-01-01" : null,
    oos_months: o.oos,
    test_months: o.reset === 0 ? monthsBetween(o.deployStart, end) : o.reset,
    repeats: o.repeats,
    optimizer: {
      population_size: o.popGen[0],
      generations: o.popGen[1],
      crossover_rate: 0.9,
      mutation_rate: 0.1,
      objectives,
      min_win_rate: 0,
      min_trades: 0,
      min_return: 0,
      patience: 30,
      slippage: o.slippage,
      allow_short: o.allowShort === 1,
      short_size: o.shortSize ?? DEFAULT_OPTS.shortSize,
    },
    min_trades_per_year: 1,
    select: o.select,
    slippage: o.slippage,
    warmup_days: 240,
  };
}

const DEFAULT_OPTS: WalkforwardOpts = {
  strategies: ["V9-BB"],
  learn: "cum",
  oos: 0,
  reset: 3,
  deployStart: "2022-07-01",
  repeats: 6,
  select: "median",
  slippage: 0.0005,
  popGen: [100, 100],
  allowShort: 0,
  shortSize: 0.5,
};

interface WalkforwardState {
  opts: WalkforwardOpts;
  config: WalkforwardConfig;
  running: boolean;
  progress: WalkforwardProgressEvent | null;
  runId: number | null;
  /** 실행 중인 run (이벤트 필터용). start() 응답 전에는 null */
  activeRunId: number | null;
  detail: WalkforwardRunDetail | null;
  runs: WalkforwardRunSummary[];
  error: string | null;
  setOpts: (patch: Partial<WalkforwardOpts>) => void;
  start: () => Promise<void>;
  cancel: () => Promise<void>;
  load: (id: number) => Promise<void>;
  refreshList: () => Promise<void>;
  /** DB 기록과 running 플래그를 맞춘다 (페이지 재진입·새로고침 후, cancel 실패 시) */
  reconcile: () => Promise<void>;
  /** wf:progress / wf:done 구독. 반환값은 해제 함수. */
  subscribe: () => Promise<() => void>;
}

type WfEvent = { kind: "progress"; e: WalkforwardProgressEvent } | { kind: "done"; e: WalkforwardDoneEvent };
/** start() 응답(run_id) 전에 도착한 이벤트 */
let pendingStart = false;
let buffered: WfEvent[] = [];

const derive = (opts: WalkforwardOpts) => buildConfig(opts, useSimulationStore.getState().market);

export const useWalkforwardStore = create<WalkforwardState>((set, get) => ({
  opts: DEFAULT_OPTS,
  config: derive(DEFAULT_OPTS),
  running: false,
  progress: null,
  runId: null,
  activeRunId: null,
  detail: null,
  runs: [],
  error: null,

  setOpts: (patch) => {
    const merged = { ...get().opts, ...patch };
    // OOS 사용 시 목적함수·해 선택이 정해진다. 해제하면 기본값 복원.
    if (patch.oos !== undefined && patch.oos !== get().opts.oos) {
      merged.select = patch.oos > 0 ? "balanced" : DEFAULT_OPTS.select;
    }
    set({ opts: merged, config: derive(merged) });
  },

  start: async () => {
    const config = derive(get().opts);
    set({ config, running: true, error: null, progress: null, detail: null, activeRunId: null });
    pendingStart = true;
    buffered = [];
    try {
      const runId = await startWalkforward(config);
      pendingStart = false;
      set({ runId, activeRunId: runId });
      const replay = buffered.filter((b) => b.e.run_id === runId);
      buffered = [];
      replay.forEach((b) => handle(b));
    } catch (e) {
      pendingStart = false;
      buffered = [];
      set({ running: false, error: e instanceof Error ? e.message : String(e) });
    }
  },

  cancel: async () => {
    try {
      // false = 백엔드에 실행 중인 검증이 없다 → 스토어 상태가 어긋난 것이므로 DB 기준으로 맞춘다
      if (!(await cancelWalkforward())) await get().reconcile();
    } catch (e) {
      set({ error: e instanceof Error ? e.message : String(e) });
    }
  },

  reconcile: async () => {
    await get().refreshList();
    if (pendingStart) return;
    const { runs, running, activeRunId } = get();
    const r = reconcileRunning(runs, running);
    if (r.kind === "resume") {
      set({ running: true, runId: r.id, activeRunId: r.id });
    } else if (r.kind === "finish") {
      set({ running: false });
      if (activeRunId != null) await get().load(activeRunId);
    }
  },

  load: async (id) => {
    try {
      const detail = await getWalkforwardRun(id);
      // 불러오는 사이 새 실행이 시작됐으면 덮어쓰지 않는다
      if (get().running) return;
      set({ detail, runId: id });
    } catch (e) {
      set({ error: e instanceof Error ? e.message : String(e) });
    }
  },

  refreshList: async () => {
    try {
      set({ runs: await listWalkforwardRuns() });
    } catch { /* silent */ }
  },

  subscribe: async () => {
    const offs = await Promise.all([
      onWalkforwardEvent<WalkforwardProgressEvent>("wf:progress", (e) => handle({ kind: "progress", e })),
      onWalkforwardEvent<WalkforwardDoneEvent>("wf:done", (e) => handle({ kind: "done", e })),
    ]);
    return () => offs.forEach((off) => off());
  },
}));

/** 현재 실행(run_id)의 이벤트만 반영. run_id를 아직 모르면 버퍼에 쌓았다가 start() 응답 후 재생. */
function handle(ev: WfEvent) {
  const { activeRunId, running } = useWalkforwardStore.getState();
  if (pendingStart) {
    buffered.push(ev);
    return;
  }
  if (!running || ev.e.run_id !== activeRunId) return;
  const { setState, getState } = useWalkforwardStore;
  if (ev.kind === "progress") {
    setState({ progress: ev.e });
    return;
  }
  setState({ running: false, error: ev.e.status === "failed" ? ev.e.error ?? "실패" : null });
  void getState().load(ev.e.run_id);
  void getState().refreshList();
}
