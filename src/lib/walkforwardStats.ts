import type { WalkforwardFoldRow } from "../types";

export interface StrategySummary {
  key: string;
  /** 반복별 누적(구간 수익 복리, 비율)의 평균·최소·최대 */
  cumMean: number;
  cumMin: number;
  cumMax: number;
  /** 구간 평균(같은 fold_index의 반복 평균) 중 최솟값 */
  worstFold: number;
  /** 구간 평균의 평균 / 표준편차 (표본, 표준편차 0이면 0) */
  foldSharpe: number;
  /** 거래 승률 = 총 wins / 총 trades (거래 없으면 0) */
  winRate: number;
  tradesPerRepeat: number;
  /** 기준 전략 대비 구간 평균 차이의 대응 t통계량. 기준 자신이거나 계산 불가면 null */
  tVsBaseline: number | null;
  /** 모든 구간을 끝낸 반복 수. 0이면 위 수치는 의미 없음 (취소된 실행) */
  completeRepeats: number;
  folds: { start: string; bh: number; mean: number }[];
}

const mean = (a: number[]) => a.reduce((s, v) => s + v, 0) / a.length;
const sd = (a: number[]) => {
  if (a.length < 2) return 0;
  const m = mean(a);
  return Math.sqrt(a.reduce((s, v) => s + (v - m) ** 2, 0) / (a.length - 1));
};

/** 반복별 누적 경로(비율). paths[repeat][fold_index] = 해당 구간까지의 복리 수익. */
export function cumPaths(rows: WalkforwardFoldRow[]): number[][] {
  const byRepeat = new Map<number, WalkforwardFoldRow[]>();
  for (const r of rows) {
    if (!byRepeat.has(r.repeat)) byRepeat.set(r.repeat, []);
    byRepeat.get(r.repeat)!.push(r);
  }
  return [...byRepeat.entries()]
    .sort((a, b) => a[0] - b[0])
    .map(([, rs]) => {
      let eq = 1;
      return rs
        .sort((a, b) => a.fold_index - b.fold_index)
        .map((r) => {
          eq *= 1 + r.ret;
          return eq - 1;
        });
    });
}

function foldMeans(rows: WalkforwardFoldRow[]) {
  const byFold = new Map<number, WalkforwardFoldRow[]>();
  for (const r of rows) {
    if (!byFold.has(r.fold_index)) byFold.set(r.fold_index, []);
    byFold.get(r.fold_index)!.push(r);
  }
  return [...byFold.entries()]
    .sort((a, b) => a[0] - b[0])
    .map(([, rs]) => ({ start: rs[0].test_start, bh: rs[0].bh, mean: mean(rs.map((r) => r.ret)) }));
}

/** 실행 전체의 구간 수 = 최대 fold_index + 1 */
export const runFoldCount = (rows: WalkforwardFoldRow[]) =>
  rows.reduce((m, r) => Math.max(m, r.fold_index + 1), 0);

/** 전략별로 모든 구간(0..foldCount-1)을 끝낸 반복의 행만 남긴다. 부분 실행의 서로 다른 기간을 섞지 않기 위함. */
export function completeRepeatRows(rows: WalkforwardFoldRow[], foldCount = runFoldCount(rows)) {
  const seen = new Map<string, Set<number>>();
  for (const r of rows) {
    const id = `${r.strategy_key}|${r.repeat}`;
    if (!seen.has(id)) seen.set(id, new Set());
    seen.get(id)!.add(r.fold_index);
  }
  return rows.filter((r) => seen.get(`${r.strategy_key}|${r.repeat}`)!.size === foldCount);
}

export function summarize(allRows: WalkforwardFoldRow[], baseline: string): StrategySummary[] {
  const keys = [...new Set(allRows.map((r) => r.strategy_key))].sort();
  const rows = completeRepeatRows(allRows);
  const folds = new Map(keys.map((k) => [k, foldMeans(rows.filter((r) => r.strategy_key === k))]));
  const base = folds.get(baseline);

  return keys.map((key) => {
    const mine = rows.filter((r) => r.strategy_key === key);
    const finals = cumPaths(mine).map((p) => p[p.length - 1]);
    const f = folds.get(key)!;
    if (finals.length === 0) {
      return { key, cumMean: 0, cumMin: 0, cumMax: 0, worstFold: 0, foldSharpe: 0, winRate: 0, tradesPerRepeat: 0, tVsBaseline: null, completeRepeats: 0, folds: [] };
    }
    const means = f.map((x) => x.mean);
    const s = sd(means);
    const trades = mine.reduce((a, r) => a + r.trades, 0);
    const wins = mine.reduce((a, r) => a + r.wins, 0);

    let t: number | null = null;
    if (key !== baseline && base) {
      const n = Math.min(f.length, base.length);
      const diffs = f.slice(0, n).map((x, i) => x.mean - base[i].mean);
      const ds = sd(diffs);
      if (n >= 2 && ds > 0) t = mean(diffs) / (ds / Math.sqrt(n));
    }

    return {
      key,
      cumMean: mean(finals),
      cumMin: Math.min(...finals),
      cumMax: Math.max(...finals),
      worstFold: Math.min(...means),
      foldSharpe: s > 0 ? mean(means) / s : 0,
      winRate: trades > 0 ? wins / trades : 0,
      tradesPerRepeat: trades / finals.length,
      tVsBaseline: t,
      completeRepeats: finals.length,
      folds: f,
    };
  });
}

/** 구간(fold_index)별로 반복 간 파라미터 값의 평균·최소·최대. 값이 없는 구간은 생략. */
export function paramDrift(rows: WalkforwardFoldRow[], strategy: string, param: string) {
  const byFold = new Map<number, { start: string; vals: number[] }>();
  for (const r of rows) {
    const v = r.params[param];
    if (r.strategy_key !== strategy || v === undefined) continue;
    if (!byFold.has(r.fold_index)) byFold.set(r.fold_index, { start: r.test_start, vals: [] });
    byFold.get(r.fold_index)!.vals.push(v);
  }
  return [...byFold.entries()]
    .sort((a, b) => a[0] - b[0])
    .map(([, { start, vals }]) => ({ start, mean: mean(vals), min: Math.min(...vals), max: Math.max(...vals) }));
}

/** 마운트 시 DB 기록과 스토어의 running 플래그를 맞춘다. DB의 'running'은 신뢰 가능(앱 시작 때 stale은 interrupted 처리). */
export function reconcileRunning(
  runs: { id: number; status: string }[],
  storeRunning: boolean,
): { kind: "resume"; id: number } | { kind: "finish" } | { kind: "none" } {
  const live = runs.find((r) => r.status === "running");
  if (live) return { kind: "resume", id: live.id };
  return storeRunning ? { kind: "finish" } : { kind: "none" };
}
