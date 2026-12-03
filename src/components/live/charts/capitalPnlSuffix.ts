import type { LiveTrade } from "../../../types";

/**
 * 숏청산 마커의 수익률 뒤에 붙이는 자금 대비 손익 문구. 붙일 것이 없으면 빈 문자열.
 *
 * 마커의 `pnl_pct`는 빌려 판 금액 대비라서, 숏 규모(`v15_short_size`)가 1이 아니면 세션 표의
 * Live(자금 대비)와 다르다. 페이퍼 숏의 `pnl`은 초기 자본 × 숏 규모 기준 수량으로 계산되므로
 * `pnl / 초기 자본` = `pnl_pct × 숏 규모`다.
 *
 * 실거래 숏은 붙이지 않는다: 빌린 금액이 진입 시점의 KRW 잔고 기준이고 그 잔고는 거래 행에 없다.
 * 롱은 규모가 1이라 두 값이 같으므로 붙이지 않는다.
 */
export function capitalPnlSuffix(t: LiveTrade, initialCapital: number): string {
  if (t.side !== "cover" || t.is_real || t.pnl == null || !(initialCapital > 0)) return "";
  const pct = (t.pnl / initialCapital) * 100;
  return ` (자금 ${pct >= 0 ? "+" : ""}${pct.toFixed(2)}%)`;
}
