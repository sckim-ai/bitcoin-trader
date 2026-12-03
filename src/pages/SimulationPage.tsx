import { useEffect, useMemo, useState } from "react";
import { useSimulationStore, type SubTab } from "../stores/simulationStore";
import PerformanceChart from "../components/charts/PerformanceChart";
import { Card, CardContent, CardHeader } from "../components/ui/Card";
import { MetricCard } from "../components/ui/MetricCard";
import { Button } from "../components/ui/Button";
import { Select } from "../components/ui/Select";
import { Input } from "../components/ui/Input";
import { NumberInput } from "../components/ui/NumberInput";
import { Play, RotateCcw, ChevronDown, ChevronRight, Save, FolderOpen } from "lucide-react";
import { useSearchParams } from "react-router-dom";
import PeriodAnalysis from "../components/simulation/PeriodAnalysis";
import WalkforwardPanel from "../components/simulation/WalkforwardPanel";
import WalkforwardResults from "../components/simulation/WalkforwardResults";
import { useWalkforwardStore } from "../stores/walkforwardStore";
import type { ParameterRange, Preset } from "../types";
import SavePresetDialog from "../components/live/SavePresetDialog";
import LoadPresetDialog from "../components/live/LoadPresetDialog";
import { savePreset } from "../lib/live";

// Ratio metrics arrive as null when their denominator was zero (serde_json
// turns Rust f64::INFINITY/NaN into JSON null). Render a placeholder instead
// of crashing on .toFixed(). null on profit_factor means "no losing trades".
const fmtMetric = (n: number | null | undefined, digits: number, nullLabel = "—") =>
  n == null || !Number.isFinite(n) ? nullLabel : n.toFixed(digits);

const MARKET_OPTIONS = [
  { value: "BTC", label: "BTC" },
  { value: "ETH", label: "ETH" },
];

const SUB_TABS: { key: SubTab; label: string }[] = [
  { key: "single", label: "단일 실행" },
  { key: "period", label: "기간 분석" },
  { key: "walkforward", label: "워크포워드 검증" },
];

const TIMEFRAME_OPTIONS = [
  { value: "hour", label: "Hour" },
  { value: "day", label: "Day" },
  { value: "week", label: "Week" },
];

function classifySection(name: string): string {
  const versioned = name.match(/^v(\d+)_(buy|sell)?/);
  if (versioned) {
    const version = `V${versioned[1]}`;
    if (versioned[2] === "buy") return `${version} · Buy`;
    if (versioned[2] === "sell") return `${version} · Sell`;
    return `${version} · Misc`;
  }
  if (name.startsWith("urgent_buy") || name.startsWith("buy_")) return "Buy";
  if (name.startsWith("urgent_sell") || name.startsWith("sell_")) return "Sell";
  return "Risk";
}

function groupBySection(ranges: ParameterRange[]): Record<string, ParameterRange[]> {
  const out: Record<string, ParameterRange[]> = {};
  for (const r of ranges) {
    const section = classifySection(r.name);
    (out[section] ??= []).push(r);
  }
  return out;
}

export default function SimulationPage() {
  const {
    strategies,
    selectedStrategy,
    market,
    timeframe,
    since,
    until,
    dataRange,
    params,
    result,
    loading,
    error,
    setSelectedStrategy,
    setMarket,
    setTimeframe,
    setSince,
    setUntil,
    setParam,
    resetParams,
    fetchStrategies,
    runSimulation,
    applyOptimizedParams,
    subTab,
    setSubTab,
    runPeriodAnalysis,
  } = useSimulationStore();

  // ?tab=period|walkforward picks the initial sub-tab; later switches keep the URL in sync (replace).
  const [searchParams, setSearchParams] = useSearchParams();
  useEffect(() => {
    const t = searchParams.get("tab");
    if (t === "period" || t === "walkforward") setSubTab(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  // 워크포워드 이벤트는 탭과 무관하게 페이지 마운트 동안 구독 (탭을 옮겨도 진행 유지).
  useEffect(() => {
    const unsub = useWalkforwardStore.getState().subscribe();
    void useWalkforwardStore.getState().reconcile();
    return () => void unsub.then((off) => off());
  }, []);
  const switchTab = (t: SubTab) => {
    setSubTab(t);
    setSearchParams(t === "single" ? {} : { tab: t }, { replace: true });
  };

  const [showSavePreset, setShowSavePreset] = useState(false);
  const [showLoadPreset, setShowLoadPreset] = useState(false);

  const handleSavePreset = async (name: string) => {
    await savePreset({
      name,
      strategy_key: selectedStrategy,
      market,
      timeframe,
      since_ts: since || undefined,
      until_ts: until || undefined,
      partial_params: params,
      source: "manual",
      // Capture the simulation's measured baseline so the live page can show
      // it next to the running live_return for comparison.
      baseline_return: result?.total_return,
      baseline_trades: result?.total_trades,
    });
  };

  const handleLoadPreset = (preset: Preset) => {
    const full = JSON.parse(preset.params_json) as Record<string, number>;
    applyOptimizedParams({
      strategy: preset.strategy_key,
      market: preset.market ?? market,
      timeframe: preset.timeframe ?? timeframe,
      since: preset.since_ts ?? since,
      until: preset.until_ts ?? until,
      params: full,
    });
    // 프리셋에 없는 값을 기본값으로 채운다 (편집기 표시 = 실제 실행 값)
    void fetchStrategies();
  };

  useEffect(() => {
    // tab=period 진입(최적화 해에서 넘어온 경우)은 hydrate 완료 후 기간 분석 자동 실행.
    void fetchStrategies().then(() => {
      if (searchParams.get("tab") === "period") void runPeriodAnalysis();
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fetchStrategies]);

  const [simulationOpen, setSimulationOpen] = useState(true);
  const [tradeHistoryOpen, setTradeHistoryOpen] = useState(true);
  const [signalTimelineOpen, setSignalTimelineOpen] = useState(true);

  const currentStrategy = strategies.find((s) => s.key === selectedStrategy);
  const sections = useMemo(
    () => (currentStrategy ? groupBySection(currentStrategy.ranges) : {}),
    [currentStrategy]
  );

  // Cumulative compound return after each trade, post-fee to match engine's bar-based Total Return.
  // Engine subtracts fee_rate once on entry bar and once on exit bar → ~2× fee_rate drag per trade.
  const cumReturns = useMemo(() => {
    if (!result) return [];
    const feeRate = params.v31_fee_rate ?? params.v3_fee_rate ?? 0;
    const feeDrag = 2 * feeRate;
    let acc = 1.0;
    return result.trades.map((t) => {
      // 숏은 자금의 weight만큼만 들어가므로 손익도 그만큼만 자산에 반영된다
      acc *= 1 + (t.weight ?? 1) * (t.pnl_pct - feeDrag);
      return acc - 1;
    });
  }, [result, params]);

  // If simulation ends with an open position (last_position == 1), the engine's
  // total_return includes unrealized gains that no TradeRecord captures.  Derive
  // the open leg's return from the engine's authoritative total_return so the
  // synthetic row's Cum % matches exactly.
  const openLeg = useMemo(() => {
    if (!result || result.last_position === 0) return null;
    const engineFactor = 1 + result.total_return / 100;
    const closedFactor =
      cumReturns.length > 0 ? 1 + cumReturns[cumReturns.length - 1] : 1;
    const unrealizedPnl = engineFactor / closedFactor - 1;
    return {
      buy_price: result.last_buy_price,
      unrealized_pnl: unrealizedPnl,
      cum_return: engineFactor - 1,
    };
  }, [result, cumReturns]);

  // 숏 거래가 있으면 표를 진입·청산 기준으로 읽게 한다 (숏은 진입이 매도, 청산이 매수)
  const hasShort = !!result?.trades.some((t) => t.side === "short") || result?.last_position === -1;

  return (
    <div className="space-y-6 animate-fade-in">
      {/* Sticky top controls: model select + run simulation */}
      <div className="sticky -top-6 z-20 bg-[#09090b] -mt-6 pt-6 pb-3 border-b border-[#1e1e26] space-y-3">
        <div className="grid grid-cols-2 md:grid-cols-6 gap-3 items-end">
          <div className="md:col-span-2">
            <Select
              label="Strategy"
              value={selectedStrategy}
              onChange={(e) => {
                void setSelectedStrategy(e.target.value);
              }}
              options={strategies.map((s) => ({ value: s.key, label: `${s.key} - ${s.name}` }))}
            />
          </div>
          <Select
            label="Market"
            value={market}
            onChange={(e) => setMarket(e.target.value)}
            options={MARKET_OPTIONS}
          />
          <Select
            label="Timeframe"
            value={timeframe}
            onChange={(e) => setTimeframe(e.target.value)}
            options={TIMEFRAME_OPTIONS}
          />
          <Input
            label="Since"
            type="date"
            value={since}
            onChange={(e) => setSince(e.target.value)}
          />
          <Input
            label="Until"
            type="date"
            value={until}
            onChange={(e) => setUntil(e.target.value)}
          />
        </div>

        <div className="flex items-center gap-3 flex-wrap">
          <Button onClick={runSimulation} disabled={loading}>
            {loading ? (
              <>
                <div className="w-4 h-4 border-2 border-black/30 border-t-black rounded-full animate-spin" />
                Running...
              </>
            ) : (
              <>
                <Play size={16} />
                Run Simulation
              </>
            )}
          </Button>
          <Button
            variant="secondary"
            disabled={!selectedStrategy}
            onClick={() => {
              switchTab("period");
              void runPeriodAnalysis();
            }}
          >
            기간 분석으로 보기
          </Button>
          <Button variant="secondary" onClick={() => setShowLoadPreset(true)}>
            <FolderOpen size={14} />
            Load Preset
          </Button>
          <Button variant="secondary" onClick={() => setShowSavePreset(true)} disabled={!selectedStrategy}>
            <Save size={14} />
            Save as Preset
          </Button>
          {dataRange && dataRange.count > 0 && (
            <span className="text-xs text-zinc-500">
              Data: {dataRange.count.toLocaleString()} bars · {formatTs(dataRange.min_timestamp, true)} → {formatTs(dataRange.max_timestamp, true)} (full dataset; sim uses Since/Until window)
            </span>
          )}
          {selectedStrategy === "V3" && market === "ETH" && timeframe === "hour" &&
            since === "2025-01-01" && until === "2026-03-31" && (
            <span className="inline-block px-2 py-0.5 rounded-md text-[11px] font-semibold bg-emerald-500/15 text-emerald-400">
              Legacy V3 baseline · expected ≈ 278.64%
            </span>
          )}
        </div>

        <div className="flex gap-1">
          {SUB_TABS.map((t) => (
            <button
              key={t.key}
              type="button"
              onClick={() => switchTab(t.key)}
              className={`px-3 py-1.5 text-sm rounded-lg transition-colors ${
                subTab === t.key
                  ? "bg-amber-500/15 text-amber-400 font-semibold"
                  : "text-zinc-500 hover:text-zinc-300"
              }`}
            >
              {t.label}
            </button>
          ))}
        </div>
      </div>

      {subTab === "period" && <PeriodAnalysis />}
      {subTab === "walkforward" && (
        <div className="space-y-6">
          <WalkforwardPanel />
          <WalkforwardResults />
        </div>
      )}

      {subTab === "single" && error && (
        <div className="bg-rose-500/10 border border-rose-500/20 rounded-xl px-4 py-3 text-rose-400 text-sm">
          {error}
        </div>
      )}

      {subTab === "single" && (<>
      {/* Shared collapse toggle for Params + Results */}
      {(currentStrategy || result) && (
        <div className="pt-3">
          <button
            type="button"
            onClick={() => setSimulationOpen((v) => !v)}
            className="flex items-center gap-2 text-sm font-semibold text-zinc-300 hover:text-zinc-100 transition-colors select-none"
          >
            {simulationOpen ? (
              <ChevronDown size={14} className="text-zinc-500" />
            ) : (
              <ChevronRight size={14} className="text-zinc-500" />
            )}
            Simulation
            {currentStrategy && (
              <span className="text-xs font-normal text-zinc-500">
                — {currentStrategy.name}
              </span>
            )}
          </button>
        </div>
      )}

      {/* 2-column: Params (sticky left) | Metrics + Equity (right) */}
      {simulationOpen && (
      <div className="grid grid-cols-1 lg:grid-cols-[minmax(340px,38%)_1fr] gap-6 items-start">
        {/* Parameters (sticky on desktop) */}
        {currentStrategy && currentStrategy.ranges.length > 0 && (
          <div className="lg:sticky lg:top-[126px] min-w-0">
            <Card>
              <CardHeader>
                <div className="flex items-center justify-between">
                  <h2 className="text-sm font-semibold text-zinc-300">
                    Parameters — {currentStrategy.name}
                  </h2>
                  <Button
                    onClick={resetParams}
                    variant="secondary"
                    size="sm"
                  >
                    <RotateCcw size={12} />
                    Reset
                  </Button>
                </div>
              </CardHeader>
              <CardContent className="space-y-6 lg:max-h-[calc(100vh-220px)] lg:overflow-y-auto">
                {Object.entries(sections).map(([section, items]) => (
                  <div key={section}>
                    <div className="text-[11px] font-semibold uppercase tracking-wider text-zinc-500 mb-3">
                      {section}
                    </div>
                    <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                      {items.map((r) => (
                        <NumberInput
                          key={r.name}
                          label={`${r.name}  (${r.min} ~ ${r.max})`}
                          min={r.min}
                          max={r.max}
                          step={r.step}
                          value={params[r.name] ?? r.min}
                          onValueChange={(v) => setParam(r.name, v)}
                        />
                      ))}
                    </div>
                  </div>
                ))}
              </CardContent>
            </Card>
          </div>
        )}

        {/* Right column: metric cards + equity curve */}
        {result && (
          <div className="space-y-6 min-w-0">
            {/* Metric cards */}
            <div className="grid grid-cols-2 md:grid-cols-3 xl:grid-cols-5 gap-4">
              <MetricCard
                label="Total Return"
                value={`${result.total_return.toFixed(2)}%`}
                color={result.total_return > 0 ? "green" : "red"}
                trend={result.total_return > 0 ? "up" : "down"}
              />
              <MetricCard
                label="Market Return"
                value={`${result.market_return.toFixed(2)}%`}
                color={result.market_return > 0 ? "green" : "red"}
              />
              <MetricCard
                label="Win Rate"
                value={`${result.win_rate.toFixed(1)}%`}
                color={result.win_rate > 50 ? "green" : "red"}
              />
              <MetricCard
                label="Profit Factor"
                value={fmtMetric(result.profit_factor, 2, "∞")}
                color={(result.profit_factor ?? Infinity) >= 1 ? "green" : "red"}
              />
              <MetricCard
                label="Max Drawdown"
                value={`${result.max_drawdown.toFixed(2)}%`}
                color="red"
              />
              <MetricCard
                label="Sharpe Ratio"
                value={fmtMetric(result.sharpe_ratio, 3)}
                color={(result.sharpe_ratio ?? 0) > 0 ? "green" : "red"}
              />
              <MetricCard
                label="Sortino Ratio"
                value={fmtMetric(result.sortino_ratio, 3, "∞")}
                color={(result.sortino_ratio ?? Infinity) > 0 ? "green" : "red"}
              />
              <MetricCard
                label="Annual Return"
                value={`${result.annual_return.toFixed(2)}%`}
                color={result.annual_return > 0 ? "green" : "red"}
              />
              <MetricCard
                label="Trades"
                value={String(result.total_trades)}
                color="neutral"
              />
              <MetricCard
                label="Max Consec. Losses"
                value={String(result.max_consecutive_losses)}
                color={result.max_consecutive_losses > 5 ? "red" : "neutral"}
              />
            </div>

            {/* Equity curve */}
            {result.trades.length > 0 && (
              <Card>
                <CardHeader>
                  <h2 className="text-sm font-semibold text-zinc-300">Equity Curve</h2>
                </CardHeader>
                <CardContent className="p-2 h-[400px] lg:h-[calc(100vh-540px)] lg:min-h-[360px]">
                  <PerformanceChart trades={result.trades} />
                </CardContent>
              </Card>
            )}
          </div>
        )}
      </div>
      )}

      {/* Full-width tables below the 2-column layout */}
      {result && (
        <>
          {/* Trade table (collapsible) */}
          {(result.trades.length > 0 || openLeg) && (
            <Card>
              <CardHeader
                className="cursor-pointer select-none hover:bg-[#141419] transition-colors"
              >
                <div
                  className="flex items-center gap-2"
                  onClick={() => setTradeHistoryOpen((v) => !v)}
                >
                  {tradeHistoryOpen ? (
                    <ChevronDown size={14} className="text-zinc-500" />
                  ) : (
                    <ChevronRight size={14} className="text-zinc-500" />
                  )}
                  <h2 className="text-sm font-semibold text-zinc-300">
                    Trade History{" "}
                    <span className="text-xs font-normal text-zinc-500">
                      ({result.trades.length} trades{openLeg ? " + 1 open" : ""})
                    </span>
                  </h2>
                </div>
              </CardHeader>
              {tradeHistoryOpen && (
              <CardContent className="p-0">
                <div className="overflow-x-auto">
                  <table className="w-full text-sm">
                    <thead>
                      <tr className="border-b border-[#1e1e26]">
                        <th className="text-left py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">#</th>
                        {hasShort && (
                          <th className="text-left py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Side</th>
                        )}
                        <th className="text-left py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">{hasShort ? "Entry Time" : "Buy Time"}</th>
                        <th className="text-left py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">{hasShort ? "Exit Time" : "Sell Time"}</th>
                        <th className="text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">{hasShort ? "Entry Price" : "Buy Price"}</th>
                        <th className="text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">{hasShort ? "Exit Price" : "Sell Price"}</th>
                        <th className="text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">PnL %</th>
                        <th className="text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Cum %</th>
                        <th className="text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Hold</th>
                        <th className="text-left py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Buy Signal</th>
                        <th className="text-left py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Sell Signal</th>
                      </tr>
                    </thead>
                    <tbody>
                      {result.trades.map((t, i) => (
                        <tr key={i} className="border-b border-[#1e1e26]/50 hover:bg-[#141419] transition-colors">
                          <td className="py-2.5 px-3 text-zinc-500">{i + 1}</td>
                          {hasShort && (
                            <td className="py-2.5 px-3 text-xs whitespace-nowrap">
                              {t.side === "short" ? (
                                <span className="inline-block px-2 py-0.5 rounded-md bg-fuchsia-500/15 text-fuchsia-300 font-semibold" title="빌려서 매도 → 되사서 상환. 손익은 자금의 이 비율만큼만 자산에 반영됩니다.">
                                  숏 ×{t.weight ?? 1}
                                </span>
                              ) : (
                                <span className="inline-block px-2 py-0.5 rounded-md bg-emerald-500/10 text-emerald-400">롱</span>
                              )}
                            </td>
                          )}
                          <td className="py-2.5 px-3 font-data text-zinc-300 text-xs whitespace-nowrap">{formatTs(t.buy_timestamp)}</td>
                          <td className="py-2.5 px-3 font-data text-zinc-300 text-xs whitespace-nowrap">{formatTs(t.sell_timestamp)}</td>
                          <td className="text-right py-2.5 px-3 font-data text-zinc-300">{t.buy_price.toLocaleString()}</td>
                          <td className="text-right py-2.5 px-3 font-data text-zinc-300">{t.sell_price.toLocaleString()}</td>
                          <td className="text-right py-2.5 px-3">
                            <span
                              className={`inline-block px-2 py-0.5 rounded-md text-xs font-semibold font-data ${
                                t.pnl_pct >= 0
                                  ? "bg-emerald-500/15 text-emerald-400"
                                  : "bg-rose-500/15 text-rose-400"
                              }`}
                            >
                              {(t.pnl_pct * 100).toFixed(2)}%
                            </span>
                          </td>
                          <td className="text-right py-2.5 px-3 font-data">
                            <span className={cumReturns[i] >= 0 ? "text-emerald-400" : "text-rose-400"}>
                              {(cumReturns[i] * 100).toFixed(2)}%
                            </span>
                          </td>
                          <td className="text-right py-2.5 px-3 font-data text-zinc-400">{t.hold_bars}</td>
                          <td className="py-2.5 px-3 text-sky-400 text-xs">{t.buy_signal || "—"}</td>
                          <td className="py-2.5 px-3 text-amber-400 text-xs">
                            {t.sell_signal === "liquidation" ? "강제청산" : t.sell_signal === "ltv_cover" ? "LTV 청산" : t.sell_signal || "—"}
                          </td>
                        </tr>
                      ))}
                      {openLeg && (
                        <tr className="border-b border-[#1e1e26]/50 bg-amber-500/5">
                          <td className="py-2.5 px-3 text-zinc-500">{result.trades.length + 1}</td>
                          {hasShort && (
                            <td className="py-2.5 px-3 text-xs whitespace-nowrap text-zinc-400">
                              {result.last_position === -1 ? "숏" : "롱"}
                            </td>
                          )}
                          <td className="py-2.5 px-3 font-data text-zinc-400 text-xs whitespace-nowrap">—</td>
                          <td className="py-2.5 px-3 text-xs whitespace-nowrap">
                            <span className="inline-block px-2 py-0.5 rounded-md bg-amber-500/20 text-amber-300 font-semibold">
                              open
                            </span>
                          </td>
                          <td className="text-right py-2.5 px-3 font-data text-zinc-300">{openLeg.buy_price.toLocaleString()}</td>
                          <td className="text-right py-2.5 px-3 font-data text-zinc-500">—</td>
                          <td className="text-right py-2.5 px-3">
                            <span
                              className={`inline-block px-2 py-0.5 rounded-md text-xs font-semibold font-data ${
                                openLeg.unrealized_pnl >= 0
                                  ? "bg-emerald-500/15 text-emerald-400"
                                  : "bg-rose-500/15 text-rose-400"
                              }`}
                            >
                              {(openLeg.unrealized_pnl * 100).toFixed(2)}%
                            </span>
                          </td>
                          <td className="text-right py-2.5 px-3 font-data">
                            <span className={openLeg.cum_return >= 0 ? "text-emerald-400" : "text-rose-400"}>
                              {(openLeg.cum_return * 100).toFixed(2)}%
                            </span>
                          </td>
                          <td className="text-right py-2.5 px-3 font-data text-zinc-500">—</td>
                          <td className="py-2.5 px-3 text-zinc-500 text-xs">—</td>
                          <td className="py-2.5 px-3 text-zinc-500 text-xs">—</td>
                        </tr>
                      )}
                    </tbody>
                  </table>
                </div>
              </CardContent>
              )}
            </Card>
          )}

          {/* Signal timeline (collapsible) */}
          {result.signal_log && result.signal_log.length > 0 && (
            <Card>
              <CardHeader
                className="cursor-pointer select-none hover:bg-[#141419] transition-colors"
              >
                <div
                  className="flex items-center gap-2"
                  onClick={() => setSignalTimelineOpen((v) => !v)}
                >
                  {signalTimelineOpen ? (
                    <ChevronDown size={14} className="text-zinc-500" />
                  ) : (
                    <ChevronRight size={14} className="text-zinc-500" />
                  )}
                  <h2 className="text-sm font-semibold text-zinc-300">
                    Signal Timeline{" "}
                    <span className="text-xs font-normal text-zinc-500">
                      ({result.signal_log.length} state transitions)
                    </span>
                  </h2>
                </div>
              </CardHeader>
              {signalTimelineOpen && (
              <CardContent className="p-0">
                <div className="overflow-x-auto max-h-[400px] overflow-y-auto">
                  <table className="w-full text-sm">
                    <thead className="sticky top-0 bg-[#0c0c0f]">
                      <tr className="border-b border-[#1e1e26]">
                        <th className="text-left py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Bar</th>
                        <th className="text-left py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Timestamp</th>
                        <th className="text-left py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Signal</th>
                        <th className="text-right py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Price</th>
                        <th className="text-center py-2.5 px-3 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">Pos</th>
                      </tr>
                    </thead>
                    <tbody>
                      {result.signal_log.map((s, i) => (
                        <tr key={i} className="border-b border-[#1e1e26]/50 hover:bg-[#141419] transition-colors">
                          <td className="py-2 px-3 font-data text-zinc-500">{s.index}</td>
                          <td className="py-2 px-3 font-data text-zinc-400 text-xs">{s.timestamp.slice(0, 16).replace("T", " ")}</td>
                          <td className="py-2 px-3">
                            <span className={`inline-block px-2 py-0.5 rounded-md text-xs font-semibold ${signalBadgeClass(s.signal_type)}`}>
                              {s.signal_type}
                            </span>
                          </td>
                          <td className="text-right py-2 px-3 font-data text-zinc-300">{s.price.toLocaleString()}</td>
                          <td className="text-center py-2 px-3 font-data text-zinc-400">{s.position}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </CardContent>
              )}
            </Card>
          )}
        </>
      )}
      </>)}

      {showSavePreset && (
        <SavePresetDialog
          strategyKey={selectedStrategy}
          market={market}
          timeframe={timeframe}
          since={since}
          until={until}
          onClose={() => setShowSavePreset(false)}
          onSubmit={handleSavePreset}
        />
      )}

      {showLoadPreset && (
        <LoadPresetDialog
          strategyKey={selectedStrategy}
          onClose={() => setShowLoadPreset(false)}
          onSelect={handleLoadPreset}
        />
      )}
    </div>
  );
}

function formatTs(ts: string | undefined | null, dateOnly = false): string {
  if (!ts) return "—";
  const s = ts.replace("T", " ");
  return dateOnly ? s.slice(0, 10) : s.slice(0, 16);
}

function signalBadgeClass(signal: string): string {
  switch (signal) {
    case "buy":
      return "bg-sky-500/20 text-sky-300";
    case "sell":
      return "bg-amber-500/20 text-amber-300";
    case "buy ready":
      return "bg-sky-500/10 text-sky-400";
    case "sell ready":
      return "bg-amber-500/10 text-amber-400";
    case "hold":
      return "bg-emerald-500/10 text-emerald-400";
    case "short":
      return "bg-fuchsia-500/20 text-fuchsia-300";
    case "short hold":
      return "bg-fuchsia-500/10 text-fuchsia-400";
    case "cover":
      return "bg-violet-500/20 text-violet-300";
    default:
      return "bg-zinc-700/30 text-zinc-400";
  }
}
