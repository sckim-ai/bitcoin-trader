import ReactECharts from "echarts-for-react";
import type { ParetoSolution } from "../../types";

export interface ChartAxis {
  key: string;
  label: string;
}

interface Props {
  solutions: ParetoSolution[];
  x: ChartAxis;
  y: ChartAxis;
}

export default function ParetoChart({ solutions, x, y }: Props) {
  // [x, y, 원래 번호, rank] — 해당 지표가 없는 솔루션(예: OOS 미계산 run)은 점을 찍지 않는다.
  // Pareto front(rank 0)를 나머지 위에 그리도록 뒤에 둔다.
  const points = solutions
    .flatMap((s, i) => {
      const vx = axisValue(s, x.key);
      const vy = axisValue(s, y.key);
      return vx !== null && vy !== null ? [[vx, vy, i + 1, s.rank]] : [];
    })
    .sort((a, b) => (b[3] === 0 ? 0 : 1) - (a[3] === 0 ? 0 : 1));

  const axisStyle = {
    nameTextStyle: { color: "#9ca3af" },
    axisLine: { lineStyle: { color: "#374151" } },
    axisLabel: { color: "#9ca3af" },
    splitLine: { lineStyle: { color: "#1f2937" } },
    scale: true,
  };

  const option = {
    backgroundColor: "transparent",
    tooltip: {
      trigger: "item" as const,
      formatter: (p: { value: number[] }) =>
        `#${p.value[2]}${p.value[3] === 0 ? " · Pareto" : ` · rank ${p.value[3]}`}<br/>${x.label}: ${p.value[0].toFixed(2)}<br/>${y.label}: ${p.value[1].toFixed(2)}`,
    },
    // 실행 중 세대마다 데이터가 바뀌면 점 위치는 이전 자리에서 이동 애니메이션하는데 색은 즉시 바뀌어
    // 점-색이 어긋나 보인다(2026-10-29 Holdout 차트에서 확인) → 애니메이션 끔.
    animation: false,
    grid: { left: 60, right: 30, top: 30, bottom: 50 },
    xAxis: { ...axisStyle, name: x.label, nameLocation: "middle" as const, nameGap: 30 },
    yAxis: { ...axisStyle, name: y.label },
    series: [
      {
        type: "scatter",
        symbolSize: 10,
        data: points,
        itemStyle: {
          color: (p: { value: number[] }) => (p.value[3] === 0 ? "#8b5cf6" : "rgba(113,113,122,0.45)"),
        },
      },
    ],
  };

  return (
    <div className="relative">
      <ReactECharts option={option} style={{ height: 350 }} theme="dark" notMerge />
      {points.length === 0 && (
        <div className="absolute inset-0 flex items-center justify-center text-xs text-zinc-500">
          선택한 축 지표가 이 run에서 계산되지 않았습니다
        </div>
      )}
    </div>
  );
}

function axisValue(s: ParetoSolution, key: string): number | null {
  const value =
    s.metrics?.[key] ??
    // Legacy run: total_return / win_rate만 첫 두 objective로 저장됨.
    (key === "total_return" ? s.objectives?.[0] : key === "win_rate" ? s.objectives?.[1] : undefined);
  return value !== undefined && Number.isFinite(value) ? value : null;
}
