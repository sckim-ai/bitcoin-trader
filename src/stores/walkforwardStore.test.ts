import { describe, expect, it, vi } from "vitest";

vi.mock("../lib/api", () => ({
  listStrategies: vi.fn(async () => []),
  getDataRange: vi.fn(async () => null),
  runSimulation: vi.fn(),
  simulatePeriods: vi.fn(),
  cancelWalkforward: vi.fn(),
  getWalkforwardRun: vi.fn(),
  listWalkforwardRuns: vi.fn(async () => []),
  onWalkforwardEvent: vi.fn(async () => () => {}),
  startWalkforward: vi.fn(),
}));

import { buildConfig, useWalkforwardStore, type WalkforwardOpts } from "./walkforwardStore";

const base = useWalkforwardStore.getState().opts;

describe("walkforwardStore — 숏 설정이 최적화 설정으로 전달된다", () => {
  it("기본값: 숏 미포함, 숏 규모 0.5", () => {
    const o = buildConfig(base, "ETH").optimizer;
    expect([o.allow_short, o.short_size]).toEqual([false, 0.5]);
  });

  it("숏 포함 + 규모 0.7 → allow_short true, short_size 0.7", () => {
    const o = buildConfig({ ...base, allowShort: 1, shortSize: 0.7 }, "ETH").optimizer;
    expect([o.allow_short, o.short_size]).toEqual([true, 0.7]);
  });

  it("setOpts로 바꾼 규모가 config에 반영된다", () => {
    useWalkforwardStore.getState().setOpts({ allowShort: 1, shortSize: 0.3 });
    const o = useWalkforwardStore.getState().config.optimizer;
    expect([o.allow_short, o.short_size]).toEqual([true, 0.3]);
  });

  it("규모가 없는 이전 설정은 0.5로 보낸다", () => {
    const legacy = { ...base, allowShort: 1 } as Partial<WalkforwardOpts>;
    delete legacy.shortSize;
    expect(buildConfig(legacy as WalkforwardOpts, "ETH").optimizer.short_size).toBe(0.5);
  });
});
