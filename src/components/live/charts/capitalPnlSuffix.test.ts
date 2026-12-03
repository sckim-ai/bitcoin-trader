import { describe, it, expect } from "vitest";
import { capitalPnlSuffix } from "./capitalPnlSuffix";
import type { LiveTrade } from "../../../types";

// 세션 53(v15.short+)의 실제 숏청산 행: 3,235,000 → 2,260,000, 28일 보유, 숏 규모 0.5, 초기 자본 100만 원.
const cover: LiveTrade = {
  id: 6791303,
  session_id: 53,
  ts: "2026-12-02T19:00:00+00:00",
  side: "cover",
  price: 2_260_000,
  volume: 0.1545595054095827,
  fee: 0,
  signal: "cover",
  pnl: 143695.5177743431,
  pnl_pct: 0.2873910355486862,
  is_real: false,
  upbit_account_id: null,
};

describe("capitalPnlSuffix", () => {
  it("페이퍼 숏청산: 자금 대비 = pnl_pct × 숏 규모", () => {
    // 기대값은 행의 pnl이 아니라 가격에서 따로 계산한다: (가격 하락률 − 28일 × 0.05%) × 0.5
    const expected = ((3_235_000 - 2_260_000) / 3_235_000 - 28 * 0.0005) * 0.5 * 100;
    expect(expected.toFixed(2)).toBe("14.37");
    expect(capitalPnlSuffix(cover, 1_000_000)).toBe(" (자금 +14.37%)");
  });

  it("손실이면 부호가 음수", () => {
    expect(capitalPnlSuffix({ ...cover, pnl: -44840.307096903896, pnl_pct: -0.0896806141938078 }, 1_000_000))
      .toBe(" (자금 -4.48%)");
  });

  it("롱 매도, 숏 진입, 실거래 숏청산에는 붙이지 않는다", () => {
    expect(capitalPnlSuffix({ ...cover, side: "sell" }, 1_000_000)).toBe("");
    expect(capitalPnlSuffix({ ...cover, side: "short", pnl: null, pnl_pct: null }, 1_000_000)).toBe("");
    expect(capitalPnlSuffix({ ...cover, is_real: true }, 1_000_000)).toBe("");
  });

  it("손익 금액이 없거나 초기 자본이 0 이하이면 붙이지 않는다", () => {
    expect(capitalPnlSuffix({ ...cover, pnl: null }, 1_000_000)).toBe("");
    expect(capitalPnlSuffix(cover, 0)).toBe("");
  });
});
