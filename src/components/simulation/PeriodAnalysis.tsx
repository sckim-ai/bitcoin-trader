import { useMemo } from "react";
import ReactECharts from "echarts-for-react";
import { Play } from "lucide-react";
import { useSimulationStore, type Granularity } from "../../stores/simulationStore";
import { Card, CardContent, CardHeader } from "../ui/Card";
import { Button } from "../ui/Button";
import { Select } from "../ui/Select";

const GRANULARITY_OPTIONS = [
  { value: "month", label: "월" },
  { value: "quarter", label: "분기" },
  { value: "half", label: "반기" },
  { value: "year", label: "연" },
];

const AMBER = "#f59e0b";
const BH_COLOR = "#7c93b5";
const AXIS = { axisLine: { lineStyle: { color: "#374151" } }, axisLabel: { color: "#9ca3af" } };
const SPLIT = { lineStyle: { color: "#1f2937" } };

const pct = (n: number, digits = 1) => `${n >= 0 ? "+" : ""}${n.toFixed(digits)}%`;
const neg = (n: number) => `−${Math.abs(n).toFixed(1)}%`;
const tone = (n: number) => (n >= 0 ? "text-emerald-400" : "text-rose-400");

function Kpi({ label, value, sub, valueClass = "text-zinc-100" }: {
  label: string;
  value: string;
  sub?: string;
  valueClass?: string;
}) {
  return (
    <div className="bg-[#0c0c0f] border border-[#1e1e26] rounded-xl px-4 py-3.5">
      <p className="text-xs font-medium text-zinc-500 mb-1.5">{label}</p>
      <p className={`text-xl font-semibold tabular-nums ${valueClass}`}>{value}</p>
      <p className="text-[11px] text-zinc-500 mt-1 tabular-nums min-h-[1rem]">{sub ?? ""}</p>
    </div>
  );
}

export default function PeriodAnalysis() {
  const {
    granularity,
    setGranularity,
    periodReport: report,
    periodLoading,
    periodError,
    runPeriodAnalysis,
    selectedStrategy,
    market,
  } = useSimulationStore();

  const bhName = `${market} 단순 보유`;
  const hasData = !!report && report.rows.length > 0;
  const s = report?.summary;

  const cumOption = useMemo(() => {
    if (!report) return null;
    return {
      backgroundColor: "transparent",
      legend: { data: ["전략", bhName], textStyle: { color: "#9ca3af" }, top: 0 },
      grid: { left: 50, right: 20, top: 30, bottom: 30 },
      tooltip: { trigger: "axis" as const },
      xAxis: { type: "category" as const, data: report.equity.map((p) => p.ts), ...AXIS },
      yAxis: { type: "log" as const, scale: true, ...AXIS, splitLine: SPLIT },
      series: [
        { name: "전략", type: "line", showSymbol: false, data: report.equity.map((p) => p.strategy), lineStyle: { color: AMBER, width: 2 }, itemStyle: { color: AMBER } },
        { name: bhName, type: "line", showSymbol: false, data: report.equity.map((p) => p.bh), lineStyle: { color: BH_COLOR, width: 1.5 }, itemStyle: { color: BH_COLOR } },
      ],
    };
  }, [report, bhName]);

  // Underwater curve: x / runningMax - 1 (percent, <= 0)
  const ddOption = useMemo(() => {
    if (!report) return null;
    const uw = (vals: number[]) => {
      let peak = -Infinity;
      return vals.map((v) => {
        peak = Math.max(peak, v);
        return +((v / peak - 1) * 100).toFixed(2);
      });
    };
    return {
      backgroundColor: "transparent",
      legend: { data: ["전략", bhName], textStyle: { color: "#9ca3af" }, top: 0 },
      grid: { left: 50, right: 20, top: 30, bottom: 30 },
      tooltip: { trigger: "axis" as const, valueFormatter: (v: unknown) => `${v}%` },
      xAxis: { type: "category" as const, data: report.equity.map((p) => p.ts), ...AXIS },
      yAxis: { type: "value" as const, max: 0, axisLabel: { color: "#9ca3af", formatter: "{value}%" }, axisLine: AXIS.axisLine, splitLine: SPLIT },
      series: [
        { name: "전략", type: "line", showSymbol: false, data: uw(report.equity.map((p) => p.strategy)), lineStyle: { color: AMBER, width: 1.5 }, itemStyle: { color: AMBER }, areaStyle: { color: "rgba(245,158,11,0.15)" } },
        { name: bhName, type: "line", showSymbol: false, data: uw(report.equity.map((p) => p.bh)), lineStyle: { color: BH_COLOR, width: 1 }, itemStyle: { color: BH_COLOR } },
      ],
    };
  }, [report, bhName]);

  const scatterOption = useMemo(() => {
    if (!report || report.rows.length === 0) return null;
    const vals = report.rows.flatMap((r) => [r.bh, r.ret]);
    const lo = Math.floor(Math.min(...vals, 0));
    const hi = Math.ceil(Math.max(...vals, 0));
    return {
      backgroundColor: "transparent",
      grid: { left: 55, right: 20, top: 20, bottom: 40 },
      tooltip: {
        formatter: (p: { data: [number, number, string] }) =>
          `${p.data[2]}<br/>단순 보유 ${pct(p.data[0])} · 전략 ${pct(p.data[1])}`,
      },
      xAxis: { type: "value" as const, name: "단순 보유 (%)", nameLocation: "middle" as const, nameGap: 25, nameTextStyle: { color: "#9ca3af" }, min: lo, max: hi, ...AXIS, splitLine: SPLIT },
      yAxis: { type: "value" as const, name: "전략 (%)", nameTextStyle: { color: "#9ca3af" }, min: lo, max: hi, ...AXIS, splitLine: SPLIT },
      series: [
        {
          type: "scatter",
          symbolSize: 10,
          data: report.rows.map((r) => [r.bh, r.ret, r.start]),
          itemStyle: { color: AMBER },
          markLine: {
            silent: true,
            symbol: "none",
            label: { show: false },
            lineStyle: { color: "#6b7280", type: "dashed" as const },
            data: [[{ coord: [lo, lo] }, { coord: [hi, hi] }]],
          },
        },
      ],
    };
  }, [report]);

  return (
    <div className="space-y-6">
      <div className="flex items-end gap-3 flex-wrap">
        <div className="w-40">
          <Select
            label="구간 단위"
            value={granularity}
            onChange={(e) => setGranularity(e.target.value as Granularity)}
            options={GRANULARITY_OPTIONS}
          />
        </div>
        <Button onClick={() => void runPeriodAnalysis()} disabled={periodLoading || !selectedStrategy}>
          {periodLoading ? (
            <>
              <div className="w-4 h-4 border-2 border-black/30 border-t-black rounded-full animate-spin" />
              분석 중...
            </>
          ) : (
            <>
              <Play size={16} />
              기간 분석 실행
            </>
          )}
        </Button>
      </div>

      {periodError && (
        <div className="bg-rose-500/10 border border-rose-500/20 rounded-xl px-4 py-3 text-rose-400 text-sm">
          {periodError}
        </div>
      )}

      {!report && !periodLoading && !periodError && (
        <p className="text-sm text-zinc-500">구간 단위를 고르고 "기간 분석 실행"을 누르세요.</p>
      )}

      {report && s && (
        <>
          <div className="grid grid-cols-2 md:grid-cols-3 xl:grid-cols-6 gap-4">
            <Kpi
              label="누적 수익"
              value={hasData ? pct(s.cum) : "—"}
              sub={hasData ? `단순 보유 ${pct(s.bh_cum)}` : undefined}
              valueClass={hasData ? tone(s.cum) : undefined}
            />
            <Kpi
              label="최대 낙폭"
              value={hasData ? neg(s.max_dd) : "—"}
              sub={hasData ? `단순 보유 ${neg(s.bh_max_dd)}` : undefined}
              valueClass={hasData ? "text-rose-400" : undefined}
            />
            <Kpi
              label="최악 구간"
              value={hasData ? pct(s.worst) : "—"}
              sub={hasData ? `최고 ${pct(s.best)}` : undefined}
              valueClass={hasData ? tone(s.worst) : undefined}
            />
            <Kpi
              label="단순 보유보다 나은 구간"
              value={hasData ? `${s.beat} / ${report.rows.length}` : "—"}
            />
            <Kpi label="상승 포착률" value={s.up_capture == null ? "—" : `${s.up_capture.toFixed(0)}%`} />
            <Kpi label="하락 방어율" value={s.down_defense == null ? "—" : `${s.down_defense.toFixed(0)}%`} />
          </div>

          {hasData && cumOption && ddOption && scatterOption && (
            <>
              <Card>
                <CardHeader>
                  <h2 className="text-sm font-semibold text-zinc-300">누적 수익 (로그 축)</h2>
                </CardHeader>
                <CardContent>
                  <ReactECharts option={cumOption} style={{ height: 320 }} notMerge />
                </CardContent>
              </Card>

              <Card>
                <CardHeader>
                  <h2 className="text-sm font-semibold text-zinc-300">낙폭 (고점 대비)</h2>
                </CardHeader>
                <CardContent>
                  <ReactECharts option={ddOption} style={{ height: 220 }} notMerge />
                </CardContent>
              </Card>

              <Card>
                <CardHeader>
                  <h2 className="text-sm font-semibold text-zinc-300">구간별 성과</h2>
                </CardHeader>
                <CardContent className="overflow-x-auto">
                  <table className="w-full text-sm tabular-nums">
                    <thead>
                      <tr className="text-xs text-zinc-500 border-b border-[#1e1e26]">
                        <th className="text-left py-2 px-3 font-medium">구간</th>
                        <th className="text-right py-2 px-3 font-medium">단순 보유</th>
                        <th className="text-right py-2 px-3 font-medium">전략</th>
                        <th className="text-right py-2 px-3 font-medium">차이</th>
                        <th className="text-right py-2 px-3 font-medium">거래</th>
                        <th className="text-right py-2 px-3 font-medium">승률</th>
                        <th className="text-right py-2 px-3 font-medium">구간 MDD</th>
                      </tr>
                    </thead>
                    <tbody>
                      {report.rows.map((r) => {
                        const diff = r.ret - r.bh;
                        return (
                          <tr key={r.start} className="border-b border-[#1e1e26]/50 hover:bg-[#141419] transition-colors">
                            <td className="py-2 px-3 text-zinc-300">{r.start} ~ {r.end}</td>
                            <td className="text-right py-2 px-3 text-zinc-400">{pct(r.bh)}</td>
                            <td className="text-right py-2 px-3 text-zinc-300">{pct(r.ret)}</td>
                            <td className={`text-right py-2 px-3 ${tone(diff)}`}>{pct(diff)}</td>
                            <td className="text-right py-2 px-3 text-zinc-400">{r.trades}</td>
                            <td className="text-right py-2 px-3 text-zinc-400">
                              {r.trades > 0 ? `${((r.wins / r.trades) * 100).toFixed(0)}% (${r.wins}/${r.trades})` : "—"}
                            </td>
                            <td className="text-right py-2 px-3 text-rose-400">{neg(r.max_dd)}</td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                </CardContent>
              </Card>

              <Card>
                <CardHeader>
                  <h2 className="text-sm font-semibold text-zinc-300">국면 산점도 (대각선 위 = 단순 보유보다 나음)</h2>
                </CardHeader>
                <CardContent>
                  <ReactECharts option={scatterOption} style={{ height: 320 }} notMerge />
                </CardContent>
              </Card>
            </>
          )}
        </>
      )}
    </div>
  );
}
