import { useEffect, useRef, useState } from "react";
import {
  createChart, ColorType, LineStyle,
  type IChartApi, type IPriceLine, type ISeriesApi, type SeriesMarker, type Time, type UTCTimestamp,
} from "lightweight-charts";
import type { LiveSession, LiveTrade, MarketData, SignalEvent, TickData } from "../../types";
import {
  backendToChart, isoToUtcSec, applyTick, initRunning, hourBucketSec,
  type ChartCandle, type RunningCandleState,
} from "./charts/runningCandle";
import { colorFor } from "./charts/sessionPalette";
import { mergeSplitFills } from "./charts/mergeSplitFills";
import { capitalPnlSuffix } from "./charts/capitalPnlSuffix";

interface Props {
  /** Already filtered by parent to the visible time window. */
  marketData: MarketData[];
  sessions: LiveSession[];
  /** Already filtered by parent to the visible time window. */
  tradesBySession: Record<number, LiveTrade[]>;
  tick: TickData | undefined;
  /** Per-bar signal log for the strip pane (already filtered upstream). */
  signals: SignalEvent[];
  /** Sessions whose markers should be suppressed. The full `sessions` array
   *  is still passed in so the palette stays stable across toggles — we only
   *  skip drawing inside the marker loop. */
  hiddenSessionIds?: number[];
  /** V15-ML 세션을 골랐을 때만: 그 프리셋의 진입·청산 기준(엔진이 실제로 쓰는 값). 있으면 신호 띠를 그린다. */
  mlLevels?: MlLevels | null;
  /** true면 창의 시작이 바뀌어도 보던 위치를 유지한다(왼쪽 자동 확장). false면 새 창에 맞춘다. */
  preserveView?: boolean;
  /** 사용자가 첫 봉보다 왼쪽(빈 곳)까지 끌거나 줌아웃했을 때 호출. 더 과거가 없거나 조회 중이면 넘기지 않는다. */
  onReachStart?: () => void;
  /** Called once when the underlying chart is created; null on unmount. */
  onChartReady?: (chart: IChartApi | null) => void;
}

/** V15-ML 기준값. 신호가 `in` 이상이면 진입, `out` 미만이면 청산, 그 사이는 보유 중일 때만 유지. */
export interface MlLevels {
  longIn: number;
  longOut: number;
  shortOn: boolean;
  shortIn: number;
  shortOut: number;
}

const ML_LONG = "16, 185, 129";
const ML_SHORT = "217, 70, 239";
/** 기준 대비 위치를 진하기로: 진입 기준 이상 = 진하게, 유지 구간 = 중간, 청산 기준 미만 = 흐리게. */
const mlAlpha = (v: number, inLv: number, outLv: number) => (v >= inLv ? 1 : v >= outLv ? 0.55 : 0.22);
const mlZone = (v: number, inLv: number, outLv: number) =>
  v >= inLv ? "진입 기준 이상" : v >= outLv ? "유지 구간" : "청산 기준 미만";

/** 첫 봉 왼쪽으로 빈 곳이 이만큼(봉 수) 보이면 과거 구간을 더 요청한다. fit 직후의 0.5봉 여백과 구분하기 위한 여유. */
const REACH_START_BARS = 5;

/** Signal-type → strip colour. Keys match the lowercase strings emitted by
 *  the engine's `determine_signal_type`. */
const STRIP_COLORS: Record<string, string> = {
  ready: "rgba(148, 163, 184, 0.45)",
  "buy ready": "rgba(134, 239, 172, 0.85)",
  buy: "rgba(16, 185, 129, 1.0)",
  hold: "rgba(251, 191, 36, 0.85)",
  "sell ready": "rgba(251, 146, 60, 0.85)",
  sell: "rgba(239, 68, 68, 1.0)",
  // 숏(V15-ML): 진입 / 유지 / 청산
  short: "rgba(217, 70, 239, 1.0)",
  "short hold": "rgba(59, 130, 246, 0.8)",
  cover: "rgba(34, 211, 238, 1.0)",
};

interface OverlayState {
  sma: boolean;
  bb: boolean;
  volume: boolean;
}

/**
 * Pure renderer: parent controls what data lands here. Internal effects only:
 *   - 1: chart bootstrap (once)
 *   - 2: candles + indicators (when marketData changes)
 *   - 2b: session markers — pinned to a hidden price scale so they don't
 *         distort the candle Y axis (when sessions/trades change)
 *   - 3: overlay visibility toggles
 *   - 4: tick → running candle
 *   - 6: fit to the window when its start changes (unless `preserveView`)
 *   - 7: ask the parent for older bars when the user goes past the left edge
 *
 * Parent owns the window: it filters the data to it, and widens it when
 * `onReachStart` fires.
 */
export default function CandleChart({
  marketData, sessions, tradesBySession, tick, signals, hiddenSessionIds, mlLevels,
  preserveView, onReachStart, onChartReady,
}: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<IChartApi | null>(null);
  const candleSeriesRef = useRef<ISeriesApi<"Candlestick"> | null>(null);
  const volumeSeriesRef = useRef<ISeriesApi<"Histogram"> | null>(null);
  const stripSeriesRef = useRef<ISeriesApi<"Histogram"> | null>(null);
  const mlLongRef = useRef<ISeriesApi<"Histogram"> | null>(null);
  const mlShortRef = useRef<ISeriesApi<"Histogram"> | null>(null);
  const mlLinesRef = useRef<Array<[ISeriesApi<"Histogram">, IPriceLine]>>([]);
  const smaSeriesRef = useRef<ISeriesApi<"Line">[]>([]);
  const bbSeriesRef = useRef<ISeriesApi<"Line">[]>([]);
  const sessionSeriesRef = useRef<Record<number, ISeriesApi<"Line">>>({});
  const runningRef = useRef<RunningCandleState>({ current: null });
  // Tracks the first candle's timestamp. setData() leaves timeScale untouched,
  // so effect 6 calls fitContent() when the window start changes
  // (rangeStart edit → cutoff slides → first candle's timestamp changes).
  // Live ticks only extend the tail, so this stays stable and won't re-fit.
  const firstCandleTimeRef = useRef<number | null>(null);

  const [overlay, setOverlay] = useState<OverlayState>({ sma: true, bb: false, volume: true });

  // ── 1. Initialise chart instance once ────────────────────────────────
  useEffect(() => {
    if (!containerRef.current) return;
    const chart = createChart(containerRef.current, {
      layout: {
        background: { type: ColorType.Solid, color: "#0c0c0f" },
        textColor: "#a1a1aa",
      },
      grid: {
        vertLines: { color: "#1e1e26" },
        horzLines: { color: "#1e1e26" },
      },
      timeScale: {
        borderColor: "#1e1e26", timeVisible: true, secondsVisible: false,
        minBarSpacing: 0.5,
        // Tick marks below the chart (per-bar labels). Three different
        // resolutions depending on how zoomed-in the user is:
        //   Year/Month/DayOfMonth → date stamp; Time → hour stamp.
        tickMarkFormatter: (time: unknown) => formatTime(time, "tick"),
      },
      rightPriceScale: { borderColor: "#1e1e26" },
      handleScale: { axisPressedMouseMove: false, axisDoubleClickReset: false, mouseWheel: true, pinch: true },
      // Force English locale so the auto-detected Korean format
      // ("21 4월 '26 01:00") doesn't leak through, then override the
      // crosshair / tooltip time string with a clean ISO-ish formatter.
      localization: {
        locale: "en-US",
        timeFormatter: (time: unknown) => formatTime(time, "full"),
      },
      autoSize: true,
    });
    chartRef.current = chart;

    // Pane stack inside ONE chart instance. Right-scale is shared by candles
    // and indicators; volume + strip get their own hidden scales pinned to
    // discrete vertical bands at the bottom — no separate chart instance, no
    // sync to maintain.
    candleSeriesRef.current = chart.addCandlestickSeries({
      upColor: "#10b981", downColor: "#f43f5e",
      borderUpColor: "#10b981", borderDownColor: "#f43f5e",
      wickUpColor: "#10b981", wickDownColor: "#f43f5e",
    });
    chart.priceScale("right").applyOptions({
      scaleMargins: { top: 0.05, bottom: 0.25 }, // candles in top 70%
    });

    volumeSeriesRef.current = chart.addHistogramSeries({
      color: "#3f3f46",
      priceFormat: { type: "volume" },
      priceScaleId: "volume",
    });
    chart.priceScale("volume").applyOptions({
      scaleMargins: { top: 0.75, bottom: 0.12 }, // volume band 75-88%
      visible: false,
    });

    stripSeriesRef.current = chart.addHistogramSeries({
      priceFormat: { type: "volume" },
      priceScaleId: "strip",
      priceLineVisible: false,
      lastValueVisible: false,
    });
    chart.priceScale("strip").applyOptions({
      scaleMargins: { top: 0.9, bottom: 0 }, // signal strip band bottom 10%
      visible: false,
    });

    // V15-ML 신호 띠: 롱 신호는 위(+), 숏 신호는 아래(−)로 뻗는 막대. 눈금은 −1 ~ +1로 고정해
    // 기준선 위치가 데이터에 따라 움직이지 않게 한다. 기준이 없으면(다른 전략) 데이터를 비워 둔다.
    const mlSeries = () => chart.addHistogramSeries({
      priceScaleId: "ml",
      priceLineVisible: false,
      lastValueVisible: false,
      autoscaleInfoProvider: () => ({ priceRange: { minValue: -1.05, maxValue: 1.05 } }),
    });
    mlLongRef.current = mlSeries();
    mlShortRef.current = mlSeries();
    chart.priceScale("ml").applyOptions({
      scaleMargins: { top: 0.6, bottom: 0.27 }, // 신호 띠 60-73% (기준이 있을 때만 캔들을 위로 줄임)
      visible: false,
    });

    onChartReady?.(chart);

    return () => {
      onChartReady?.(null);
      chart.remove();
      chartRef.current = null;
      candleSeriesRef.current = null;
      volumeSeriesRef.current = null;
      stripSeriesRef.current = null;
      mlLongRef.current = null;
      mlShortRef.current = null;
      mlLinesRef.current = [];
      smaSeriesRef.current = [];
      bbSeriesRef.current = [];
      sessionSeriesRef.current = {};
      runningRef.current = { current: null };
      firstCandleTimeRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // ── 2. Candles + volume + indicators ─────────────────────────────────
  useEffect(() => {
    const chart = chartRef.current;
    const candleSeries = candleSeriesRef.current;
    const volumeSeries = volumeSeriesRef.current;
    if (!chart || !candleSeries || !volumeSeries || marketData.length === 0) return;

    const chartCandles: ChartCandle[] = backendToChart(marketData.map(m => m.candle));
    // Always include a "current hour bucket" placeholder so the candle
    // chart's right edge tracks the same time as SignalStripChart even
    // before the first tick arrives. Subsequent ticks update this same
    // bucket via applyTick().
    const nowBucket = hourBucketSec(Date.now());
    const lastBackend = chartCandles[chartCandles.length - 1];
    if (lastBackend && nowBucket > lastBackend.time) {
      chartCandles.push({
        time: nowBucket,
        open: lastBackend.close,
        high: lastBackend.close,
        low: lastBackend.close,
        close: lastBackend.close,
      });
    }
    candleSeries.setData(chartCandles.map(c => ({
      time: c.time as UTCTimestamp, open: c.open, high: c.high, low: c.low, close: c.close,
    })));
    runningRef.current = initRunning(chartCandles);

    volumeSeries.setData(marketData.map(m => ({
      time: isoToUtcSec(m.candle.timestamp) as UTCTimestamp,
      value: m.candle.volume,
      color: m.candle.close >= m.candle.open
        ? "rgba(16,185,129,0.4)" : "rgba(244,63,94,0.4)",
    })));

    smaSeriesRef.current.forEach(s => chart.removeSeries(s));
    smaSeriesRef.current = [];
    const smaConfigs: Array<[keyof MarketData["indicators"], string]> = [
      ["sma_10", "#fbbf24"], ["sma_25", "#60a5fa"], ["sma_60", "#a78bfa"],
    ];
    for (const [field, color] of smaConfigs) {
      const s = chart.addLineSeries({ color, lineWidth: 1, priceLineVisible: false, lastValueVisible: false });
      s.setData(marketData
        .filter(m => Number.isFinite(m.indicators[field] as number) && (m.indicators[field] as number) > 0)
        .map(m => ({
          time: isoToUtcSec(m.candle.timestamp) as UTCTimestamp,
          value: m.indicators[field] as number,
        })));
      smaSeriesRef.current.push(s);
    }

    bbSeriesRef.current.forEach(s => chart.removeSeries(s));
    bbSeriesRef.current = [];
    const bbConfigs: Array<[keyof MarketData["indicators"], string]> = [
      ["bollinger_upper", "rgba(148,163,184,0.6)"],
      ["bollinger_middle", "rgba(148,163,184,0.4)"],
      ["bollinger_lower", "rgba(148,163,184,0.6)"],
    ];
    for (const [field, color] of bbConfigs) {
      const s = chart.addLineSeries({ color, lineWidth: 1, priceLineVisible: false, lastValueVisible: false });
      s.setData(marketData
        .filter(m => Number.isFinite(m.indicators[field] as number) && (m.indicators[field] as number) > 0)
        .map(m => ({
          time: isoToUtcSec(m.candle.timestamp) as UTCTimestamp,
          value: m.indicators[field] as number,
        })));
      bbSeriesRef.current.push(s);
    }
  }, [marketData]);

  // ── 2b. Trade markers ────────────────────────────────────────────────
  // Markers attach DIRECTLY to the candlestick series so `belowBar` /
  // `aboveBar` positions the arrow against the actual candle low / high
  // (with lightweight-charts' default 4-pixel breathing room). Earlier
  // we used a per-session dummy line series with a separate hidden price
  // scale, but `aboveBar/belowBar` then meant "above/below the line's
  // own data point", placing arrows at trade.price — far from the candle's
  // wick on volatile bars.
  //
  // Per-session colour is preserved through individual marker.color values;
  // we just merge all sessions' trades into one chronologically-sorted
  // marker array (lightweight-charts requires ascending time order).
  useEffect(() => {
    const candleSeries = candleSeriesRef.current;
    if (!candleSeries) return;

    // Drop legacy per-session dummy series if any are still around. Once
    // this branch lands they should never be created again, but cleanup
    // covers the case where the previous render path left them behind.
    const chart = chartRef.current;
    if (chart) {
      Object.values(sessionSeriesRef.current).forEach(s => chart.removeSeries(s));
    }
    sessionSeriesRef.current = {};

    const sessionIds = sessions.map(s => s.id).slice().sort((a, b) => a - b);
    const hidden = new Set(hiddenSessionIds ?? []);
    // Profit/loss 색상 — 한국 주식 관행: 수익=파랑(blue-500), 손실=빨강(rose-500).
    const PROFIT = "#3b82f6";
    const LOSS = "#f43f5e";
    const allMarkers: SeriesMarker<Time>[] = [];
    for (const session of sessions) {
      if (hidden.has(session.id)) continue;
      const color = colorFor(session.id, sessionIds);
      // Split fill 합치기: 같은 (ts, side, is_real) row N개 → 1개 마커.
      // REAL 매수/매도가 chunk로 갈라져 sync done + late done 두 row가 같은
      // 봉에 stack되는 시각적 중복을 차트 단계에서 제거.
      const trades = mergeSplitFills(tradesBySession[session.id] ?? []);
      for (const t of trades) {
        // 숏 진입(short)은 매도 주문, 숏 청산(cover)은 매수 주문이라 화살표 방향은 주문 방향을 따른다.
        // 숏 청산 사유: 거래소 강제청산(LTV 95%) / 자체 청산(LTV 기준 도달) / 그 밖은 신호 청산
        const coverTag = t.signal === "liquidation" ? " 숏 강제청산" : t.signal === "ltv_cover" ? " 숏 LTV청산" : " 숏청산";
        const sideTag = t.side === "short" ? " 숏" : t.side === "cover" ? coverTag : "";
        const baseLabel = (t.is_real ? `${session.label} (R)` : session.label) + sideTag;
        const time = isoToUtcSec(t.ts) as UTCTimestamp;
        const isBuyOrder = t.side === "buy" || t.side === "cover";
        // 롱 ↔ 숏 전환은 인접한 두 봉에 연달아 찍힌다(매도 → 숏, 숏청산 → 매수). 둘을 같은 쪽에
        // 두면 글자가 겹치므로 숏 거래는 반대쪽에 둔다: 숏 진입은 봉 아래, 숏청산은 봉 위.
        const isShortLeg = t.side === "short" || t.side === "cover";
        const position = isBuyOrder !== isShortLeg ? "belowBar" : "aboveBar";
        const shape = isBuyOrder ? "arrowUp" : "arrowDown";
        const size = t.is_real ? 2 : 1;

        // sell + pnl이 있으면 같은 시점에 마커 두 개를 stack해 두 줄을 표현.
        // lightweight-charts는 marker당 단일 color만 받으므로(텍스트/화살표
        // 같은 색을 공유), 줄별 다른 색을 내려면 마커 분리가 유일한 방법.
        // 또한 lightweight-charts는 같은 time/position에서 "마지막에 push된
        // 마커가 위쪽"으로 stack됨 → 이름을 위로 올리려면 이름을 나중에 push.
        //
        // 위→아래 표시 순서:
        //   (위)  이름        — session 고유 색
        //   (아래) 수익률      — 수익 파랑 / 손실 빨강
        // 두 마커 모두 같은 shape를 가져 화살표가 두 번 그려지지만, 두 번째
        // 마커의 shape을 'square' size=0 으로 두면 이름 마커의 화살표만
        // 시각적으로 부각됨.
        if ((t.side === "sell" || t.side === "cover") && t.pnl_pct != null) {
          const pnlColor = t.pnl_pct >= 0 ? PROFIT : LOSS;
          const sign = t.pnl_pct >= 0 ? "+" : "";
          // 위→아래 표시 의도:
          //   이름        ← session 색
          //   수익률      ← 파랑/빨강
          //   ↓           ← 화살표 (봉 가까이)
          //
          // lightweight-charts는 같은 time/position에서 (a) 마지막 push가
          // 위쪽으로 쌓이고, (b) 한 마커 내부는 [텍스트 → shape] 순서로
          // 그려짐. 따라서 화살표가 가장 아래에 오려면 "먼저 push되는 마커"가
          // 화살표를 가져야 함 → 수익률 마커가 arrow, 이름 마커는 invisible.
          //
          // 1) 수익률 + arrowDown — 아래쪽 (먼저 push)
          //    숏청산의 수익률은 빌려 판 금액 대비라서 자금 대비 값을 함께 적는다(세션 표 Live와 같은 기준).
          allMarkers.push({
            time, position, shape, size,
            color: pnlColor,
            text: `${sign}${(t.pnl_pct * 100).toFixed(2)}%${capitalPnlSuffix(t, session.initial_capital)}`,
          });
          // 2) 이름 + invisible shape — 위쪽 (나중에 push)
          allMarkers.push({
            time, position, shape: "square", size: 0,
            color,
            text: baseLabel,
          });
        } else {
          // buy 또는 pnl_pct 없는 sell — 단일 마커
          allMarkers.push({ time, position, shape, size, color, text: baseLabel });
        }
      }
    }
    allMarkers.sort((a, b) => (a.time as number) - (b.time as number));
    candleSeries.setMarkers(allMarkers);
  }, [sessions, tradesBySession, hiddenSessionIds]);

  // ── 2c. V15-ML 신호 띠 + 기준선 ──────────────────────────────────────
  useEffect(() => {
    const chart = chartRef.current;
    const long = mlLongRef.current;
    const short = mlShortRef.current;
    if (!chart || !long || !short) return;

    mlLinesRef.current.forEach(([s, line]) => s.removePriceLine(line));
    mlLinesRef.current = [];
    // 띠가 있을 때만 캔들 영역을 줄여 자리를 만든다.
    chart.priceScale("right").applyOptions({
      scaleMargins: { top: 0.05, bottom: mlLevels ? 0.42 : 0.25 },
    });
    if (!mlLevels) {
      long.setData([]);
      short.setData([]);
      return;
    }

    const { longIn, longOut, shortOn, shortIn, shortOut } = mlLevels;
    long.setData(marketData.map((m) => {
      const v = m.indicators.ml_signal ?? 0;
      return {
        time: isoToUtcSec(m.candle.timestamp) as UTCTimestamp,
        value: v,
        color: `rgba(${ML_LONG}, ${mlAlpha(v, longIn, longOut)})`,
      };
    }));
    short.setData(!shortOn ? [] : marketData.map((m) => {
      const v = m.indicators.ml_short_signal ?? 0;
      return {
        time: isoToUtcSec(m.candle.timestamp) as UTCTimestamp,
        value: -v,
        color: `rgba(${ML_SHORT}, ${mlAlpha(v, shortIn, shortOut)})`,
      };
    }));

    // 실선 = 진입 기준, 점선 = 청산 기준. 둘이 같으면 실선 하나만.
    const line = (s: ISeriesApi<"Histogram">, price: number, rgb: string, style: LineStyle) => {
      mlLinesRef.current.push([s, s.createPriceLine({
        price, color: `rgba(${rgb}, 0.9)`, lineWidth: 1, lineStyle: style, axisLabelVisible: false, title: "",
      })]);
    };
    line(long, longIn, ML_LONG, LineStyle.Solid);
    if (longOut < longIn) line(long, longOut, ML_LONG, LineStyle.Dashed);
    if (shortOn) {
      line(short, -shortIn, ML_SHORT, LineStyle.Solid);
      if (shortOut < shortIn) line(short, -shortOut, ML_SHORT, LineStyle.Dashed);
    }
  }, [marketData, mlLevels]);

  // ── 3. Overlay toggles ───────────────────────────────────────────────
  useEffect(() => {
    smaSeriesRef.current.forEach(s => s.applyOptions({ visible: overlay.sma }));
    bbSeriesRef.current.forEach(s => s.applyOptions({ visible: overlay.bb }));
    if (volumeSeriesRef.current) {
      volumeSeriesRef.current.applyOptions({ visible: overlay.volume });
    }
  }, [overlay]);

  // ── 4. Live tick — update the running candle in place ────────────────
  useEffect(() => {
    if (!tick || !candleSeriesRef.current) return;
    const { updated } = applyTick(runningRef.current, tick.price, tick.ts_ms);
    candleSeriesRef.current.update({
      time: updated.time as UTCTimestamp,
      open: updated.open, high: updated.high, low: updated.low, close: updated.close,
    });
  }, [tick]);

  // ── 5. Signal strip — colour every candle by current signal type ─────
  // Lives in the same chart instance so the time axis is shared with the
  // candle pane by construction. No external sync hook required.
  useEffect(() => {
    const series = stripSeriesRef.current;
    if (!series || marketData.length === 0) {
      series?.setData([]);
      return;
    }

    const byTime = new Map<number, string>();
    for (const e of signals) byTime.set(isoToUtcSec(e.timestamp), e.signal_type);

    // signal_log only records signal-TYPE transitions. To paint the visible
    // window correctly we must carry forward the strategy's state from the
    // last transition that happened BEFORE the window starts — otherwise
    // long stretches that began with e.g. 'hold' upstream show as 'ready'.
    const visibleStartTime = isoToUtcSec(marketData[0].candle.timestamp);
    let current = "ready";
    for (const e of signals) {
      const ts = isoToUtcSec(e.timestamp);
      if (ts <= visibleStartTime) current = e.signal_type;
      else break; // signals are chronological; later events handled below
    }

    const data = marketData.map((m) => {
      const t = isoToUtcSec(m.candle.timestamp);
      const next = byTime.get(t);
      if (next) current = next;
      return {
        time: t as UTCTimestamp,
        value: 1,
        color: STRIP_COLORS[current] ?? STRIP_COLORS.ready,
      };
    });

    // Match the candles' running-bucket extension so the strip's right edge
    // tracks the live candle pixel-perfectly.
    const nowBucket = hourBucketSec(Date.now());
    const lastTime = data.length > 0 ? (data[data.length - 1].time as number) : null;
    if (lastTime != null && nowBucket > lastTime) {
      data.push({
        time: nowBucket as UTCTimestamp,
        value: 1,
        color: STRIP_COLORS[current] ?? STRIP_COLORS.ready,
      });
    }

    series.setData(data);
  }, [marketData, signals]);

  // ── 6. 창 맞춤 ───────────────────────────────────────────────────────
  // 창의 왼쪽 시작이 바뀌었을 때만(첫 마운트, From 직접 변경) 맞춘다. 라이브 틱과 매시 갱신은
  // 꼬리만 늘리므로 사용자가 잡은 줌/팬이 유지된다. 시간축은 모든 시리즈의 합집합이라, 위 효과들이
  // 전부 새 데이터를 넣은 뒤인 여기서 맞춰야 한다(일부만 잘린 상태로 맞추면 옛 범위에 맞춰진다).
  // 왼쪽 자동 확장(`preserveView`)일 때는 맞추지 않는다 — 스크롤 위치가 마지막 봉 기준이라
  // 앞에 봉이 붙어도 보던 화면이 그대로다.
  useEffect(() => {
    const firstTime = marketData.length > 0 ? isoToUtcSec(marketData[0].candle.timestamp) : null;
    if (firstTime === firstCandleTimeRef.current) return;
    firstCandleTimeRef.current = firstTime;
    if (!preserveView) chartRef.current?.timeScale().fitContent();
  }, [marketData, preserveView]);

  // ── 7. 왼쪽 끝 도달 → 과거 구간 요청 ─────────────────────────────────
  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || !onReachStart) return;
    let raf = 0;
    const check = () => {
      const range = chart.timeScale().getVisibleLogicalRange();
      const bars = range && candleSeriesRef.current?.barsInLogicalRange(range);
      if (bars && bars.barsBefore < -REACH_START_BARS) onReachStart();
    };
    // 범위 이벤트는 setData 도중(맞추기 전의 임시 범위)에도 올 수 있어, 다음 프레임에 최종 범위로 판정한다.
    const schedule = () => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(check);
    };
    chart.timeScale().subscribeVisibleLogicalRangeChange(schedule);
    // 방금 붙은 구간으로도 빈 곳이 남았으면(많이 줌아웃한 상태) 이어서 요청한다.
    schedule();
    return () => {
      cancelAnimationFrame(raf);
      // 언마운트 때는 효과 1의 정리가 먼저 돌아 차트가 이미 없다.
      chartRef.current?.timeScale().unsubscribeVisibleLogicalRangeChange(schedule);
    };
  }, [onReachStart]);

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between gap-2 flex-wrap">
        <div className="flex items-center gap-2 text-xs">
          <ToggleChip label="SMA" on={overlay.sma} onChange={v => setOverlay(o => ({ ...o, sma: v }))} />
          <ToggleChip label="BB" on={overlay.bb} onChange={v => setOverlay(o => ({ ...o, bb: v }))} />
          <ToggleChip label="Volume" on={overlay.volume} onChange={v => setOverlay(o => ({ ...o, volume: v }))} />
        </div>
        <div className="flex items-center gap-3 text-[10px] text-zinc-400 flex-wrap">
          <Legend label="Buy" color={STRIP_COLORS.buy} />
          <Legend label="Buy Ready" color={STRIP_COLORS["buy ready"]} />
          <Legend label="Hold" color={STRIP_COLORS.hold} />
          <Legend label="Sell Ready" color={STRIP_COLORS["sell ready"]} />
          <Legend label="Sell" color={STRIP_COLORS.sell} />
          <Legend label="Short" color={STRIP_COLORS.short} />
          <Legend label="Short Hold" color={STRIP_COLORS["short hold"]} />
          <Legend label="Cover" color={STRIP_COLORS.cover} />
          <Legend label="Ready" color={STRIP_COLORS.ready} />
        </div>
      </div>
      {mlLevels && <MlReadout levels={mlLevels} last={marketData[marketData.length - 1]?.indicators} />}
      <div ref={containerRef} className="w-full h-[480px] bg-[#0c0c0f] border border-[#1e1e26] rounded-xl" />
    </div>
  );
}

/** V15-ML: 최신 신호 값과 기준, 그리고 기준 대비 위치를 한 줄로. */
function MlReadout({ levels, last }: { levels: MlLevels; last: MarketData["indicators"] | undefined }) {
  const item = (label: string, rgb: string, v: number, inLv: number, outLv: number) => (
    <span className="inline-flex items-center gap-1.5">
      <span className="text-zinc-400">{label}</span>
      <span className="font-data text-zinc-100">{v.toFixed(1)}</span>
      <span
        className="px-1.5 py-0.5 rounded text-[10px] font-semibold"
        style={{ background: `rgba(${rgb}, ${mlAlpha(v, inLv, outLv) * 0.35})`, color: `rgb(${rgb})` }}
      >
        {mlZone(v, inLv, outLv)}
      </span>
      <span className="text-zinc-500">
        진입 ≥ {inLv.toFixed(1)}{outLv < inLv ? ` · 청산 < ${outLv.toFixed(1)}` : " (청산 기준도 같음)"}
      </span>
    </span>
  );
  return (
    <div className="flex items-center gap-x-5 gap-y-1 flex-wrap text-xs px-1">
      <span className="text-zinc-300 font-semibold">V15 신호</span>
      {item("롱", ML_LONG, last?.ml_signal ?? 0, levels.longIn, levels.longOut)}
      {levels.shortOn
        ? item("숏", ML_SHORT, last?.ml_short_signal ?? 0, levels.shortIn, levels.shortOut)
        : <span className="text-zinc-500">숏 꺼짐</span>}
      <span className="text-zinc-600 text-[10px]">
        아래 띠: 위 = 롱, 아래 = 숏 · 실선 = 진입 기준, 점선 = 청산 기준 · 매시 :02 갱신
      </span>
    </div>
  );
}

/** Robust time stringifier used both for axis tick marks and the crosshair
 *  label. lightweight-charts can hand us a UTCTimestamp (number, seconds), an
 *  RFC3339 string, or a BusinessDay object depending on series time format. */
function formatTime(time: unknown, mode: "tick" | "full"): string {
  let d: Date | null = null;
  if (typeof time === "number") d = new Date(time * 1000);
  else if (typeof time === "string") d = new Date(time);
  else if (time && typeof time === "object" && "year" in time) {
    const bd = time as { year: number; month: number; day: number };
    d = new Date(Date.UTC(bd.year, bd.month - 1, bd.day));
  }
  if (!d || isNaN(d.getTime())) return String(time ?? "");
  const pad = (n: number) => String(n).padStart(2, "0");
  if (mode === "full") {
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  }
  // Compact tick label: hour-of-day if not midnight, else MM-DD.
  const h = d.getHours();
  const m = d.getMinutes();
  if (h === 0 && m === 0) return `${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  return `${pad(h)}:${pad(m)}`;
}

function Legend({ label, color }: { label: string; color: string }) {
  return (
    <span className="inline-flex items-center gap-1">
      <span className="inline-block w-3 h-3 rounded-sm" style={{ background: color }} />
      <span>{label}</span>
    </span>
  );
}

function ToggleChip({ label, on, onChange }: { label: string; on: boolean; onChange: (v: boolean) => void }) {
  return (
    <button
      onClick={() => onChange(!on)}
      className={`px-2.5 py-1 rounded-md border text-xs ${
        on ? "bg-zinc-800 border-zinc-700 text-zinc-200" : "bg-transparent border-zinc-800 text-zinc-500"
      }`}
    >
      {label}
    </button>
  );
}
