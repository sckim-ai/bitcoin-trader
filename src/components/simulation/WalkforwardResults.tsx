import { useMemo, useState } from "react";
import ReactECharts from "echarts-for-react";
import { useWalkforwardStore } from "../../stores/walkforwardStore";
import { Card, CardContent, CardHeader } from "../ui/Card";
import { completeRepeatRows, cumPaths, summarize } from "../../lib/walkforwardStats";
import { Button } from "../ui/Button";
import { Select } from "../ui/Select";
import ParamDriftChart from "./ParamDriftChart";
import SavePresetDialog from "../live/SavePresetDialog";
import { savePreset } from "../../lib/live";
import type { WalkforwardFoldRow } from "../../types";

const COLORS = ["#f59e0b", "#34d399", "#a78bfa", "#f472b6", "#38bdf8", "#fb923c", "#a3e635", "#e879f9"];
const BH_COLOR = "#7c93b5";
const AXIS = { axisLine: { lineStyle: { color: "#374151" } }, axisLabel: { color: "#9ca3af" } };
const SPLIT = { lineStyle: { color: "#1f2937" } };

// 백엔드 ret·bh는 비율(0.05 = 5%) → 화면은 %.
const pct = (f: number, digits = 1) => `${f >= 0 ? "+" : "−"}${Math.abs(f * 100).toFixed(digits)}%`;
const tone = (f: number) => (f >= 0 ? "text-emerald-400" : "text-rose-400");
const mean = (a: number[]) => a.reduce((s, v) => s + v, 0) / a.length;

const marketOf = (configJson: string) => {
  try { return (JSON.parse(configJson) as { market?: string }).market ?? "ETH"; } catch { return "ETH"; }
};

/** SQLite CURRENT_TIMESTAMP(UTC, "YYYY-MM-DD HH:MM:SS") → 로컬 "YYYY-MM-DD HH:mm" */
const localTime = (s: string) => {
  const d = new Date(s.replace(" ", "T") + "Z");
  if (isNaN(d.getTime())) return s.slice(0, 16);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
};

type Band ={ mean: number; min: number; max: number };

/** 경로별 길이가 달라도(취소된 실행) 인덱스마다 존재하는 반복만으로 [평균, 최소, 최대] 성장배수를 낸다. */
function growthBand(paths: number[][], n: number): (Band | null)[] {
  return Array.from({ length: n }, (_, i) => {
    const v = paths.filter((p) => p.length > i).map((p) => 1 + p[i]);
    return v.length ? { mean: mean(v), min: Math.min(...v), max: Math.max(...v) } : null;
  });
}

type CustomApi = { value: (d: number) => number | null; coord: (v: number[]) => number[] };

/** 구간 fold_index마다 첫 행(날짜·bh는 전략·반복과 무관)을 모은 기준 구간 목록 */
function refFolds(rows: WalkforwardFoldRow[]) {
  const byIdx = new Map<number, WalkforwardFoldRow>();
  for (const r of rows) if (!byIdx.has(r.fold_index)) byIdx.set(r.fold_index, r);
  return [...byIdx.entries()].sort((a, b) => a[0] - b[0]).map(([, r]) => r);
}

function buildCumOption(all: WalkforwardFoldRow[], keys: string[], market: string) {
  const rows = completeRepeatRows(all);
  const first = refFolds(all);
  const ends = ["시작", ...first.map((r) => r.test_end)];
  const n = first.length;
  let bh = 1;
  const bhLine = [1, ...first.map((r) => (bh *= 1 + r.bh))];

  const series: object[] = [];
  keys.forEach((k, ci) => {
    const color = COLORS[ci % COLORS.length];
    const band = [
      { mean: 1, min: 1, max: 1 } as Band | null,
      ...growthBand(cumPaths(rows.filter((r) => r.strategy_key === k)), n),
    ];
    series.push({
      name: k, type: "line", showSymbol: false, z: 3,
      data: band.map((b) => b?.mean ?? null),
      lineStyle: { color, width: 2 }, itemStyle: { color },
    });
    // 최소~최대 띠: 인접 점 사이를 사각형으로 채운다 (로그 축에서도 동작).
    series.push({
      name: `${k} 범위`, type: "custom", silent: true, z: 1, tooltip: { show: false },
      encode: { x: 0, y: [1, 2] },
      data: band.slice(0, -1).map((b, i) => {
        const nx = band[i + 1];
        return b && nx ? [i, b.min, b.max, nx.min, nx.max] : [i, null, null, null, null];
      }),
      renderItem: (_p: unknown, api: CustomApi) => {
        const [i, a, b, c, d] = [0, 1, 2, 3, 4].map((j) => api.value(j));
        if (i == null || a == null || b == null || c == null || d == null) return { type: "group", children: [] };
        return {
          type: "polygon",
          shape: { points: [api.coord([i, a]), api.coord([i + 1, c]), api.coord([i + 1, d]), api.coord([i, b])] },
          style: { fill: color, opacity: 0.15 },
        };
      },
    });
  });
  series.push({
    name: `${market} 단순 보유`, type: "line", showSymbol: false, data: bhLine,
    lineStyle: { color: BH_COLOR, width: 1.5, type: "dashed" }, itemStyle: { color: BH_COLOR },
  });

  return {
    backgroundColor: "transparent",
    legend: { data: [...keys, `${market} 단순 보유`], textStyle: { color: "#9ca3af" }, top: 0 },
    grid: { left: 50, right: 20, top: 30, bottom: 30 },
    tooltip: { trigger: "axis" as const, valueFormatter: (v: unknown) => (typeof v === "number" ? `×${v.toFixed(2)}` : "") },
    xAxis: { type: "category" as const, data: ends, ...AXIS },
    yAxis: { type: "log" as const, scale: true, ...AXIS, splitLine: SPLIT },
    series,
  };
}

function exportCsv(runId: number, rows: WalkforwardFoldRow[]) {
  const paramKeys = [...new Set(rows.flatMap((r) => Object.keys(r.params)))].sort();
  const header = ["strategy_key", "repeat", "fold_index", "test_start", "test_end", "ret", "bh", "trades", "wins", "max_dd", ...paramKeys];
  const lines = rows.map((r) =>
    [r.strategy_key, r.repeat, r.fold_index, r.test_start, r.test_end, r.ret, r.bh, r.trades, r.wins, r.max_dd, ...paramKeys.map((k) => r.params[k] ?? "")].join(","),
  );
  const blob = new Blob([[header.join(","), ...lines].join("\n")], { type: "text/csv" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = `walkforward_run${runId}.csv`;
  a.click();
  URL.revokeObjectURL(url);
}

/** 저장된 이전 검증 불러오기. 실행 중에는 진행 중인 결과를 덮지 않도록 막는다. */
function RunPicker() {
  const runs = useWalkforwardStore((s) => s.runs);
  const running = useWalkforwardStore((s) => s.running);
  const current = useWalkforwardStore((s) => s.detail?.summary.id);
  if (runs.length === 0) return null;
  return (
    <div className="w-72">
      <Select
        value={current != null && runs.some((r) => r.id === current) ? String(current) : ""}
        disabled={running}
        onChange={(e) => e.target.value && void useWalkforwardStore.getState().load(Number(e.target.value))}
        options={[
          { value: "", label: "이전 검증 불러오기…" },
          ...runs.map((r) => ({ value: String(r.id), label: `#${r.id} · ${localTime(r.created_at)} · ${r.status} · ${r.strategies.join(", ")}` })),
        ]}
      />
    </div>
  );
}

export default function WalkforwardResults() {
  const detail = useWalkforwardStore((s) => s.detail);
  const [stratPick, setStratPick] = useState("");
  const [showSave, setShowSave] = useState(false);

  const view = useMemo(() => {
    if (!detail || detail.folds.length === 0) return null;
    const rows = detail.folds;
    const present = [...new Set(rows.map((r) => r.strategy_key))].sort();
    // t 기준 = 실행 때 처음 선택한 전략 (config_json.strategies[0]). 파싱 실패·결과에 없으면 정렬 첫 전략.
    let baseline = present[0];
    try {
      const first = (JSON.parse(detail.summary.config_json) as { strategies?: string[] }).strategies?.[0];
      if (first && present.includes(first)) baseline = first;
    } catch { /* fallback */ }
    const sums = summarize(rows, baseline);
    const keys = sums.map((s) => s.key);
    const done = sums.filter((s) => s.completeRepeats > 0).map((s) => s.completeRepeats);
    const repeats = done.length ? Math.max(...done) : 0;
    const lim = sums.flatMap((s) => s.folds.flatMap((f) => [f.bh * 100, f.mean * 100]));
    const lo = Math.floor(Math.min(...lim, 0));
    const hi = Math.ceil(Math.max(...lim, 0));
    const scatter = {
      backgroundColor: "transparent",
      legend: { data: keys, textStyle: { color: "#9ca3af" }, top: 0 },
      grid: { left: 55, right: 20, top: 30, bottom: 40 },
      tooltip: {
        formatter: (p: { seriesName: string; data: [number, number, string] }) =>
          `${p.seriesName} · ${p.data[2]}<br/>단순 보유 ${p.data[0].toFixed(1)}% · 전략 ${p.data[1].toFixed(1)}%`,
      },
      xAxis: { type: "value" as const, name: "단순 보유 (%)", nameLocation: "middle" as const, nameGap: 25, nameTextStyle: { color: "#9ca3af" }, min: lo, max: hi, ...AXIS, splitLine: SPLIT },
      yAxis: { type: "value" as const, name: "전략 구간 평균 (%)", nameTextStyle: { color: "#9ca3af" }, min: lo, max: hi, ...AXIS, splitLine: SPLIT },
      series: sums.map((s, i) => ({
        name: s.key, type: "scatter", symbolSize: 9,
        data: s.folds.map((f) => [f.bh * 100, f.mean * 100, f.start]),
        itemStyle: { color: COLORS[i % COLORS.length] },
        ...(i === 0 && {
          markLine: {
            silent: true, symbol: "none", label: { show: false },
            lineStyle: { color: "#6b7280", type: "dashed" as const },
            data: [[{ coord: [lo, lo] }, { coord: [hi, hi] }]],
          },
        }),
      })),
    };
    return { sums, keys, baseline, refs: refFolds(rows), repeats, cum: buildCumOption(rows, keys, marketOf(detail.summary.config_json)), scatter };
  }, [detail]);

  if (!detail) return <RunPicker />;
  if (!view) return (<div className="space-y-3"><RunPicker /><p className="text-sm text-zinc-500">결과 구간이 없습니다 ({detail.summary.status}).</p></div>);
  const { sums, keys, baseline, refs, repeats, cum, scatter } = view;
  const th = "text-right py-2 px-3 font-medium";
  const strategy = keys.includes(stratPick) ? stratPick : keys[0];

  // 최근(마지막) 구간·첫 반복의 파라미터를 프리셋으로 저장
  const lastFold = detail.folds
    .filter((r) => r.strategy_key === strategy && r.repeat === 0)
    .reduce<WalkforwardFoldRow | null>((m, r) => (!m || r.fold_index > m.fold_index ? r : m), null);
  const market = marketOf(detail.summary.config_json);
  const handleSavePreset = async (name: string) => {
    if (!lastFold) return;
    await savePreset({
      name,
      strategy_key: strategy,
      market,
      timeframe: "hour",
      since_ts: lastFold.test_start,
      until_ts: lastFold.test_end,
      partial_params: lastFold.params,
      source: "manual",
      baseline_return: lastFold.ret * 100,
      baseline_trades: lastFold.trades,
    });
  };

  return (
    <div className="space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className="text-xs text-zinc-500">
          실행 #{detail.summary.id} · {detail.summary.status} · 반복 {repeats}회
          {detail.summary.status !== "completed" && " (부분 결과: 모든 구간을 끝낸 반복만 집계)"} · t 기준: {baseline}
        </p>
        <div className="flex items-center gap-2">
          <RunPicker />
          <Button variant="secondary" size="sm" onClick={() => exportCsv(detail.summary.id, detail.folds)}>CSV 내보내기</Button>
        </div>
      </div>

      <Card>
        <CardHeader><h2 className="text-sm font-semibold text-zinc-300">전략 비교</h2></CardHeader>
        <CardContent className="overflow-x-auto">
          <table className="w-full text-sm tabular-nums">
            <thead>
              <tr className="text-xs text-zinc-500 border-b border-[#1e1e26]">
                <th className="text-left py-2 px-3 font-medium">전략</th>
                <th className={th}>누적</th>
                <th className={th}>범위(반복)</th>
                <th className={th}>최악 구간</th>
                <th className={th}>구간 Sharpe</th>
                <th className={th}>승률</th>
                <th className={th}>거래/반복</th>
                <th className={th}>t vs {baseline}</th>
              </tr>
            </thead>
            <tbody>
              {sums.map((s) => (
                <tr key={s.key} className="border-b border-[#1e1e26]/50 hover:bg-[#141419] transition-colors">
                  <td className="py-2 px-3 text-zinc-200 font-medium">{s.key}</td>
                  {s.completeRepeats === 0 ? (
                    <td colSpan={7} className="text-right py-2 px-3 text-zinc-500">완료된 반복 없음</td>
                  ) : (<>
                  <td className={`text-right py-2 px-3 ${tone(s.cumMean)}`}>{pct(s.cumMean, 0)}</td>
                  <td className="text-right py-2 px-3 text-zinc-400">{pct(s.cumMin, 0)} ~ {pct(s.cumMax, 0)}</td>
                  <td className={`text-right py-2 px-3 ${tone(s.worstFold)}`}>{pct(s.worstFold)}</td>
                  <td className="text-right py-2 px-3 text-zinc-300">{s.foldSharpe.toFixed(2)}</td>
                  <td className="text-right py-2 px-3 text-zinc-300">{(s.winRate * 100).toFixed(0)}%</td>
                  <td className="text-right py-2 px-3 text-zinc-400">{s.tradesPerRepeat.toFixed(1)}</td>
                  <td className="text-right py-2 px-3 text-zinc-400">{s.tVsBaseline == null ? "—" : s.tVsBaseline.toFixed(2)}</td>
                  </>)}
                </tr>
              ))}
            </tbody>
          </table>
        </CardContent>
      </Card>

      <Card>
        <CardHeader><h2 className="text-sm font-semibold text-zinc-300">누적 수익 (로그 축, 평균 선 + 최소~최대 띠)</h2></CardHeader>
        <CardContent><ReactECharts option={cum} style={{ height: 340 }} notMerge /></CardContent>
      </Card>

      <Card>
        <CardHeader><h2 className="text-sm font-semibold text-zinc-300">구간별 수익 (반복 평균, 초록 = 단순 보유보다 나음)</h2></CardHeader>
        <CardContent className="overflow-x-auto">
          <table className="w-full text-sm tabular-nums">
            <thead>
              <tr className="text-xs text-zinc-500 border-b border-[#1e1e26]">
                <th className="text-left py-2 px-3 font-medium">시작</th>
                <th className={th}>단순 보유</th>
                {keys.map((k) => <th key={k} className={th}>{k}</th>)}
              </tr>
            </thead>
            <tbody>
              {refs.map((ref, i) => {
                return (
                  <tr key={i} className="border-b border-[#1e1e26]/50 hover:bg-[#141419] transition-colors">
                    <td className="py-2 px-3 text-zinc-300">{ref.test_start}</td>
                    <td className="text-right py-2 px-3 text-zinc-400">{pct(ref.bh)}</td>
                    {sums.map((s) => {
                      const f = s.folds[i];
                      return (
                        <td key={s.key} className={`text-right py-2 px-3 ${f ? (f.mean >= f.bh ? "text-emerald-400" : "text-rose-400") : "text-zinc-600"}`}>
                          {f ? pct(f.mean) : "—"}
                        </td>
                      );
                    })}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </CardContent>
      </Card>

      <Card>
        <CardHeader><h2 className="text-sm font-semibold text-zinc-300">국면 산점도 (대각선 위 = 단순 보유보다 나음)</h2></CardHeader>
        <CardContent><ReactECharts option={scatter} style={{ height: 320 }} notMerge /></CardContent>
      </Card>

      <div className="flex items-center gap-3">
        <div className="w-48">
          <Select value={strategy} onChange={(e) => setStratPick(e.target.value)} options={keys.map((k) => ({ value: k, label: k }))} />
        </div>
        <Button variant="secondary" size="sm" disabled={!lastFold} onClick={() => setShowSave(true)}>
          최근 구간 파라미터를 프리셋으로 저장
        </Button>
      </div>
      <ParamDriftChart rows={detail.folds} strategy={strategy} />
      {showSave && lastFold && (
        <SavePresetDialog
          strategyKey={strategy}
          market={market}
          timeframe="hour"
          since={lastFold.test_start}
          until={lastFold.test_end}
          onClose={() => setShowSave(false)}
          onSubmit={handleSavePreset}
        />
      )}
    </div>
  );
}
