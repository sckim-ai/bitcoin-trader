import { useEffect } from "react";
import { Play, Square } from "lucide-react";
import { monthsBetween, useWalkforwardStore, type WalkforwardOpts } from "../../stores/walkforwardStore";
import { useSimulationStore } from "../../stores/simulationStore";
import { Card, CardContent, CardHeader } from "../ui/Card";
import { Button } from "../ui/Button";
import { Select } from "../ui/Select";
import { NumberInput } from "../ui/NumberInput";

function Chip({ active, onClick, children }: { active: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={`px-3 py-1.5 text-xs rounded-lg border transition-colors ${
        active
          ? "bg-amber-500/15 border-amber-500/40 text-amber-400 font-semibold"
          : "bg-[#141419] border-[#1e1e26] text-zinc-400 hover:text-zinc-200"
      }`}
    >
      {children}
    </button>
  );
}

function Group<T extends string | number>({ label, value, options, onChange }: {
  label: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
}) {
  return (
    <div className="space-y-1.5">
      <p className="text-xs font-medium text-zinc-500">{label}</p>
      <div className="flex flex-wrap gap-1.5">
        {options.map((o) => (
          <Chip key={String(o.value)} active={o.value === value} onClick={() => onChange(o.value)}>{o.label}</Chip>
        ))}
      </div>
    </div>
  );
}

const SELECT_OPTIONS = [
  { value: "median", label: "★ 추천 (Median 최대)" },
  { value: "return", label: "학습 수익 최대" },
  { value: "random", label: "무작위 (front 평균)" },
  { value: "balanced", label: "균형 (IS·OOS)" },
];

export default function WalkforwardPanel() {
  const { opts, config, running, progress, error, setOpts, start, cancel } = useWalkforwardStore();
  const strategies = useSimulationStore((s) => s.strategies);
  const market = useSimulationStore((s) => s.market);
  const fetchStrategies = useSimulationStore((s) => s.fetchStrategies);

  useEffect(() => {
    if (strategies.length === 0) void fetchStrategies();
  }, [strategies.length, fetchStrategies]);
  // 시장이 바뀌면 config를 다시 파생한다.
  useEffect(() => {
    setOpts({});
  }, [market, setOpts]);

  const set = <K extends keyof WalkforwardOpts>(k: K, v: WalkforwardOpts[K]) => setOpts({ [k]: v });
  const toggleStrategy = (key: string) => {
    const has = opts.strategies.includes(key);
    set("strategies", has ? opts.strategies.filter((k) => k !== key) : [...opts.strategies, key]);
  };

  const folds = Math.floor(monthsBetween(config.deploy_start, config.end) / config.test_months);
  const estSec = opts.strategies.length * opts.repeats * folds * 2.5 * (opts.popGen[0] * opts.popGen[1] / 10000);
  const estText = estSec >= 3600 ? `약 ${(estSec / 3600).toFixed(1)}시간` : `약 ${Math.max(1, Math.round(estSec / 60))}분`;

  const pct = progress && progress.total_units > 0 ? (progress.done_units / progress.total_units) * 100 : 0;
  const rule = typeof config.select === "string" ? config.select : "wr_match";

  return (
    <Card>
      <CardHeader>
        <h2 className="text-sm font-semibold text-zinc-300">워크포워드 설정 ({market})</h2>
      </CardHeader>
      <CardContent className="space-y-4">
        <fieldset disabled={running} className="space-y-4 disabled:opacity-60 min-w-0">
        <div className="space-y-1.5">
          <p className="text-xs font-medium text-zinc-500">전략 (여러 개 선택)</p>
          <div className="flex flex-wrap gap-1.5">
            {strategies.map((s) => (
              <Chip key={s.key} active={opts.strategies.includes(s.key)} onClick={() => toggleStrategy(s.key)}>{s.key}</Chip>
            ))}
          </div>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-4">
          <Group label="학습 구간" value={opts.learn} onChange={(v) => set("learn", v)}
            options={[{ value: "cum", label: "누적 (2020-01~)" }, { value: 24, label: "최근 24개월" }, { value: 12, label: "최근 12개월" }]} />
          <Group label="OOS 목적함수" value={opts.oos} onChange={(v) => set("oos", v)}
            options={[{ value: 0, label: "사용 안 함" }, { value: 6, label: "최근 6개월" }]} />
          <Group label="재설정 주기" value={opts.reset} onChange={(v) => set("reset", v)}
            options={[{ value: 1, label: "1개월" }, { value: 3, label: "3개월" }, { value: 6, label: "6개월" }, { value: 0, label: "재설정 안 함" }]} />
          <Group label="운용 시작" value={opts.deployStart} onChange={(v) => set("deployStart", v)}
            options={["2021-10-01", "2022-07-01", "2023-01-01"].map((d) => ({ value: d, label: d }))} />
          <Group label="반복" value={opts.repeats} onChange={(v) => set("repeats", v)}
            options={[3, 6, 10].map((n) => ({ value: n, label: `${n}회` }))} />
          <Group label="비용 (편도)" value={opts.slippage} onChange={(v) => set("slippage", v)}
            options={[{ value: 0.0005, label: "0.1%" }, { value: 0.0015, label: "0.2%" }]} />
          <Group label="숏 (V15-ML만 해당)" value={opts.allowShort ?? 0} onChange={(v) => set("allowShort", v)}
            options={[{ value: 0, label: "미포함" }, { value: 1, label: "포함" }]} />
          {opts.allowShort === 1 && (
            <div className="w-60">
              <NumberInput
                label="숏 규모 (0.1 ~ 0.837)"
                value={opts.shortSize ?? 0.5}
                onValueChange={(v) => set("shortSize", v)}
                min={0.1}
                max={0.837}
                step={0.05}
                title="자금 대비 빌려서 파는 비율. 구간마다 모든 해를 이 값으로 평가하고, 고른 해도 이 규모로 운용 구간을 계산합니다. 0.837은 거래소 최대 LTV 85% 기준의 상한이고, 넘는 값은 0.837로 계산합니다. 0.594를 넘으면 진입 LTV가 60%보다 높아져 자체 청산 · 강제청산에 가까워집니다."
              />
            </div>
          )}
          <Group label="인구 · 세대" value={opts.popGen.join("·")} onChange={(v) => set("popGen", v === "200·150" ? [200, 150] : [100, 100])}
            options={[{ value: "100·100", label: "100·100" }, { value: "200·150", label: "200·150" }]} />
          <div className="w-60">
            <Select label="해 선택" value={rule} onChange={(e) => set("select", e.target.value as WalkforwardOpts["select"])}
              options={opts.oos > 0 ? SELECT_OPTIONS : SELECT_OPTIONS.filter((o) => o.value !== "balanced")} />
          </div>
          <div className="space-y-1.5">
            <p className="text-xs font-medium text-zinc-500">목적함수</p>
            <div className="flex flex-wrap gap-1.5">
              {config.optimizer.objectives.map((o) => (
                <span key={o} className="px-2 py-1 text-[11px] rounded-md bg-zinc-800 text-zinc-400">{o}</span>
              ))}
            </div>
          </div>
        </div>
        </fieldset>

        <div className="flex items-center gap-3 flex-wrap">
          {running ? (
            <Button variant="danger" onClick={() => void cancel()}><Square size={14} />취소</Button>
          ) : (
            <Button onClick={() => void start()} disabled={opts.strategies.length === 0}><Play size={16} />워크포워드 실행</Button>
          )}
          <span className="text-xs text-zinc-500 tabular-nums">
            예상 {estText} · {folds}구간 × {opts.repeats}회 × {opts.strategies.length}전략
          </span>
        </div>

        {running && (
          <div className="space-y-1.5">
            <div className="h-2 rounded-full bg-zinc-800 overflow-hidden">
              <div className="h-full bg-amber-500 transition-all" style={{ width: `${pct}%` }} />
            </div>
            <p className="text-xs text-zinc-400 tabular-nums">
              {progress
                ? `${progress.strategy_key} · 반복 ${progress.repeat + 1}/${opts.repeats} · 구간 ${progress.fold + 1}/${progress.total_folds} (${pct.toFixed(0)}%)`
                : "시작 중..."}
            </p>
          </div>
        )}

        {error && (
          <div className="bg-rose-500/10 border border-rose-500/20 rounded-xl px-4 py-3 text-rose-400 text-sm">{error}</div>
        )}
      </CardContent>
    </Card>
  );
}
