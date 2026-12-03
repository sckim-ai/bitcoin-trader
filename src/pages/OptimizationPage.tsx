import { Fragment, useEffect, useMemo } from "react";
import {
  cancelOptimization,
  deleteOptimizationRun,
  getOptimizationRunGeneration,
  getOptimizationStatus,
  listOptimizationRuns,
  listStrategies,
  startOptimization,
  evaluateHoldout,
  type HoldoutMetrics,
  type OptimizationRunSummary,
} from "../lib/api";
import { useSimulationStore } from "../stores/simulationStore";
import { useOptimizationStore } from "../stores/optimizationStore";
import ParetoChart from "../components/charts/ParetoChart";
import HoldoutScatter from "../components/charts/HoldoutScatter";
import { Card, CardContent, CardHeader } from "../components/ui/Card";
import { Button } from "../components/ui/Button";
import { Input } from "../components/ui/Input";
import { NumberInput } from "../components/ui/NumberInput";
import { Select } from "../components/ui/Select";
import { Badge } from "../components/ui/Badge";
import { CalendarClock, CircleHelp, Download, FlaskConical, History, Play, Rocket, Square, Trash2 } from "lucide-react";
import type { ParetoSolution, StrategyInfo } from "../types";
import { useNavigate } from "react-router-dom";
import { useState } from "react";
import { confirmDialog } from "../components/ui/ConfirmDialog";

// Every metric the NSGA-II evaluator produces — shown as a column in the
// Solutions table regardless of which were selected as objectives. Keys
// must match the keys the backend writes into `Individual::metrics`.
// 세대별 holdout 지표에는 이웃 강건성(robust_*)이 없다 — Evaluate Holdout 결과에만 있음.
type HoldoutRow = Pick<HoldoutMetrics, "total_return" | "win_rate" | "total_trades"> & Partial<HoldoutMetrics>;

// desc = 칩/헤더 툴팁(한 줄), formula = 계산 정의, use = 용도·주의 — Objectives 도움말 패널이 이 표를 그대로 렌더.
interface MetricDef {
  key: string;
  label: string;
  minimize?: boolean;
  group: "기본" | "OOS" | "균형";
  desc: string;
  formula: string;
  use: string;
}

const ALL_METRICS: MetricDef[] = [
  {
    key: "total_return", label: "Total Return", group: "기본",
    desc: "학습 구간 누적 수익률(%) — 수수료·미청산 포지션 포함",
    formula: "봉마다 (보유 시 가격 변화율 − 진입·청산 봉 수수료)를 복리로 곱한 값 − 1. 기간 끝에 들고 있는 포지션의 평가손익도 포함.",
    use: "가장 직접적인 성과 지표. 단독으로 쓰면 몇 건의 대박 거래나 특정 구간에 맞춘 해가 잘 뽑힌다 → Monthly P25 / Max Drawdown과 함께.",
  },
  {
    key: "win_rate", label: "Win Rate", group: "기본",
    desc: "청산 거래 중 이익 거래 비율(%) — 수수료 차감 전",
    formula: "pnl > 0인 청산 거래 수 ÷ 전체 청산 거래 수 × 100. pnl = (매도가 − 매수가) ÷ 매수가 (수수료 미반영).",
    use: "작은 이익을 자주 확정하는 해를 선호하게 된다. 손익비를 무시하므로 수익과 충돌하기 쉬움. 하한은 Min Win Rate 제약으로 거는 편이 낫다.",
  },
  {
    key: "profit_factor", label: "Profit Factor", group: "기본",
    desc: "이익 거래 합 ÷ 손실 거래 합 (거래 단위, 비복리)",
    formula: "Σ(이익 거래 pnl) ÷ Σ|손실 거래 pnl|. 손실 거래가 0건이면 무한대 → 저장 시 0으로 기록됨.",
    use: "1 초과면 이익이 손실보다 큼. 거래 수가 적으면 쉽게 부풀고, 손실 0건 해는 오히려 0이 되므로 Min Trades와 함께 쓸 것.",
  },
  {
    key: "sharpe_ratio", label: "Sharpe Ratio", group: "기본",
    desc: "봉 수익률 평균 ÷ 표준편차 × √8760 (시간봉 연환산)",
    formula: "전략의 봉별 수익률(무보유 봉은 0) 평균 ÷ 표준편차 × √(365×24). 무위험 수익률 0 가정.",
    use: "변동성 대비 수익. 쉬는 봉(0%)이 많을수록 평균이 희석된다. 시간봉 기준으로 환산하므로 일·주봉 데이터에서는 값의 절대 크기를 비교하지 말 것.",
  },
  {
    key: "sortino_ratio", label: "Sortino Ratio", group: "기본",
    desc: "봉 수익률 평균 ÷ 하방 편차 × √8760",
    formula: "봉별 수익률 평균 ÷ √(음수 봉 수익률² 평균) × √(365×24). 하락 변동성만 위험으로 본다.",
    use: "상승 변동성은 벌점 없이 손실 변동성만 줄이려 할 때. 음수 봉이 1개 이하면 0.",
  },
  {
    key: "total_trades", label: "Total Trades", group: "기본",
    desc: "학습 구간 청산 거래 수",
    formula: "청산된(매수→매도 완료) 거래의 개수. 기간 끝 미청산 포지션은 제외.",
    use: "⚠ 목적함수로 최대화하면 수익과 정면 충돌해 front가 인구 전체로 퍼지고 과매매를 유도한다. 표본 확보 용도라면 Min Trades 제약으로 쓸 것.",
  },
  {
    key: "max_drawdown", label: "Max Drawdown", minimize: true, group: "기본",
    desc: "봉 단위 자산곡선의 최대 고점 대비 낙폭(%) — 작을수록 좋음",
    formula: "누적 자산의 직전 최고점 대비 하락률 (고점 − 현재) ÷ 고점의 최댓값. 내부적으로 부호를 뒤집어 최대화한다.",
    use: "수익 지표와 짝지어 위험 대비 수익의 front를 얻는 표준 조합(예: Total Return ↑ + Max Drawdown ↓).",
  },
  {
    key: "oos_return", label: "OOS Return", group: "OOS",
    desc: "OOS 구간 누적 수익률(%) — 선택 시 OOS 구간을 최적화에 사용",
    formula: "Total Return과 같은 계산을 OOS 구간에서 무포지션 상태부터 별도로 시뮬레이션한 값.",
    use: "두 구간에서 통하는 해를 찾지만 OOS가 더 이상 검증용이 아니게 된다. Total Return과 함께 최대화하면 front가 반비례로 펼쳐지기 쉬움 → IS∧OOS Min /mo 권장. 실행 시간 약 2배.",
  },
  {
    key: "oos_win_rate", label: "OOS Win Rate", group: "OOS",
    desc: "OOS 구간 승률(%)",
    formula: "Win Rate와 같은 계산을 OOS 구간에서 수행.",
    use: "OOS 구간 안정성 확인용. Min Win Rate 제약은 OOS에도 같은 값으로 적용된다.",
  },
  {
    key: "oos_min_monthly", label: "IS∧OOS Min /mo", group: "균형",
    desc: "min(IS 월환산 수익, OOS 월환산 수익)(%) — 약한 쪽을 키움",
    formula: "각 구간 수익률을 30.44일 기준 월 복리로 환산: (1 + R)^(30.44 ÷ 일수) − 1. 두 값 중 작은 쪽.",
    use: "IS·OOS 수익을 '균형 있게' 함께 올리는 단일 목적함수. 구간 길이가 달라도 공정하게 비교된다. OOS 날짜 필요, 실행 시간 약 2배.",
  },
  {
    key: "monthly_p25", label: "Monthly P25", group: "균형",
    desc: "학습 구간 월별 수익률의 하위 25% 값(%) — 나쁜 달 방어",
    formula: "학습 구간을 UTC 달력 월로 나눠, 그 달에 청산된 거래의 순수익((1+pnl)(1−수수료)² 복리)을 월 수익률로 계산. 거래 없는 달은 0%. 정렬 후 25% 분위(nearest-rank).",
    use: "특정 달 하나에 대박을 맞춘 해를 불리하게 만드는 핵심 균형 지표. 추가 시뮬레이션 비용 없음. 월이 적으면(예: 3개월) 분위가 거칠어진다.",
  },
  {
    key: "monthly_median", label: "Monthly Median", group: "균형",
    desc: "학습 구간 월별 수익률의 중앙값(%)",
    formula: "Monthly P25와 같은 월별 수익률의 50% 분위.",
    use: "'평범한 달'의 수익. 이상치에 강한 대표 수익률로 Monthly P25와 짝지어 쓰기 좋다.",
  },
  {
    key: "monthly_positive", label: "Monthly Win%", group: "균형",
    desc: "수익이 양수인 달의 비율(%)",
    formula: "월별 수익률 > 0인 달 수 ÷ 전체 달 수 × 100. 거래 없는 달(0%)은 양수가 아님.",
    use: "꾸준함 지표. 값이 이산적(달 수에 따라 몇 단계뿐)이라 단독 목적함수보다 보조로.",
  },
];

/** 숏(코인빌리기 공매도)을 지원하는 전략 — 이 전략에서만 "숏 포함" 설정을 보여 준다. */
const SHORT_STRATEGIES = ["V15-ML"];

export default function OptimizationPage() {
  const navigate = useNavigate();
  const applyOptimizedParams = useSimulationStore((s) => s.applyOptimizedParams);

  const {
    selectedStrategy,
    market,
    timeframe,
    since,
    until,
    populationSize,
    generations,
    crossoverRate,
    mutationRate,
    patience,
    selectedObjectives,
    minWinRate,
    minTrades,
    minReturn,
    slippage,
    allowShort,
    shortSize,
    holdoutSince,
    holdoutUntil,
    holdoutResults,
    holdoutLoading,
    setHoldoutResults,
    setHoldoutLoading,
    running,
    progress,
    genHistory,
    selectedGen,
    selectedSolution,
    error,
    currentRunId,
    runs,
    runsLoading,
    loadingRunId,
    setLoadingRunId,
    maxGeneration,
    earlyStopped,
    scrubLoading,
    setScrubLoading,
    patchConfig,
    setSelectedObjectives,
    startRun,
    setRunning,
    setSelectedGen,
    setSelectedSolution,
    setError,
    loadRunLatest,
    upsertGeneration,
    resetRun,
    setRuns,
    setRunsLoading,
  } = useOptimizationStore();

  const [strategies, setStrategies] = useState<StrategyInfo[]>([]);

  useEffect(() => {
    listStrategies(market).then(setStrategies).catch(() => {});
    refreshRuns();
    getOptimizationStatus().then((st) => {
      if (st.running) setRunning(true);
    }).catch(() => {});
  }, [market, setRunning]);

  // Cached `runs` from the store are shown immediately on tab re-entry;
  // the background fetch then refreshes them without blocking the UI.
  const refreshRuns = async () => {
    setRunsLoading(true);
    try {
      setRuns(await listOptimizationRuns(null));
    } catch {
      /* silent */
    } finally {
      setRunsLoading(false);
    }
  };

  // When a completion event arrives (running → false), refresh run list.
  useEffect(() => {
    if (!running) refreshRuns();
  }, [running]);

  const launchRun = async (continuePrevious: boolean) => {
    setError(null);
    try {
      const runId = await startOptimization(selectedStrategy, market, timeframe, {
        population_size: populationSize,
        generations,
        crossover_rate: crossoverRate,
        mutation_rate: mutationRate,
        patience,
        objectives: selectedObjectives,
        min_win_rate: minWinRate,
        min_trades: minTrades,
        min_return: minReturn,
        slippage: slippage / 100,
        allow_short: allowShort && SHORT_STRATEGIES.includes(selectedStrategy),
        short_size: shortSize,
        since: `${since}T00:00:00Z`,
        until: `${until}T23:59:59Z`,
        // `oos_` 목적함수가 있으면 최적화에 쓰고, 없으면 세대마다 front의 holdout 평가에 쓴다.
        oos_since: holdoutSince ? `${holdoutSince}T00:00:00Z` : null,
        oos_until: holdoutUntil ? `${holdoutUntil}T23:59:59Z` : null,
        continue_previous: continuePrevious,
      });
      startRun(runId);
    } catch (e) {
      setError(String(e));
    }
  };
  const handleRun = () => launchRun(false);
  const handleContinue = () => launchRun(true);

  const handleCancel = async () => {
    try {
      await cancelOptimization();
    } catch (e) {
      setError(String(e));
    }
  };

  // Seed the viewer with just the run's latest generation (sub-second
  // initial response even for 250k-row runs). Earlier generations are
  // fetched on demand by the scrub effect below. Also rehydrate the config
  // form from the run row so a follow-up "Apply → Simulation" carries
  // that run's original context instead of the stale dropdown values.
  const handleLoadRun = async (run: OptimizationRunSummary) => {
    if (loadingRunId !== null) return;
    setLoadingRunId(run.id);
    try {
      const view = await getOptimizationRunGeneration(run.id, null);
      if (view.solutions.length === 0) {
        setError("No stored generations for that run.");
        return;
      }
      let c: Partial<{ market: string; timeframe: string; since: string; until: string; allow_short: boolean; short_size: number }> = {};
      if (run.constraints) {
        try { c = JSON.parse(run.constraints); } catch { /* legacy row */ }
      }
      patchConfig({
        selectedStrategy: run.strategy_key,
        ...(c.market ? { market: c.market } : {}),
        ...(c.timeframe ? { timeframe: c.timeframe } : {}),
        ...(c.since ? { since: c.since.slice(0, 10) } : {}),
        ...(c.until ? { until: c.until.slice(0, 10) } : {}),
        allowShort: c.allow_short === true,
        // 숏 규모 입력이 생기기 전의 실행은 0.5로 평가했다
        shortSize: c.short_size ?? 0.5,
      });
      loadRunLatest(run.id, view);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoadingRunId(null);
    }
  };

  // Lazy-fetch a generation when the slider scrubs to one that's not in the
  // cache. Debounced so dragging through N intermediate gens doesn't fire
  // N requests — only the settled position fetches.
  useEffect(() => {
    if (running) return; // live runs stream gens via event, no fetch needed
    if (currentRunId === null || selectedGen === null) return;
    if (genHistory.some((e) => e.generation === selectedGen)) return;

    const runId = currentRunId;
    const gen = selectedGen;
    setScrubLoading(true);
    const timer = setTimeout(async () => {
      try {
        const view = await getOptimizationRunGeneration(runId, gen);
        upsertGeneration(runId, view);
        // 세대는 샘플링 저장(약 50개 시점)이라 백엔드가 가장 가까운 저장 세대로
        // 스냅해 돌려준다 → 슬라이더도 그 세대로 맞춰 재요청 루프를 막는다.
        if (view.generation !== gen) setSelectedGen(view.generation);
      } catch (e) {
        setError(String(e));
        setScrubLoading(false);
      }
    }, 180);

    return () => clearTimeout(timer);
  }, [selectedGen, currentRunId, running, genHistory, upsertGeneration, setSelectedGen, setScrubLoading, setError]);

  const handleDeleteRun = async (run: OptimizationRunSummary) => {
    if (run.status === "running") {
      setError("Cannot delete a currently-running optimization.");
      return;
    }
    const ok = await confirmDialog({
      title: "Optimization Run 삭제",
      severity: "danger",
      confirmLabel: "삭제",
      body: (
        <div className="space-y-2">
          <p>
            <Badge variant="amber">#{run.id}</Badge>{" "}
            <span className="text-zinc-300">{run.strategy_key}</span>
            <span className="text-zinc-500"> · </span>
            <span className="text-zinc-300 font-data">
              {run.population_size}×{run.generations}
            </span>
          </p>
          <p className="text-xs text-zinc-500">
            저장된 모든 generation 이 영구 삭제되며, 되돌릴 수 없습니다.
          </p>
        </div>
      ),
    });
    if (!ok) return;
    try {
      await deleteOptimizationRun(run.id);
      // If this was the loaded run, clear the on-screen history so stale
      // solutions don't linger after the source data has been dropped.
      if (currentRunId === run.id) {
        resetRun();
      }
      await refreshRuns();
    } catch (e) {
      setError(String(e));
    }
  };

  const handleApplyToSimulation = (s: ParetoSolution, tab?: "period") => {
    applyOptimizedParams({
      strategy: selectedStrategy,
      market,
      timeframe,
      since,
      until,
      params: s.parameters,
    });
    navigate(tab ? `/simulation?tab=${tab}` : "/simulation");
  };

  const handleExportCsv = () => {
    const shown = shownFront;
    if (shown.length === 0) return;
    const paramKeys = Array.from(new Set(shown.flatMap((s) => Object.keys(s.parameters)))).sort();
    const header = [
      ...ALL_METRICS.map((m) => m.key),
      "rank",
      "crowding_distance",
      ...paramKeys,
    ];
    const rows = shown.map((s) => [
      ...ALL_METRICS.map((m) => {
        const v = metricValue(s, m.key);
        return v !== null ? v.toFixed(6) : "";
      }),
      String(s.rank),
      Number.isFinite(s.crowding_distance) ? s.crowding_distance.toFixed(6) : "Inf",
      ...paramKeys.map((k) => String(s.parameters[k] ?? "")),
    ]);
    const csv = [header.join(","), ...rows.map((r) => r.join(","))].join("\n");
    const blob = new Blob([csv], { type: "text/csv" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `pareto_gen${displayedEvent?.generation ?? 0}.csv`;
    a.click();
    URL.revokeObjectURL(url);
  };

  const displayedEvent = useMemo(() => {
    if (selectedGen === null) return progress;
    return genHistory.find((e) => e.generation === selectedGen) ?? progress;
  }, [selectedGen, genHistory, progress]);

  // 표시할 해 — 백엔드는 인구 전체를 보내고 Pareto front는 rank 0(이전 run은 front만 저장됨).
  // 차트·테이블·holdout(index 정렬)은 모두 이 배열 기준.
  const [paretoOnly, setParetoOnly] = useState(false);
  const shownFront = useMemo(() => {
    const all = displayedEvent?.front ?? [];
    return paretoOnly ? all.filter((s) => s.rank === 0) : all;
  }, [displayedEvent, paretoOnly]);
  const paretoCount = (displayedEvent?.front ?? []).filter((s) => s.rank === 0).length;

  // Re-backtest the currently displayed front on the holdout window. Results
  // are index-aligned with `displayedEvent.front` — the backend returns them
  // in the same order the params were sent.
  const handleEvaluateHoldout = async () => {
    const front = shownFront;
    if (front.length === 0) return;
    setHoldoutLoading(true);
    setError(null);
    try {
      const results = await evaluateHoldout(
        selectedStrategy,
        market,
        timeframe,
        holdoutSince ? `${holdoutSince}T00:00:00Z` : null,
        holdoutUntil ? `${holdoutUntil}T23:59:59Z` : null,
        front.map((s) => s.parameters),
        slippage / 100,
      );
      setHoldoutResults(results);
    } catch (e) {
      setError(String(e));
    } finally {
      setHoldoutLoading(false);
    }
  };

  // front와 index 정렬된 holdout 값 — Evaluate Holdout 결과(이웃 강건성 포함)가 우선, 없으면
  // OOS 목적함수 없는 run에서 백엔드가 세대마다 붙인 `holdout_*` 지표.
  const holdoutRows = useMemo<HoldoutRow[] | null>(() => {
    if (holdoutResults) return holdoutResults;
    const front = shownFront;
    if (!front.some((s) => metricValue(s, "holdout_return") !== null)) return null;
    return front.map((s) => ({
      total_return: metricValue(s, "holdout_return") ?? 0,
      win_rate: metricValue(s, "holdout_win_rate") ?? 0,
      total_trades: metricValue(s, "holdout_trades") ?? 0,
    }));
  }, [holdoutResults, shownFront]);

  // Summary stats over the holdout results — the at-a-glance "is the algorithm
  // overfitting" read. Gap = in-sample return − out-of-sample return.
  const holdoutSummary = useMemo(() => {
    if (!holdoutRows || !displayedEvent) return null;
    const front = shownFront;
    const gaps: number[] = [];
    const oos: number[] = [];
    holdoutRows.forEach((h, i) => {
      const sol = front[i];
      if (!sol) return;
      const inSample = metricValue(sol, "total_return");
      if (inSample === null) return;
      oos.push(h.total_return);
      gaps.push(inSample - h.total_return);
    });
    if (oos.length === 0) return null;
    return { medianOos: median(oos), medianGap: median(gaps) };
  }, [holdoutRows, shownFront]);

  // Pareto 차트 축 — 사용자가 고르기 전(null)에는 1·2번 목적함수를 따른다.
  const [showObjectiveHelp, setShowObjectiveHelp] = useState(false);
  const [chartAxes, setChartAxes] = useState<{ x: string | null; y: string | null }>({ x: null, y: null });
  const axisOf = (key: string) => {
    const m = ALL_METRICS.find((m) => m.key === key);
    return { key, label: m ? `${m.label}${m.minimize ? " ↓" : ""}` : key };
  };
  const chartX = axisOf(chartAxes.x ?? selectedObjectives[0] ?? "total_return");
  const chartY = axisOf(chartAxes.y ?? selectedObjectives[1] ?? (chartX.key === "win_rate" ? "total_return" : "win_rate"));
  const axisOptions = ALL_METRICS.map((m) => ({
    value: m.key,
    label: `${m.label}${selectedObjectives.includes(m.key) ? " ★" : ""}`,
  }));

  // Solutions table sort. Rows keep their original front index `i` because
  // `holdoutResults` is index-aligned with the front. null = original order.
  const [sort, setSort] = useState<{ key: string; desc: boolean } | null>(null);
  const toggleSort = (key: string) =>
    setSort((prev) => (prev?.key === key ? { key, desc: !prev.desc } : { key, desc: true }));
  const sortMark = (key: string) => (sort?.key === key ? (sort.desc ? " ▼" : " ▲") : "");

  // 추천 해 — 워크포워드 벤치마크(Manual/walkforward-benchmark.md)에서 검증된 선택 규칙:
  //   * OOS 목적함수를 쓴 run: min(IS 월환산, OOS 월환산) = `oos_min_monthly` 최대 (balanced)
  //   * OOS 없고 목적함수에 Monthly Median 포함: `monthly_median` 최대 (2026-10-29 V5.1 검증 — P25 선택보다 t +1.95)
  //   * 그 외: `monthly_p25` 최대
  // 제약(현재 입력값)을 만족하는 해 중에서 고르고, 동률이면 total_return. 지표가 없는 과거 run은 미표시.
  const recommendKey = shownFront.some((s) => metricValue(s, "oos_min_monthly") !== null)
    ? "oos_min_monthly"
    : selectedObjectives.includes("monthly_median")
      ? "monthly_median"
      : "monthly_p25";
  const recommendedIdx = useMemo(() => {
    const front = shownFront;
    let best = -1;
    let bestKey: [number, number] = [-Infinity, -Infinity];
    front.forEach((s, i) => {
      const score = metricValue(s, recommendKey);
      const ret = metricValue(s, "total_return") ?? -Infinity;
      if (score === null || s.rank !== 0) return; // 추천은 Pareto front 안에서만
      const ok =
        (metricValue(s, "total_trades") ?? 0) >= minTrades &&
        (metricValue(s, "win_rate") ?? 0) >= minWinRate &&
        ret >= minReturn;
      if (!ok) return;
      if (score > bestKey[0] || (score === bestKey[0] && ret > bestKey[1])) {
        best = i;
        bestKey = [score, ret];
      }
    });
    return best;
  }, [shownFront, minTrades, minWinRate, minReturn, recommendKey]);

  const sortedRows = useMemo(() => {
    const rows = shownFront.map((s, i) => ({ s, i }));
    if (!sort) return rows;
    const value = ({ s, i }: { s: ParetoSolution; i: number }): number | null => {
      const h = holdoutRows?.[i];
      switch (sort.key) {
        case "holdout_return": return h ? h.total_return : null;
        case "holdout_win_rate": return h ? h.win_rate : null;
        case "holdout_trades": return h ? h.total_trades : null;
        case "robust_mean": return h?.robust_mean_return ?? null;
        case "robust_min": return h?.robust_min_return ?? null;
        case "gap": {
          const inSample = metricValue(s, "total_return");
          return h && inSample !== null ? inSample - h.total_return : null;
        }
        case "crowding": return s.crowding_distance;
        default: return metricValue(s, sort.key);
      }
    };
    const dir = sort.desc ? -1 : 1;
    // Missing values ("—") always sink to the bottom regardless of direction.
    return rows.sort((a, b) => {
      const va = value(a);
      const vb = value(b);
      if (va === null || vb === null) return va === vb ? 0 : va === null ? 1 : -1;
      return va === vb ? 0 : (va < vb ? -1 : 1) * dir;
    });
  }, [shownFront, holdoutRows, sort]);

  // OOS objectives feed the holdout window straight into NSGA-II, so it
  // stops being an untouched validation set and the dates become required.
  const oosSelected = selectedObjectives.some((k) => k.startsWith("oos_"));
  const oosDatesMissing = oosSelected && (!holdoutSince || !holdoutUntil);
  // OOS/holdout 구간이 학습 구간과 겹치면 같은 데이터를 두 번 쓰는 누수 (YYYY-MM-DD는 사전순 = 시간순).
  const oosOverlapsTraining =
    !!holdoutSince && !!holdoutUntil && holdoutSince <= until && holdoutUntil >= since;

  // 오늘 기준 권장 설정 — 워크포워드 검증 1위 프로토콜(Manual/strategy-v8-trend-band.md):
  // IS = 30 ~ 6개월 전(24개월), OOS = 최근 6개월(목적함수 Total Return + OOS Return), 매월 재설정.
  // 2026-10-27 지표 워밍업을 고친 뒤 재검증: V9 + IS 24 + OOS 6 + 매월 재설정이 1위.
  // 추세 전략(V8·V9)이면 제약도 맞춘다(승률 20~30%·거래가 적어 기본 Min Trades 20 / Win Rate 50이면 전부 위반).
  // 2026-10-30 검증 방식(P*): 데이터 시작부터 누적 학습 + TR·MDD·Monthly Median, OOS 목적함수 없음 → ★(Median 최대).
  // 최근 6개월은 Holdout 확인용(최적화에 쓰지 않음). 확인 후 Until을 오늘로 바꿔 다시 돌린 해를 운용한다.
  const applyRecommendedSetup = () => {
    patchConfig({
      since: DATA_START,
      until: fmtDate(addDays(monthsAgo(6), -1)),
      holdoutSince: fmtDate(monthsAgo(6)),
      holdoutUntil: fmtDate(new Date()),
      selectedObjectives: ["total_return", "max_drawdown", "monthly_median"],
      crossoverRate: 0.9,
      mutationRate: 0.1,
      patience: 30,
      minTrades: 4,
      minWinRate: 0,
      minReturn: 0,
      populationSize: 100,
      generations: 100,
    });
  };

  const toggleObjective = (key: string) => {
    const next = selectedObjectives.includes(key)
      ? selectedObjectives.filter((k) => k !== key)
      : [...selectedObjectives, key];
    setSelectedObjectives(next);
  };

  const progressPct =
    progress && progress.total_generations > 0
      ? Math.round((progress.generation / progress.total_generations) * 100)
      : 0;

  return (
    <div className="space-y-6 animate-fade-in">
      <div className="flex items-center gap-3 flex-wrap">
        <h1 className="text-xl font-semibold text-zinc-100">NSGA-II Optimization</h1>
        <Badge variant="blue">{market} / {timeframe}</Badge>
        {running && (
          <Badge variant="amber">
            Gen {progress?.generation ?? 0}/{progress?.total_generations ?? generations} · {progressPct}%
          </Badge>
        )}
      </div>

      {/* Config form */}
      <Card>
        <CardContent>
          <div className="flex flex-wrap items-center gap-3 mb-4">
            <Button
              size="sm"
              variant="secondary"
              onClick={applyRecommendedSetup}
              disabled={running}
              title="IS = 데이터 시작(2020-01) ~ 6개월 전(누적), 목적함수 Total Return + Max Drawdown + Monthly Median(OOS 없음), Min Trades 4 · Min Win Rate 0 · Min Return 0 · Pop/Gen 100. 최근 6개월은 Holdout 확인용"
            >
              <CalendarClock size={14} />
              오늘 기준 권장 설정
            </Button>
            <span className="text-xs text-zinc-500">
              권장: V9-BB · 누적 학습 + TR·MDD·Median → ★ 추천 · Holdout 확인 후 Until을 오늘로 바꿔 재실행
              <span className="text-zinc-600"> · 3개월 재설정 시 다음 {fmtDate(monthsAgo(-3))}</span>
            </span>
          </div>
          <div className="grid grid-cols-2 md:grid-cols-4 gap-4">
            <Select
              label="Strategy"
              value={selectedStrategy}
              onChange={(e) => patchConfig({ selectedStrategy: e.target.value })}
              options={strategies.map((s) => ({ value: s.key, label: `${s.key} - ${s.name}` }))}
            />
            <Select
              label="Market"
              value={market}
              onChange={(e) => patchConfig({ market: e.target.value })}
              options={[
                { value: "BTC", label: "BTC" },
                { value: "ETH", label: "ETH" },
              ]}
            />
            <Select
              label="Timeframe"
              value={timeframe}
              onChange={(e) => patchConfig({ timeframe: e.target.value })}
              options={[
                { value: "hour", label: "Hour" },
                { value: "day", label: "Day" },
                { value: "week", label: "Week" },
              ]}
            />
            <div />
            <Input label="Since" type="date" value={since} onChange={(e) => patchConfig({ since: e.target.value })} />
            <Input label="Until" type="date" value={until} onChange={(e) => patchConfig({ until: e.target.value })} />
            <NumberInput
              label="Population Size"
              value={populationSize}
              onValueChange={(v) => patchConfig({ populationSize: v })}
              min={10}
              max={2000}
            />
            <NumberInput
              label="Generations"
              value={generations}
              onValueChange={(v) => patchConfig({ generations: v })}
              min={10}
              max={5000}
            />
            <NumberInput
              label="Crossover Rate"
              value={crossoverRate}
              onValueChange={(v) => patchConfig({ crossoverRate: v })}
              min={0}
              max={1}
              step={0.05}
            />
            <NumberInput
              label="Mutation Rate"
              title="변수당 변이 확률 (polynomial mutation, η=20). 0이면 1/변수수"
              value={mutationRate}
              onValueChange={(v) => patchConfig({ mutationRate: v })}
              min={0}
              max={1}
              step={0.01}
            />
            <NumberInput
              label="Early Stop (gens)"
              title="front의 목적함수별 최고값이 이 세대 수 동안 오르지 않으면 중단. 0 = 끔"
              value={patience}
              onValueChange={(v) => patchConfig({ patience: v })}
              min={0}
            />
            <NumberInput
              label="Min Win Rate (%)"
              value={minWinRate}
              onValueChange={(v) => patchConfig({ minWinRate: v })}
              min={0}
              max={100}
            />
            <NumberInput
              label="Min Trades"
              value={minTrades}
              onValueChange={(v) => patchConfig({ minTrades: v })}
              min={0}
            />
            <NumberInput
              label="Min Return (%)"
              value={minReturn}
              onValueChange={(v) => patchConfig({ minReturn: v })}
            />
            <NumberInput
              label="Slippage (%)"
              value={slippage}
              onValueChange={(v) => patchConfig({ slippage: v })}
              min={0}
              step={0.01}
              title="체결 슬리피지(편도). 수수료(0.05%)에 더해 최적화·Holdout 평가에 반영합니다. 잦은 매매 전략일수록 중요합니다."
            />
            {SHORT_STRATEGIES.includes(selectedStrategy) && (
              <label
                className="flex items-center gap-2 self-end pb-2 text-sm text-zinc-300 cursor-pointer select-none"
                title="켜면 하락 예측 시 코인을 빌려 파는 숏까지 포함해 최적화합니다(숏 진입·청산 기준을 함께 탐색). 끄면 롱만 최적화합니다. 숏 규모는 오른쪽 입력값으로, 이용수수료는 하루 0.05%로 평가하고 둘 다 탐색하지 않습니다."
              >
                <input
                  type="checkbox"
                  className="h-4 w-4 accent-fuchsia-500"
                  checked={allowShort}
                  onChange={(e) => patchConfig({ allowShort: e.target.checked })}
                />
                숏 포함 (코인빌리기)
              </label>
            )}
            {SHORT_STRATEGIES.includes(selectedStrategy) && allowShort && (
              <NumberInput
                label="숏 규모 (0.1 ~ 0.837)"
                value={shortSize}
                onValueChange={(v) => patchConfig({ shortSize: v })}
                min={0.1}
                max={0.837}
                step={0.05}
                title="자금 대비 빌려서 파는 비율. 모든 해를 이 값으로 평가하고, 해를 시뮬레이션에 적용하면 같은 값이 들어갑니다. 0.837은 거래소 최대 LTV 85% 기준의 상한이고, 넘는 값은 0.837로 계산합니다. 0.594를 넘으면 진입 LTV가 60%보다 높아져 자체 청산 · 강제청산에 가까워집니다."
              />
            )}
          </div>

          <div className="mt-5">
            <div className="flex items-center gap-2 mb-2">
              <span className="text-[11px] font-semibold uppercase tracking-wider text-zinc-500">
                Objectives (select at least one)
              </span>
              <button
                type="button"
                onClick={() => setShowObjectiveHelp((v) => !v)}
                className={`inline-flex items-center gap-1 text-[11px] transition-colors ${
                  showObjectiveHelp ? "text-amber-400" : "text-zinc-500 hover:text-zinc-300"
                }`}
              >
                <CircleHelp size={13} />
                {showObjectiveHelp ? "도움말 닫기" : "목적함수 도움말"}
              </button>
            </div>
            {showObjectiveHelp && (
              <div className="mb-3 rounded-lg border border-[#1e1e26] bg-[#0c0c0f] p-4 space-y-4 text-xs">
                <div className="text-zinc-400 leading-relaxed space-y-1">
                  <p>
                    NSGA-II는 선택한 목적함수를 <b className="text-zinc-200">동시에 최대화</b>(↓ 표시는 최소화)하며,
                    어느 하나도 더 나빠지지 않고는 개선할 수 없는 해들의 집합(Pareto front)을 찾습니다.
                    선택하지 않은 지표도 Solutions 테이블에는 참고용으로 표시됩니다.
                  </p>
                  <p>
                    <b className="text-zinc-200">권장</b>: 목적함수는 2~3개. 예) <code>Total Return ↑ + Monthly P25 ↑</code>,
                    <code> Total Return ↑ + Max Drawdown ↓</code>, IS/OOS 균형은 <code>IS∧OOS Min /mo ↑</code>.
                    거래 수·승률 하한은 목적함수 대신 <b className="text-zinc-200">Min Trades / Min Win Rate / Min Return 제약</b>으로 거세요
                    (OOS 목적함수 사용 시 OOS 구간에도 적용).
                  </p>
                  <p className="text-zinc-500">계산식은 V3·V3.1·V5·V5.1·V6·V7 공통입니다.</p>
                </div>
                {(["기본", "OOS", "균형"] as const).map((group) => (
                  <div key={group}>
                    <div className="text-[11px] font-semibold uppercase tracking-wider text-zinc-500 mb-1.5">
                      {group === "기본" ? "기본 지표 (학습 구간)" : group === "OOS" ? "OOS 지표 (OOS 날짜 필요, 실행 시간 ×2)" : "균형 지표 (과적합 완화)"}
                    </div>
                    <table className="w-full">
                      <tbody>
                        {ALL_METRICS.filter((m) => m.group === group).map((m) => (
                          <tr key={m.key} className="border-t border-[#1e1e26] align-top">
                            <td className="py-2 pr-3 whitespace-nowrap font-semibold text-zinc-200">
                              {m.label} {m.minimize ? "↓" : "↑"}
                              <div className="font-data font-normal text-[10px] text-zinc-600">{m.key}</div>
                            </td>
                            <td className="py-2 pr-3 text-zinc-400 leading-relaxed w-[45%]">
                              <span className="text-zinc-500">정의 · </span>{m.formula}
                            </td>
                            <td className="py-2 text-zinc-400 leading-relaxed">
                              <span className="text-zinc-500">용도 · </span>{m.use}
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                ))}
              </div>
            )}
            <div className="flex gap-2 flex-wrap">
              {ALL_METRICS.map((o) => {
                const active = selectedObjectives.includes(o.key);
                return (
                  <button
                    key={o.key}
                    type="button"
                    onClick={() => toggleObjective(o.key)}
                    title={o.desc}
                    className={`px-3 py-1.5 rounded-md text-xs font-medium border transition-colors ${
                      active
                        ? "bg-amber-500/15 border-amber-500/40 text-amber-400"
                        : "bg-[#141419] border-[#1e1e26] text-zinc-400 hover:border-zinc-600"
                    }`}
                  >
                    {o.label}
                    {o.minimize ? " ↓" : " ↑"}
                  </button>
                );
              })}
            </div>
            {oosSelected && (
              <div className="mt-2 rounded-md border border-amber-500/30 bg-amber-500/10 px-3 py-2 space-y-2">
                {/* Same store fields as the Holdout controls in the Solutions
                    header — mirrored here because the OOS window has to be set
                    before the run, and that card only exists after one. */}
                <div className="flex items-center gap-2 text-xs text-amber-300/90">
                  <span className="font-semibold">OOS 구간</span>
                  <Input
                    type="date"
                    value={holdoutSince}
                    onChange={(e) => patchConfig({ holdoutSince: e.target.value })}
                    className="!py-1 !text-xs"
                  />
                  <span className="text-amber-500/60">~</span>
                  <Input
                    type="date"
                    value={holdoutUntil}
                    onChange={(e) => patchConfig({ holdoutUntil: e.target.value })}
                    className="!py-1 !text-xs"
                  />
                </div>
                <div className="text-[11px] leading-relaxed text-amber-300/90">
                  이 구간이 최적화에 직접 사용되므로 더 이상 과적합 검증용 홀드아웃이
                  아닙니다 — 검증하려면 제3의 미사용 구간을 쓰세요. 개체당 시뮬레이션이
                  2회로 늘어 실행 시간도 약 2배가 됩니다.
                  {oosDatesMissing && " 시작/종료 날짜를 먼저 입력하세요."}
                  {oosOverlapsTraining && (
                    <div className="mt-1 font-semibold text-rose-400">
                      ⚠ OOS 구간이 학습 구간({since} ~ {until})과 겹칩니다 — 같은 데이터를 학습과 검증에
                      두 번 쓰는 누수라 OOS 지표가 부풀려집니다.
                    </div>
                  )}
                </div>
              </div>
            )}
          </div>

          <div className="mt-5 flex gap-2 flex-wrap">
            <Button
              onClick={handleRun}
              disabled={running || selectedObjectives.length === 0 || oosDatesMissing}
              size="lg"
            >
              <Rocket size={16} />
              {running ? "Running..." : "Run Optimization"}
            </Button>
            <Button
              onClick={handleContinue}
              disabled={running || selectedObjectives.length === 0 || oosDatesMissing}
              variant="secondary"
              size="lg"
              title="Seed the next run with the final population of the last completed run"
            >
              <Play size={16} />
              Continue
            </Button>
            <Button onClick={handleCancel} disabled={!running} variant="secondary" size="lg">
              <Square size={16} />
              Cancel
            </Button>
            <Button
              onClick={handleExportCsv}
              disabled={!displayedEvent?.front?.length}
              variant="secondary"
              size="lg"
            >
              <Download size={16} />
              Export CSV
            </Button>
          </div>
        </CardContent>
      </Card>

      {error && (
        <div className="bg-rose-500/10 border border-rose-500/20 rounded-xl px-4 py-3 text-rose-400 text-sm">
          {error}
        </div>
      )}

      {/* Unified Generation Timeline — merges the live progress bar with the
          retrospective gen slider. For live runs, `genHistory` streams in
          from backend events. For loaded past runs, only the latest gen is
          seeded; other gens are lazy-fetched when the slider visits them.
          `maxGeneration` (loaded) vs `progress.total_generations` (running)
          determines the scrub range. */}
      {(running || genHistory.length > 0) && (() => {
        const firstGen = 1;
        const computedLatest = genHistory.length > 0
          ? Math.max(...genHistory.map((e) => e.generation))
          : 0;
        // Scrub upper bound: loaded runs use the DB's true MAX; live runs
        // use the configured target so the bar shows full length even
        // before completion.
        const scrubMax = maxGeneration ?? progress?.total_generations ?? Math.max(computedLatest, generations);
        const progressedPct = scrubMax > firstGen
          ? Math.round(((computedLatest - firstGen) / (scrubMax - firstGen)) * 100)
          : 100;
        return (
          <Card>
            <CardHeader>
              <div className="flex items-center justify-between gap-3 flex-wrap">
                <h2 className="text-sm font-semibold text-zinc-300">
                  Generation Timeline — Gen {selectedGen ?? computedLatest} / {scrubMax}
                  {earlyStopped && (
                    <span
                      className="ml-2 px-1.5 py-0.5 rounded text-[10px] font-semibold bg-sky-500/15 text-sky-400"
                      title={`Early Stop: front의 목적함수별 최고값이 ${patience}세대 동안 오르지 않아 목표(${progress?.total_generations ?? generations}세대) 전에 끝냈습니다. 더 돌려도 결과가 같을 가능성이 큽니다.`}
                    >
                      조기 종료 · 수렴
                    </span>
                  )}
                  {running && scrubMax > computedLatest && (
                    <span className="text-xs font-normal text-zinc-500 ml-2">
                      ({computedLatest} computed, {progressedPct}%)
                    </span>
                  )}
                  {scrubLoading && (
                    <span className="inline-flex items-center gap-1.5 text-xs font-normal text-sky-400 ml-2">
                      <span className="w-3 h-3 border-2 border-sky-400/30 border-t-sky-400 rounded-full animate-spin" />
                      fetching Gen {selectedGen}…
                    </span>
                  )}
                </h2>
                {progress && (
                  <div className="text-xs text-zinc-400 font-data">
                    <span className="text-emerald-400">{progress.best_return.toFixed(2)}%</span>
                    <span className="text-zinc-600 mx-2">·</span>
                    <span className="text-sky-400">WR {progress.best_win_rate.toFixed(1)}%</span>
                    <span className="text-zinc-600 mx-2">·</span>
                    <span className="text-amber-400">Front {progress.front_size}</span>
                  </div>
                )}
              </div>
            </CardHeader>
            <CardContent>
              <input
                type="range"
                min={firstGen}
                max={Math.max(scrubMax, firstGen + 1)}
                value={selectedGen ?? computedLatest}
                // For live runs, clamp to what's actually computed so the
                // slider can't outrun the event stream. For loaded runs,
                // the full range is scrubbable (lazy fetch fills gaps).
                disabled={scrubMax < 2}
                onChange={(e) => {
                  const raw = Number(e.target.value);
                  const v = running ? Math.min(raw, computedLatest) : raw;
                  setSelectedGen(v);
                }}
                className="w-full accent-amber-500 disabled:opacity-50"
              />
              <div className="flex justify-between text-xs text-zinc-500 mt-1">
                <span>Gen {firstGen}</span>
                <span>Gen {scrubMax}</span>
              </div>
            </CardContent>
          </Card>
        );
      })()}

      {displayedEvent && displayedEvent.front.length > 0 && (
        <>
          <Card>
            <CardHeader className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-3">
                <h2 className="text-sm font-semibold text-zinc-300">
                  {paretoOnly ? "Pareto Front" : "Population"} (Gen {displayedEvent.generation})
                </h2>
                <label
                  className="flex items-center gap-1.5 text-xs text-zinc-400 cursor-pointer select-none"
                  title="끄면 인구 전체(보라 = Pareto front, 회색 = 나머지), 켜면 Pareto front(rank 0)만 표시. 차트·Holdout·Solutions 테이블에 공통 적용"
                >
                  <input
                    type="checkbox"
                    checked={paretoOnly}
                    onChange={(e) => {
                      setParetoOnly(e.target.checked);
                      setHoldoutResults(null); // 버튼 결과는 표시 목록과 index 정렬 → 목록이 바뀌면 무효
                    }}
                    className="accent-violet-500"
                  />
                  Pareto만
                </label>
              </div>
              <div className="flex items-center gap-2 text-xs text-zinc-400" title="★ = NSGA-II 목적함수">
                <span className="text-zinc-500">X</span>
                <Select
                  value={chartX.key}
                  onChange={(e) => setChartAxes((a) => ({ ...a, x: e.target.value }))}
                  options={axisOptions}
                  className="!py-1 !pr-8 !text-xs"
                />
                <span className="text-zinc-500">Y</span>
                <Select
                  value={chartY.key}
                  onChange={(e) => setChartAxes((a) => ({ ...a, y: e.target.value }))}
                  options={axisOptions}
                  className="!py-1 !pr-8 !text-xs"
                />
              </div>
            </CardHeader>
            <CardContent className="p-2">
              <ParetoChart solutions={shownFront} x={chartX} y={chartY} />
            </CardContent>
          </Card>

          {holdoutRows && holdoutSummary && (
            <Card>
              <CardHeader className="flex items-center justify-between">
                <h2 className="text-sm font-semibold text-zinc-300">
                  Holdout (Out-of-Sample) Check
                </h2>
                <div className="text-xs font-data text-zinc-400">
                  median OOS{" "}
                  <span className={holdoutSummary.medianOos >= 0 ? "text-emerald-400" : "text-rose-400"}>
                    {holdoutSummary.medianOos >= 0 ? "+" : ""}
                    {holdoutSummary.medianOos.toFixed(2)}%
                  </span>
                  <span className="text-zinc-600 mx-2">·</span>
                  median gap{" "}
                  <span className={holdoutSummary.medianGap > 0 ? "text-amber-400" : "text-emerald-400"}>
                    {holdoutSummary.medianGap.toFixed(2)}%
                  </span>
                </div>
              </CardHeader>
              <CardContent className="p-2">
                <HoldoutScatter
                  points={shownFront.map((s, i) => ({
                    ret: holdoutRows[i]?.total_return ?? 0,
                    winRate: holdoutRows[i]?.win_rate ?? 0,
                    trades: holdoutRows[i]?.total_trades ?? 0,
                    inSample: metricValue(s, "total_return") ?? 0,
                  }))}
                />
              </CardContent>
            </Card>
          )}

          <Card>
            <CardHeader className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-2">
                <h2 className="text-sm font-semibold text-zinc-300">Solutions</h2>
                <Badge variant="amber">
                  {paretoOnly ? `Pareto ${paretoCount}` : `${shownFront.length} · Pareto ${paretoCount}`}
                </Badge>
              </div>
              <div className="flex items-center gap-2 text-xs text-zinc-400">
                <span className="text-zinc-500">Holdout</span>
                <Input
                  type="date"
                  value={holdoutSince}
                  onChange={(e) => patchConfig({ holdoutSince: e.target.value })}
                  className="!py-1 !text-xs"
                />
                <span className="text-zinc-600">~</span>
                <Input
                  type="date"
                  value={holdoutUntil}
                  onChange={(e) => patchConfig({ holdoutUntil: e.target.value })}
                  className="!py-1 !text-xs"
                />
                <Button
                  size="sm"
                  variant="secondary"
                  onClick={handleEvaluateHoldout}
                  disabled={holdoutLoading || running}
                  title="현재 front를 holdout 기간으로 재백테스트해 과적합 여부 확인"
                >
                  <FlaskConical size={14} />
                  {holdoutLoading ? "Evaluating…" : "Evaluate Holdout"}
                </Button>
                {oosOverlapsTraining && (
                  <span
                    className="text-amber-400"
                    title="Holdout 구간이 학습 구간과 겹쳐 과적합 검증이 되지 않습니다 (Robust 컬럼으로 학습 구간 강건성을 볼 때는 의도된 사용)"
                  >
                    ⚠ 학습 구간과 겹침
                  </span>
                )}
              </div>
            </CardHeader>
            <CardContent className="p-0">
              <div className="overflow-x-auto">
                <table className="w-full text-sm">
                  <thead>
                    <tr className="border-b border-[#1e1e26]">
                      <th
                        className="text-left py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500 cursor-pointer select-none hover:text-zinc-300"
                        onClick={() => setSort(null)}
                        title="원래 순서로 되돌리기"
                      >
                        #
                      </th>
                      {ALL_METRICS.map((m) => {
                        const selected = selectedObjectives.includes(m.key);
                        return (
                          <th
                            key={m.key}
                            className={`text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider cursor-pointer select-none hover:text-zinc-300 ${
                              selected ? "text-amber-400" : "text-zinc-500"
                            }`}
                            title={`${m.desc}${selected ? " · NSGA-II 목적함수" : " · 참고용 (목적함수 아님)"}`}
                            onClick={() => toggleSort(m.key)}
                          >
                            {m.label}
                            {m.minimize ? " ↓" : ""}
                            {sortMark(m.key)}
                          </th>
                        );
                      })}
                      <th className="text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-sky-400/80 cursor-pointer select-none hover:text-sky-300" title="Holdout 구간 성과 — OOS 목적함수 없는 run은 세대마다 자동 계산, Evaluate Holdout 버튼으로 재계산 · 수익률" onClick={() => toggleSort("holdout_return")}>
                        Holdout Return{sortMark("holdout_return")}
                      </th>
                      <th className="text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-sky-400/80 cursor-pointer select-none hover:text-sky-300" title="Holdout 구간 성과 — OOS 목적함수 없는 run은 세대마다 자동 계산, Evaluate Holdout 버튼으로 재계산 · 승률" onClick={() => toggleSort("holdout_win_rate")}>
                        Holdout Win%{sortMark("holdout_win_rate")}
                      </th>
                      <th className="text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-sky-400/80 cursor-pointer select-none hover:text-sky-300" title="Holdout 구간 성과 — OOS 목적함수 없는 run은 세대마다 자동 계산, Evaluate Holdout 버튼으로 재계산 · 거래 횟수" onClick={() => toggleSort("holdout_trades")}>
                        Holdout Trades{sortMark("holdout_trades")}
                      </th>
                      <th className="text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-sky-400/80 cursor-pointer select-none hover:text-sky-300" title="In-sample return − out-of-sample return (큰 양수 = 과적합)" onClick={() => toggleSort("gap")}>
                        Gap{sortMark("gap")}
                      </th>
                      <th className="text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-sky-400/80 cursor-pointer select-none hover:text-sky-300" title="파라미터 ±5% 섭동 이웃 8개의 holdout 구간 평균 수익률 (Holdout Return보다 크게 낮으면 뾰족한 과적합 해)" onClick={() => toggleSort("robust_mean")}>
                        Robust Avg{sortMark("robust_mean")}
                      </th>
                      <th className="text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-sky-400/80 cursor-pointer select-none hover:text-sky-300" title="파라미터 ±5% 섭동 이웃 8개 중 최저 수익률" onClick={() => toggleSort("robust_min")}>
                        Robust Min{sortMark("robust_min")}
                      </th>
                      <th className="text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500 cursor-pointer select-none hover:text-zinc-300" onClick={() => toggleSort("crowding")}>
                        Crowding{sortMark("crowding")}
                      </th>
                      <th className="text-left py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">
                        Action
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    {sortedRows.map(({ s, i }) => {
                      const expanded = selectedSolution === s;
                      return (
                        <Fragment key={i}>
                          <tr
                            className={`border-b border-[#1e1e26]/50 hover:bg-[#141419] transition-colors cursor-pointer ${
                              expanded ? "bg-[#141419]" : ""
                            } ${s.rank !== 0 ? "opacity-60" : ""}`}
                            title={s.rank !== 0 ? `Pareto 아님 (rank ${s.rank})` : undefined}
                            onClick={() => setSelectedSolution(expanded ? null : s)}
                          >
                            <td className="py-2.5 px-3 text-zinc-500 whitespace-nowrap">
                              {i + 1}
                              {i === recommendedIdx && (
                                <span
                                  className="ml-1.5 px-1.5 py-0.5 rounded text-[10px] font-semibold bg-emerald-500/15 text-emerald-400"
                                  title={recommendKey === "oos_min_monthly"
                                    ? "추천: 제약을 만족하는 해 중 IS·OOS 월환산 수익의 약한 쪽(IS∧OOS Min /mo) 최대 — 워크포워드 검증 1위 규칙"
                                    : recommendKey === "monthly_median"
                                      ? "추천: 제약을 만족하는 해 중 Monthly Median 최대 — Monthly Median 목적함수 run의 워크포워드 검증 규칙(V5.1)"
                                      : "추천: 제약을 만족하는 해 중 Monthly P25 최대 — OOS 목적함수 없는 run의 워크포워드 검증 규칙"}
                                >
                                  ★ 추천
                                </span>
                              )}
                            </td>
                            {ALL_METRICS.map((m) => {
                              const v = metricValue(s, m.key);
                              return (
                                <td
                                  key={m.key}
                                  className="text-right py-2.5 px-3 font-data text-zinc-300"
                                >
                                  {v !== null ? v.toFixed(2) : "—"}
                                </td>
                              );
                            })}
                            {(() => {
                              const h = holdoutRows?.[i];
                              const dash = <span className="text-zinc-600">—</span>;
                              const inSample = metricValue(s, "total_return");
                              const gap = h && inSample !== null ? inSample - h.total_return : null;
                              return (
                                <>
                                  <td className="text-right py-2.5 px-3 font-data">
                                    {h ? (
                                      <span className={h.total_return >= 0 ? "text-emerald-400" : "text-rose-400"}>
                                        {h.total_return >= 0 ? "+" : ""}
                                        {h.total_return.toFixed(2)}
                                      </span>
                                    ) : (
                                      dash
                                    )}
                                  </td>
                                  <td className="text-right py-2.5 px-3 font-data text-zinc-300">
                                    {h ? h.win_rate.toFixed(1) : dash}
                                  </td>
                                  <td className="text-right py-2.5 px-3 font-data text-zinc-300">
                                    {h ? h.total_trades : dash}
                                  </td>
                                  <td className="text-right py-2.5 px-3 font-data">
                                    {gap !== null ? (
                                      <span className={gap > 0 ? "text-amber-400" : "text-emerald-400"}>
                                        {gap > 0 ? "+" : ""}
                                        {gap.toFixed(2)}
                                      </span>
                                    ) : (
                                      dash
                                    )}
                                  </td>
                                  {[h?.robust_mean_return, h?.robust_min_return].map((v, k) => (
                                    <td key={k} className="text-right py-2.5 px-3 font-data">
                                      {v !== undefined ? (
                                        <span className={v >= 0 ? "text-emerald-400" : "text-rose-400"}>
                                          {v >= 0 ? "+" : ""}
                                          {v.toFixed(2)}
                                        </span>
                                      ) : (
                                        dash
                                      )}
                                    </td>
                                  ))}
                                </>
                              );
                            })()}
                            <td className="text-right py-2.5 px-3 font-data text-zinc-500">
                              {Number.isFinite(s.crowding_distance)
                                ? s.crowding_distance.toFixed(4)
                                : "Inf"}
                            </td>
                            <td className="py-2.5 px-3">
                              <button
                                className="text-sky-400 hover:text-sky-300 text-xs font-medium"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  handleApplyToSimulation(s);
                                }}
                              >
                                Apply → Simulation
                              </button>
                              <button
                                className="ml-3 text-sky-400 hover:text-sky-300 text-xs font-medium"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  handleApplyToSimulation(s, "period");
                                }}
                              >
                                기간별 검증
                              </button>
                            </td>
                          </tr>
                          {expanded && (
                            <tr className="bg-[#0c0c0f] border-b border-[#1e1e26]">
                              <td colSpan={ALL_METRICS.length + 9} className="px-5 py-4">
                                <div className="grid grid-cols-2 md:grid-cols-3 lg:grid-cols-4 gap-2">
                                  {Object.entries(s.parameters)
                                    .sort(([a], [b]) => a.localeCompare(b))
                                    .map(([key, value]) => (
                                      <div
                                        key={key}
                                        className="flex justify-between bg-[#141419] border border-[#1e1e26] rounded-lg px-3 py-1.5"
                                      >
                                        <span className="text-zinc-500 truncate mr-2 text-xs">{key}</span>
                                        <span className="text-zinc-200 font-data text-xs">
                                          {typeof value === "number" ? value.toFixed(4) : String(value)}
                                        </span>
                                      </div>
                                    ))}
                                </div>
                              </td>
                            </tr>
                          )}
                        </Fragment>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            </CardContent>
          </Card>
        </>
      )}

      {/* Run history */}
      <Card>
        <CardHeader className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <History size={14} className="text-zinc-500" />
            <h2 className="text-sm font-semibold text-zinc-300">Recent Runs</h2>
            {runsLoading && (
              <div className="w-3 h-3 border-2 border-amber-500/30 border-t-amber-500 rounded-full animate-spin" />
            )}
          </div>
          <Badge variant="default">{runs.length}</Badge>
        </CardHeader>
        {loadingRunId !== null && (
          <div className="px-4 py-2 border-t border-b border-[#1e1e26] bg-sky-500/5">
            <div className="flex items-center gap-3 text-xs text-zinc-400">
              <span>Loading Run #{loadingRunId} — deserializing stored generations…</span>
            </div>
            <div className="mt-1.5 h-1 bg-[#1e1e26] rounded overflow-hidden">
              <div className="h-full w-1/4 bg-sky-500 rounded animate-indeterminate" />
            </div>
          </div>
        )}
        <CardContent className="p-0">
          <div className="overflow-x-auto">
            <table className="w-full text-sm">
              <thead>
                <tr className="border-b border-[#1e1e26]">
                  <th className="text-left py-2 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Run</th>
                  <th className="text-left py-2 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Strategy</th>
                  <th className="text-left py-2 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Status</th>
                  <th className="text-right py-2 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Pop × Gen</th>
                  <th className="text-right py-2 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Best Return</th>
                  <th className="text-left py-2 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Period</th>
                  <th className="text-left py-2 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Started</th>
                  <th className="text-left py-2 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Action</th>
                </tr>
              </thead>
              <tbody>
                {runs.map((r) => (
                  <tr key={r.id} className="border-b border-[#1e1e26]/50 hover:bg-[#141419] transition-colors">
                    <td className="py-2 px-3 font-data text-zinc-500">#{r.id}</td>
                    <td className="py-2 px-3 text-zinc-300">{r.strategy_key}</td>
                    <td className="py-2 px-3">
                      <span
                        className={`inline-block px-2 py-0.5 rounded-md text-[11px] font-semibold ${
                          r.status === "completed"
                            ? "bg-emerald-500/15 text-emerald-400"
                            : r.status === "cancelled"
                            ? "bg-amber-500/15 text-amber-400"
                            : r.status === "running"
                            ? "bg-sky-500/15 text-sky-400"
                            : "bg-zinc-500/15 text-zinc-400"
                        }`}
                      >
                        {r.status}
                      </span>
                    </td>
                    <td className="text-right py-2 px-3 font-data text-zinc-400">
                      {r.population_size} × {r.generations}
                    </td>
                    <td className="text-right py-2 px-3 font-data text-zinc-300">
                      {r.best_return !== null ? `${r.best_return.toFixed(2)}%` : "—"}
                    </td>
                    <td className="py-2 px-3 font-data text-zinc-400 text-xs whitespace-nowrap">
                      {(() => {
                        try {
                          const c = r.constraints ? JSON.parse(r.constraints) : {};
                          const s = typeof c.since === "string" ? c.since.slice(0, 10) : "";
                          const u = typeof c.until === "string" ? c.until.slice(0, 10) : "";
                          return s && u ? `${s} ~ ${u}` : "—";
                        } catch {
                          return "—";
                        }
                      })()}
                    </td>
                    <td className="py-2 px-3 font-data text-zinc-500 text-xs">
                      {r.started_at.slice(0, 16).replace("T", " ")}
                    </td>
                    <td className="py-2 px-3">
                      <div className="flex items-center gap-3">
                        <button
                          className="text-sky-400 hover:text-sky-300 disabled:opacity-40 disabled:cursor-wait text-xs font-medium inline-flex items-center gap-1.5"
                          onClick={() => handleLoadRun(r)}
                          disabled={loadingRunId !== null}
                        >
                          {loadingRunId === r.id ? (
                            <>
                              <div className="w-3 h-3 border-2 border-sky-400/30 border-t-sky-400 rounded-full animate-spin" />
                              Loading...
                            </>
                          ) : (
                            "Load"
                          )}
                        </button>
                        <button
                          className="text-rose-500/70 hover:text-rose-400 transition-colors disabled:opacity-30 disabled:cursor-not-allowed"
                          onClick={() => handleDeleteRun(r)}
                          disabled={r.status === "running" || loadingRunId !== null}
                          title={
                            r.status === "running"
                              ? "Cannot delete a running optimization"
                              : "Delete this run and all its stored generations"
                          }
                          aria-label="Delete run"
                        >
                          <Trash2 size={14} />
                        </button>
                      </div>
                    </td>
                  </tr>
                ))}
                {runs.length === 0 && (
                  <tr>
                    <td colSpan={8} className="text-center py-6 text-zinc-500 text-xs">
                      No optimization runs yet.
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        </CardContent>
      </Card>
    </div>
  );
}

/// Metric lookup that prefers the backend-supplied full map and falls back
/// to the 2-tuple objectives array for legacy rows (pre-migration 004).
/** 로컬 날짜 YYYY-MM-DD */
/** 시간봉 데이터 시작(ETH 2019-12-28) 이후 첫 달 — 누적 학습의 시작점 */
const DATA_START = "2020-01-01";

function fmtDate(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/** 오늘에서 n개월 전(음수면 후). 해당 월에 같은 날이 없으면 말일로 맞춘다 (예: 8/31 − 6개월 → 2/28). */
function monthsAgo(n: number): Date {
  const today = new Date();
  const d = new Date(today.getFullYear(), today.getMonth() - n, 1);
  const lastDay = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
  d.setDate(Math.min(today.getDate(), lastDay));
  return d;
}

function addDays(d: Date, days: number): Date {
  const r = new Date(d);
  r.setDate(r.getDate() + days);
  return r;
}

function metricValue(s: ParetoSolution, key: string): number | null {
  if (s.metrics && key in s.metrics) {
    const value = s.metrics[key];
    return Number.isFinite(value) ? value : null;
  }
  // Legacy: only total_return & win_rate were stored as the first two objectives.
  if (key === "total_return") return Number.isFinite(s.objectives[0]) ? s.objectives[0] : null;
  if (key === "win_rate") return Number.isFinite(s.objectives[1]) ? s.objectives[1] : null;
  return null;
}

function median(values: number[]): number {
  if (values.length === 0) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 0 ? (sorted[mid - 1] + sorted[mid]) / 2 : sorted[mid];
}
