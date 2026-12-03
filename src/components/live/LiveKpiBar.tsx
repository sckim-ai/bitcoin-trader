import { useCallback, useEffect, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import { Card, CardContent } from "../ui/Card";
import { getPublicIp } from "../../lib/api";
import type { TickData } from "../../types";

interface Props {
  tick: TickData | undefined;
  market?: string;
}

export default function LiveKpiBar({ tick, market = "KRW-ETH" }: Props) {
  const price = tick?.price;
  const change = tick?.change_pct ?? 0;
  const changeColor = change > 0 ? "bg-emerald-500/15 text-emerald-400"
    : change < 0 ? "bg-rose-500/15 text-rose-400" : "bg-zinc-700/30 text-zinc-400";
  const lagMs = tick ? Date.now() - tick.ts_ms : Infinity;
  const stale = lagMs > 10_000;

  // 업비트 API 키의 "허용 IP"에 등록할 공인 IP. 백엔드가 조회한 값이라
  // PWA로 원격 접속해도 실제 거래를 실행하는 PC의 IP가 표시된다.
  // 모바일/유동 회선은 IP가 수시로 바뀌므로 진입 시 1회 값에 의존하면 안 된다.
  const [ip, setIp] = useState<string | null>(null);
  const [ipErr, setIpErr] = useState<string | null>(null);
  const [ipLoading, setIpLoading] = useState(false);
  const [copied, setCopied] = useState(false);
  const [fetchedAt, setFetchedAt] = useState<number | null>(null);
  const fetchedAtRef = useRef<number | null>(null);

  const loadIp = useCallback(async () => {
    setIpLoading(true);
    try {
      setIp(await getPublicIp());
      setIpErr(null);
      const now = Date.now();
      setFetchedAt(now);
      fetchedAtRef.current = now;
    } catch (e) {
      setIp(null);
      setIpErr(e instanceof Error ? e.message : String(e));
    } finally {
      setIpLoading(false);
    }
  }, []);

  // 진입 시 1회 + 창으로 돌아올 때(포커스/탭 활성) 재조회. 값을 보러 오는
  // 그 순간을 갱신 트리거로 삼아, 유동 IP가 바뀌어도 항상 최신을 읽게 한다.
  // 잦은 alt-tab에 매번 요청하지 않도록 15초 디바운스.
  useEffect(() => {
    void loadIp();
    const refetchIfFocused = () => {
      if (document.visibilityState !== "visible") return;
      const last = fetchedAtRef.current;
      if (last != null && Date.now() - last < 15_000) return;
      void loadIp();
    };
    window.addEventListener("focus", refetchIfFocused);
    document.addEventListener("visibilitychange", refetchIfFocused);
    return () => {
      window.removeEventListener("focus", refetchIfFocused);
      document.removeEventListener("visibilitychange", refetchIfFocused);
    };
  }, [loadIp]);

  // tick 갱신마다 리렌더되므로 타이머 없이도 경과 시간이 자연히 갱신된다.
  const ageSec = fetchedAt != null ? Math.floor((Date.now() - fetchedAt) / 1000) : null;
  const ageLabel = ageSec == null ? null
    : ageSec < 10 ? "방금"
    : ageSec < 60 ? `${ageSec}초 전`
    : `${Math.floor(ageSec / 60)}분 전`;
  // 1분 넘으면 유동 IP 특성상 낡았을 수 있음을 색으로 힌트.
  const ageStale = ageSec != null && ageSec >= 60;

  const copyIp = async () => {
    if (!ip) return;
    try {
      await navigator.clipboard.writeText(ip);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      // http:// LAN 접속 등 비보안 컨텍스트에서는 clipboard API가 없다 —
      // IP 자체는 화면에 보이므로 수동으로 옮겨적으면 된다.
    }
  };

  return (
    <Card>
      <CardContent className="flex items-center justify-between">
        <div>
          <p className="text-xs font-medium text-zinc-500 mb-1">{market}</p>
          <p className="text-[32px] font-bold text-zinc-100 font-data leading-tight">
            {price != null ? price.toLocaleString() : "--"}
            <span className="text-sm ml-2 text-zinc-600 font-sans font-normal">KRW</span>
          </p>
        </div>
        <div className="flex items-center gap-2">
          <div className="flex items-center gap-1.5 rounded-lg border border-zinc-700/60 bg-zinc-800/40 px-2.5 py-1.5 text-xs">
            <span className="text-zinc-500">IP</span>
            {ipErr ? (
              <span className="text-rose-400" title={ipErr}>확인 실패</span>
            ) : (
              <button
                type="button"
                onClick={copyIp}
                disabled={!ip}
                title={ip ? "클릭하면 복사 — 업비트 API 키의 '허용 IP'에 등록하세요" : undefined}
                className="font-data text-zinc-200 hover:text-emerald-400 disabled:hover:text-zinc-200"
              >
                {copied ? "복사됨" : ip ?? "…"}
              </button>
            )}
            {ip && ageLabel && !copied && (
              <span
                className={ageStale ? "text-amber-500/80" : "text-zinc-600"}
                title={ageStale ? "유동 IP는 자주 바뀝니다 — 등록 직전 새로고침 권장" : "마지막 확인 시각"}
              >
                {ageLabel}
              </span>
            )}
            <button
              type="button"
              onClick={loadIp}
              disabled={ipLoading}
              title="다시 조회"
              className="text-zinc-500 hover:text-zinc-300"
            >
              <RefreshCw size={11} className={ipLoading ? "animate-spin" : ""} />
            </button>
          </div>
          {stale && price != null && (
            <span className="text-[10px] text-zinc-600">stale</span>
          )}
          {price != null && (
            <span className={`inline-flex items-center px-3 py-1.5 rounded-lg text-sm font-semibold font-data ${changeColor}`}>
              {change >= 0 ? "+" : ""}{change.toFixed(2)}%
            </span>
          )}
        </div>
      </CardContent>
    </Card>
  );
}
