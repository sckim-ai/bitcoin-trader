import ReactECharts from "echarts-for-react";

export interface HoldoutPoint {
  /** Holdout total return %, x-axis. */
  ret: number;
  /** Holdout win rate %, y-axis. */
  winRate: number;
  trades: number;
  /** In-sample total return % — tooltip only. */
  inSample: number;
}

interface Props {
  points: HoldoutPoint[];
}

/// Holdout 구간 성과 산점도 — 위 Pareto 차트와 같은 방향(x 수익, y 승률)으로 각 해의 holdout 성과를 본다.
/// IS 수익은 holdout보다 수천 배 커서 같은 축에 두면 holdout 점이 0선에 눌리므로 툴팁에만 표시.
/// 색: 수익 ≥ 0 초록, < 0 빨강, 거래 0건 회색(승률·수익이 의미 없음).
export default function HoldoutScatter({ points }: Props) {
  const data = points
    .filter((p) => Number.isFinite(p.ret) && Number.isFinite(p.winRate))
    .map((p) => ({ value: [p.ret, p.winRate], trades: p.trades, inSample: p.inSample }));

  const axis = (name: string) => ({
    type: "value" as const,
    scale: true,
    name,
    nameTextStyle: { color: "#9ca3af" },
    axisLine: { lineStyle: { color: "#374151" } },
    axisLabel: { color: "#9ca3af" },
    splitLine: { lineStyle: { color: "#1f2937" } },
  });

  const option = {
    backgroundColor: "transparent",
    title: {
      text: "Holdout Return vs Win Rate",
      textStyle: { color: "#e5e7eb", fontSize: 14 },
      left: "center",
    },
    tooltip: {
      trigger: "item" as const,
      formatter: (p: { data: { value: number[]; trades: number; inSample: number } }) =>
        `Holdout Return: ${p.data.value[0].toFixed(2)}%<br/>Holdout Win%: ${p.data.value[1].toFixed(1)}%<br/>` +
        `Holdout Trades: ${p.data.trades}<br/>In-sample Return: ${p.data.inSample.toFixed(2)}%`,
    },
    // 실행 중 세대마다 데이터가 바뀌면 점 위치는 이동 애니메이션 중인데 색은 즉시 바뀌어
    // 음수 수익 위치에 초록 점이 보이는 식으로 어긋났다(2026-10-29) → 애니메이션 끔.
    animation: false,
    grid: { left: 60, right: 30, top: 50, bottom: 50 },
    xAxis: { ...axis("Holdout Return (%)"), nameLocation: "middle" as const, nameGap: 30 },
    yAxis: axis("Holdout Win Rate (%)"),
    series: [
      {
        type: "scatter",
        symbolSize: 10,
        data,
        itemStyle: {
          color: (p: { data: { value: number[]; trades: number } }) =>
            p.data.trades === 0 ? "#6b7280" : p.data.value[0] >= 0 ? "#22c55e" : "#f43f5e",
        },
        // 수익 0% 기준선
        markLine: {
          silent: true,
          symbol: "none",
          label: { show: false },
          lineStyle: { color: "#6b7280", type: "dashed" },
          data: [{ xAxis: 0 }],
        },
      },
    ],
  };

  return <ReactECharts option={option} style={{ height: 350 }} theme="dark" notMerge />;
}
