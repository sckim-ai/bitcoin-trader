import { create } from "zustand";
import type { ParetoSolution } from "../types";
import type { OptimizationRunSummary, OptimizationGenerationView, HoldoutMetrics } from "../lib/api";

export interface GenerationEvent {
  run_id: number;
  generation: number;
  total_generations: number;
  best_return: number;
  best_win_rate: number;
  front_size: number;
  front: ParetoSolution[];
}

export interface CompletionEvent {
  run_id: number;
  status: string;
  generations_run: number;
  final_front_size: number;
  elapsed_ms: number;
  error?: string | null;
}

interface OptimizationState {
  // Config inputs (persisted so tab switches keep user's tuning)
  selectedStrategy: string;
  market: string;
  timeframe: string;
  since: string;
  until: string;
  populationSize: number;
  generations: number;
  crossoverRate: number;
  mutationRate: number;
  /// 조기 종료 세대 수 (0 = 끔)
  patience: number;
  selectedObjectives: string[];
  minWinRate: number;
  minTrades: number;
  minReturn: number;
  /// 체결 슬리피지(편도, %) — 최적화·Holdout 평가에서 수수료에 더한다
  slippage: number;
  /// 숏(코인빌리기 공매도)을 탐색에 포함 — 숏을 지원하는 전략(V15-ML)에만 영향
  allowShort: boolean;
  /// 숏을 포함할 때 평가에 쓰는 숏 규모(자금 대비, 0.1 ~ 0.837). 탐색하지 않고 이 값으로 고정
  shortSize: number;
  /// Out-of-sample window. Used for post-hoc overfitting checks via
  /// `evaluate_holdout`, and — when an `oos_` objective is selected — sent to
  /// the optimizer as `oos_since`/`oos_until` so NSGA-II scores against it
  /// directly (at which point it is no longer a clean holdout).
  holdoutSince: string;
  holdoutUntil: string;

  // Runtime
  running: boolean;
  currentRunId: number | null;
  progress: GenerationEvent | null;
  /// Lazily populated per-generation cache. When the user loads a past run
  /// we only fetch the latest generation — other generations are inserted
  /// here on demand as the scrub slider visits them.
  genHistory: GenerationEvent[];
  selectedGen: number | null;
  selectedSolution: ParetoSolution | null;
  error: string | null;
  /// True MAX(generation) for the currently loaded run. Drives the scrub
  /// slider's upper bound. `null` during a fresh live run — the in-flight
  /// `progress.total_generations` (the configured target) is used instead.
  maxGeneration: number | null;
  /// 마지막 실행이 Early Stop(개선 정체)으로 목표 세대 전에 끝났는가
  earlyStopped: boolean;
  /// Generation currently being lazy-fetched (slider scrub). Gates the
  /// Pareto chart's placeholder and prevents duplicate in-flight requests.
  scrubLoading: boolean;
  /// OOS metrics for the currently displayed Pareto front, index-aligned with
  /// `displayedEvent.front`. Null until the user clicks Evaluate Holdout;
  /// cleared whenever the displayed generation/run changes (it goes stale).
  holdoutResults: HoldoutMetrics[] | null;
  holdoutLoading: boolean;

  // Recent Runs — cached in the store so tab re-entry is instant. The page
  // still kicks off a background refresh, but users see the last known
  // list immediately instead of an empty table.
  runs: OptimizationRunSummary[];
  runsLoading: boolean;
  /// Which run's full generation history is currently being fetched. Drives
  /// the inline spinner on the Recent Runs row — a run with ~50k saved
  /// solutions can take several seconds to deserialize + IPC-transfer.
  loadingRunId: number | null;

  // Patches & events
  patchConfig: (patch: Partial<OptimizationState>) => void;
  setSelectedObjectives: (o: string[]) => void;
  onGenerationEvent: (ev: GenerationEvent) => void;
  onCompletionEvent: (ev: CompletionEvent) => void;
  startRun: (runId: number) => void;
  setRunning: (b: boolean) => void;
  setSelectedGen: (g: number | null) => void;
  setSelectedSolution: (s: ParetoSolution | null) => void;
  setError: (e: string | null) => void;
  resetRun: () => void;
  /// Seed the view with the latest generation of a past run. Called once by
  /// the Recent Runs "Load" button; further generations are filled in by
  /// `upsertGeneration` as the slider scrubs.
  loadRunLatest: (runId: number, view: OptimizationGenerationView) => void;
  /// Add (or replace) a single generation in the cache. Keeps genHistory
  /// sorted by generation ascending so consumers can assume order.
  upsertGeneration: (runId: number, view: OptimizationGenerationView) => void;
  setScrubLoading: (b: boolean) => void;

  setRuns: (runs: OptimizationRunSummary[]) => void;
  setRunsLoading: (b: boolean) => void;
  setLoadingRunId: (id: number | null) => void;
  setHoldoutResults: (r: HoldoutMetrics[] | null) => void;
  setHoldoutLoading: (b: boolean) => void;
}

function toEvent(runId: number, view: OptimizationGenerationView): GenerationEvent {
  const solutions = sanitizeFront(view.solutions);
  const bestReturn = solutions.reduce(
    (acc, s) => Math.max(acc, s.metrics?.total_return ?? s.objectives[0] ?? 0),
    -Infinity
  );
  const bestWinRate = solutions.reduce(
    (acc, s) => Math.max(acc, s.metrics?.win_rate ?? s.objectives[1] ?? 0),
    -Infinity
  );
  return {
    run_id: runId,
    generation: view.generation,
    total_generations: view.max_generation,
    best_return: Number.isFinite(bestReturn) ? bestReturn : 0,
    best_win_rate: Number.isFinite(bestWinRate) ? bestWinRate : 0,
    // 저장 행은 인구 전체일 수 있다(2026-10-29~) — front 크기는 rank 0만 센다.
    front_size: solutions.filter((s) => s.rank === 0).length,
    front: solutions,
  };
}

const LIVE_HISTORY_LIMIT = 120;

function finite(value: unknown): number {
  return typeof value === "number" && Number.isFinite(value) ? value : 0;
}

function sanitizeRecord(input: Record<string, number> | undefined): Record<string, number> {
  if (!input) return {};
  return Object.fromEntries(Object.entries(input).map(([k, v]) => [k, finite(v)]));
}

function sanitizeSolution(s: ParetoSolution): ParetoSolution {
  return {
    ...s,
    objectives: (s.objectives ?? []).map(finite),
    parameters: sanitizeRecord(s.parameters),
    metrics: sanitizeRecord(s.metrics),
    crowding_distance: finite(s.crowding_distance),
  };
}

function sanitizeFront(front: ParetoSolution[]): ParetoSolution[] {
  return (front ?? []).map(sanitizeSolution);
}

function sanitizeEvent(ev: GenerationEvent): GenerationEvent {
  return {
    ...ev,
    best_return: finite(ev.best_return),
    best_win_rate: finite(ev.best_win_rate),
    front: sanitizeFront(ev.front),
  };
}

export const useOptimizationStore = create<OptimizationState>((set) => ({
  // Sensible defaults matching the legacy V3 context
  selectedStrategy: "V3",
  market: "ETH",
  timeframe: "hour",
  since: "2025-01-01",
  until: "2026-03-31",
  populationSize: 500,
  generations: 500,
  // NSGA-II 표준값. mutationRate = 변수당 변이 확률 (polynomial mutation).
  crossoverRate: 0.9,
  mutationRate: 0.1,
  patience: 50,
  // total_trades는 수익과 충돌해 front를 인구 전체로 부풀린다 → 목적함수 대신 Min Trades 제약으로.
  selectedObjectives: ["total_return", "monthly_p25"],
  minWinRate: 50,
  minTrades: 20,
  minReturn: 0,
  slippage: 0.05,
  allowShort: false,
  shortSize: 0.5,
  holdoutSince: "2026-04-01",
  holdoutUntil: "2026-06-13",

  running: false,
  currentRunId: null,
  progress: null,
  genHistory: [],
  selectedGen: null,
  selectedSolution: null,
  error: null,
  maxGeneration: null,
  earlyStopped: false,
  scrubLoading: false,
  holdoutResults: null,
  holdoutLoading: false,

  runs: [],
  runsLoading: false,
  loadingRunId: null,

  patchConfig: (patch) => set(patch),
  setSelectedObjectives: (o) => set({ selectedObjectives: o }),
  onGenerationEvent: (ev) =>
    set((state) => {
      const safe = sanitizeEvent(ev);
      return {
        progress: safe,
        genHistory: [...state.genHistory, safe].slice(-LIVE_HISTORY_LIMIT),
        selectedGen: safe.generation,
        holdoutResults: null,
      };
    }),
  onCompletionEvent: (ev) =>
    set((state) => {
      // 타임라인 끝을 실제로 돈 세대로 맞춘다 — Early Stop이면 목표(예: 100)보다 짧다.
      const target = state.progress?.total_generations ?? 0;
      return {
        running: false,
        error: ev.status === "error" && ev.error ? ev.error : state.error,
        maxGeneration: ev.generations_run > 0 ? ev.generations_run : state.maxGeneration,
        earlyStopped: ev.status === "completed" && ev.generations_run > 0 && ev.generations_run < target,
      };
    }),
  startRun: (runId) =>
    set({
      currentRunId: runId,
      running: true,
      progress: null,
      genHistory: [],
      selectedGen: null,
      selectedSolution: null,
      error: null,
      maxGeneration: null,
      earlyStopped: false,
      scrubLoading: false,
      holdoutResults: null,
    }),
  setRunning: (b) => set({ running: b }),
  // Changing the displayed generation invalidates any holdout results, which
  // were computed against the previous front.
  setSelectedGen: (g) => set({ selectedGen: g, holdoutResults: null }),
  setHoldoutResults: (r) => set({ holdoutResults: r }),
  setHoldoutLoading: (b) => set({ holdoutLoading: b }),
  setSelectedSolution: (s) => set({ selectedSolution: s }),
  setError: (e) => set({ error: e }),
  resetRun: () =>
    set({
      progress: null,
      genHistory: [],
      selectedGen: null,
      selectedSolution: null,
      currentRunId: null,
      maxGeneration: null,
      earlyStopped: false,
      scrubLoading: false,
      holdoutResults: null,
    }),
  setRuns: (runs) => set({ runs }),
  setRunsLoading: (b) => set({ runsLoading: b }),
  setLoadingRunId: (id) => set({ loadingRunId: id }),
  setScrubLoading: (b) => set({ scrubLoading: b }),

  loadRunLatest: (runId, view) => {
    if (view.solutions.length === 0) return;
    const event = toEvent(runId, view);
    set({
      currentRunId: runId,
      progress: event,
      genHistory: [event],
      selectedGen: event.generation,
      selectedSolution: null,
      running: false,
      maxGeneration: view.max_generation,
      earlyStopped: false,
      scrubLoading: false,
      holdoutResults: null,
    });
  },

  upsertGeneration: (runId, view) => {
    const event = toEvent(runId, view);
    set((state) => {
      // Late-arriving fetch after the user switched runs — drop silently
      // so we don't pollute the new run's cache.
      if (state.currentRunId !== runId) return {};
      const filtered = state.genHistory.filter((e) => e.generation !== event.generation);
      filtered.push(event);
      filtered.sort((a, b) => a.generation - b.generation);
      return {
        genHistory: filtered,
        // Promote to progress only if this is the currently selected gen —
        // otherwise a background scrub fetch shouldn't steal the active view.
        progress: state.selectedGen === event.generation ? event : state.progress,
        scrubLoading: false,
      };
    });
  },
}));
