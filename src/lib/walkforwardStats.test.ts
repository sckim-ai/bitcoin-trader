import { describe, it, expect } from "vitest";
import { paramDrift, reconcileRunning, summarize } from "./walkforwardStats";
import type { WalkforwardFoldRow } from "../types";

const STARTS = ["2022-07-01", "2022-10-01", "2023-01-01"];
const BH = [0.1, -0.2, 0.3];

function rows(key: string, rets: number[][], trades = 2, wins = 1): WalkforwardFoldRow[] {
  return rets.flatMap((r, repeat) =>
    r.map((ret, i) => ({
      strategy_key: key,
      repeat,
      fold_index: i,
      test_start: STARTS[i],
      test_end: STARTS[i],
      ret,
      bh: BH[i],
      trades,
      wins,
      max_dd: 0.05,
      params: {},
    })),
  );
}

const A = rows("A", [[0.1, -0.1, 0.2], [0.2, 0, 0.1]]);
const B = rows("B", [[0.05, 0.05, 0.05], [0.05, 0.05, 0.05]]);

describe("summarize", () => {
  it("2전략 x 2반복 x 3구간: 누적·최악·t 값", () => {
    const [a, b] = summarize([...A, ...B], "B");
    expect(a.key).toBe("A");
    expect(a.cumMean).toBeCloseTo(0.254, 9);
    expect(a.cumMin).toBeCloseTo(0.188, 9);
    expect(a.cumMax).toBeCloseTo(0.32, 9);
    expect(a.worstFold).toBeCloseTo(-0.05, 9);
    expect(a.tVsBaseline).toBeCloseTo(0.5, 9);
    expect(a.tradesPerRepeat).toBeCloseTo(6, 9);
    expect(a.winRate).toBeCloseTo(0.5, 9);
    expect(a.folds.map((f) => f.mean)).toEqual([expect.closeTo(0.15, 9), expect.closeTo(-0.05, 9), expect.closeTo(0.15, 9)]);
    expect(a.folds[1]).toMatchObject({ start: "2022-10-01", bh: -0.2 });
    expect(b.key).toBe("B");
    expect(b.tVsBaseline).toBeNull();
    expect(b.cumMean).toBeCloseTo(1.05 ** 3 - 1, 9);
    expect(b.worstFold).toBeCloseTo(0.05, 9);
  });

  it("반복 1개면 범위 = 평균", () => {
    const [a] = summarize(rows("A", [[0.1, -0.1, 0.2]]), "A");
    expect(a.cumMin).toBe(a.cumMean);
    expect(a.cumMax).toBe(a.cumMean);
    expect(a.cumMean).toBeCloseTo(0.188, 9);
  });

  it("부분 실행: 모든 구간을 끝낸 반복만 사용, 완료 반복 없는 전략은 completeRepeats 0", () => {
    // A: 반복0 완료(3구간), 반복1은 1구간만. B: 반복0이 2구간만 (완료 없음). 실행 구간 수 = 3.
    const partialA = [...rows("A", [[0.1, -0.1, 0.2]]), ...rows("A", [[0.2, 0, 0.1]]).filter((r) => r.fold_index === 0).map((r) => ({ ...r, repeat: 1 }))];
    const partialB = rows("B", [[0.05, 0.05, 0.05]]).filter((r) => r.fold_index < 2);
    const [a, b] = summarize([...partialA, ...partialB], "A");
    expect(a.completeRepeats).toBe(1);
    expect(a.cumMean).toBeCloseTo(0.188, 9);
    expect(a.cumMin).toBeCloseTo(0.188, 9);
    expect(a.cumMax).toBeCloseTo(0.188, 9);
    expect(a.tradesPerRepeat).toBeCloseTo(6, 9);
    expect(b.completeRepeats).toBe(0);
    expect(b.folds).toEqual([]);
  });
});

describe("paramDrift", () => {
  it("반복 2개 값 -> 구간별 mean/min/max, 파라미터 없는 행·다른 전략은 제외", () => {
    const withP = (rs: WalkforwardFoldRow[], vals: number[][]) =>
      rs.map((r) => ({ ...r, params: { p: vals[r.repeat][r.fold_index] } }));
    const a = withP(A, [[10, 20, 30], [20, 20, 10]]);
    const d = paramDrift([...a, ...rows("B", [[0, 0, 0]])], "A", "p");
    expect(d).toEqual([
      { start: STARTS[0], mean: 15, min: 10, max: 20 },
      { start: STARTS[1], mean: 20, min: 20, max: 20 },
      { start: STARTS[2], mean: 20, min: 10, max: 30 },
    ]);
  });
});

describe("reconcileRunning", () => {
  it("DB에 running 기록이 있으면 이어받는다", () => {
    expect(reconcileRunning([{ id: 3, status: "running" }, { id: 2, status: "completed" }], false)).toEqual({ kind: "resume", id: 3 });
  });
  it("DB엔 없는데 스토어만 running이면 종료 처리", () => {
    expect(reconcileRunning([{ id: 2, status: "completed" }], true)).toEqual({ kind: "finish" });
  });
  it("둘 다 아니면 그대로", () => {
    expect(reconcileRunning([], false)).toEqual({ kind: "none" });
  });
});
