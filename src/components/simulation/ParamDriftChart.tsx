import { useMemo, useState } from "react";
import ReactECharts from "echarts-for-react";
import { Card, CardContent, CardHeader } from "../ui/Card";
import { Select } from "../ui/Select";
import { paramDrift } from "../../lib/walkforwardStats";
import type { WalkforwardFoldRow } from "../../types";

const AXIS = { axisLine: { lineStyle: { color: "#374151" } }, axisLabel: { color: "#9ca3af" } };
const SPLIT = { lineStyle: { color: "#1f2937" } };
const COLOR = "#f59e0b";

type CustomApi = { value: (d: number) => number; coord: (v: number[]) => number[] };

/** 구간별 선택 파라미터의 반복 평균(막대)과 최소~최대(세로 범위). 흔들림이 크면 값이 불안정하다는 뜻. */
export default function ParamDriftChart({ rows, strategy }: { rows: WalkforwardFoldRow[]; strategy: string }) {
  const mine = useMemo(() => rows.filter((r) => r.strategy_key === strategy), [rows, strategy]);
  const keys = useMemo(() => [...new Set(mine.flatMap((r) => Object.keys(r.params)))].sort(), [mine]);
  const [picked, setPicked] = useState("");
  const param = keys.includes(picked) ? picked : keys[0];

  const option = useMemo(() => {
    const d = param ? paramDrift(mine, strategy, param) : [];
    return {
      backgroundColor: "transparent",
      grid: { left: 55, right: 20, top: 20, bottom: 30 },
      tooltip: {
        trigger: "axis" as const,
        formatter: (p: { dataIndex: number }[]) => {
          const x = d[p[0].dataIndex];
          return `${x.start}<br/>평균 ${x.mean.toFixed(4)}<br/>범위 ${x.min.toFixed(4)} ~ ${x.max.toFixed(4)}`;
        },
      },
      xAxis: { type: "category" as const, data: d.map((x) => x.start), ...AXIS },
      yAxis: { type: "value" as const, scale: true, ...AXIS, splitLine: SPLIT },
      series: [
        { type: "bar", data: d.map((x) => x.mean), itemStyle: { color: COLOR, opacity: 0.5 } },
        {
          type: "custom", silent: true, z: 3, tooltip: { show: false },
          encode: { x: 0, y: [1, 2] },
          data: d.map((x, i) => [i, x.min, x.max]),
          renderItem: (_p: unknown, api: CustomApi) => {
            const lo = api.coord([api.value(0), api.value(1)]);
            const hi = api.coord([api.value(0), api.value(2)]);
            return { type: "line", shape: { x1: lo[0], y1: lo[1], x2: hi[0], y2: hi[1] }, style: { stroke: "#e5e7eb", lineWidth: 2 } };
          },
        },
      ],
    };
  }, [mine, strategy, param]);

  return (
    <Card>
      <CardHeader>
        <div className="flex items-center justify-between gap-4">
          <h2 className="text-sm font-semibold text-zinc-300">파라미터 흔들림 (막대 = 반복 평균, 선 = 최소~최대)</h2>
          {keys.length > 0 && (
            <Select value={param} onChange={(e) => setPicked(e.target.value)} options={keys.map((k) => ({ value: k, label: k }))} />
          )}
        </div>
      </CardHeader>
      <CardContent>
        {keys.length === 0 ? <p className="text-sm text-zinc-500">저장된 파라미터가 없습니다.</p> : <ReactECharts option={option} style={{ height: 280 }} notMerge />}
      </CardContent>
    </Card>
  );
}
