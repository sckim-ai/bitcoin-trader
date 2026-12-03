import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../lib/api", () => ({
  listStrategies: vi.fn(async () => [
    { key: "V5", name: "EnhancedAdaptive", ranges: [], defaults: { a: 1, b: 2 } },
  ]),
  getDataRange: vi.fn(async () => ({
    market: "ETH",
    timeframe: "hour",
    count: 100,
    min_timestamp: "2020-01-01T00:00:00Z",
    max_timestamp: "2026-11-30T00:00:00Z",
  })),
  runSimulation: vi.fn(),
  simulatePeriods: vi.fn(),
}));

import { useSimulationStore } from "./simulationStore";

const initial = useSimulationStore.getState();
const applied = {
  strategy: "V5",
  market: "ETH",
  timeframe: "hour",
  since: "2024-01-01",
  until: "2025-06-30",
  params: { a: 7, b: 9 },
};

describe("simulationStore — 페이지 재마운트 시 파라미터 유지", () => {
  beforeEach(() => useSimulationStore.setState(initial, true));

  it("첫 마운트(params 없음)는 전략 기본값과 전체 데이터 구간으로 채운다", async () => {
    useSimulationStore.setState({ selectedStrategy: "V5" });
    await useSimulationStore.getState().fetchStrategies();
    const s = useSimulationStore.getState();
    expect(s.params).toEqual({ a: 1, b: 2 });
    expect([s.since, s.until]).toEqual(["2020-01-01", "2026-11-30"]);
  });

  it("최적화 적용값은 두 번째 마운트(다른 탭 왕복) 후에도 유지된다", async () => {
    const { applyOptimizedParams, fetchStrategies } = useSimulationStore.getState();
    applyOptimizedParams(applied);
    await fetchStrategies(); // 적용 직후 마운트
    await fetchStrategies(); // 다른 탭에 다녀온 뒤 재마운트
    const s = useSimulationStore.getState();
    expect(s.params).toEqual({ a: 7, b: 9 });
    expect([s.since, s.until]).toEqual(["2024-01-01", "2025-06-30"]);
    expect(s.dataRange?.count).toBe(100);
  });

  it("적용한 해에 없는 파라미터는 마운트 때 기본값으로 채운다", async () => {
    const { applyOptimizedParams, fetchStrategies } = useSimulationStore.getState();
    applyOptimizedParams({ ...applied, params: { a: 7 } });
    await fetchStrategies();
    expect(useSimulationStore.getState().params).toEqual({ a: 7, b: 2 });
  });

  it("수동 편집값도 재마운트 후 유지된다", async () => {
    useSimulationStore.setState({ selectedStrategy: "V5" });
    await useSimulationStore.getState().fetchStrategies();
    useSimulationStore.getState().setParam("a", 5);
    useSimulationStore.getState().setSince("2023-03-01");
    await useSimulationStore.getState().fetchStrategies();
    const s = useSimulationStore.getState();
    expect(s.params).toEqual({ a: 5, b: 2 });
    expect(s.since).toBe("2023-03-01");
  });

  it("마켓 변경은 적용값이 있어도 기본값으로 다시 채운다", async () => {
    const { applyOptimizedParams, fetchStrategies, setMarket } = useSimulationStore.getState();
    applyOptimizedParams(applied);
    await fetchStrategies();
    await setMarket("BTC");
    const s = useSimulationStore.getState();
    expect(s.params).toEqual({ a: 1, b: 2 });
    expect([s.since, s.until]).toEqual(["2020-01-01", "2026-11-30"]);
  });
});
