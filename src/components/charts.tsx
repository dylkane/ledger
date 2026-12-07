import { useState, type ReactNode } from "react";
import { compact, money } from "../lib/format";

export interface Slice {
  key: string;
  label: string;
  value: number;
  color: string;
  sub?: string;
}

function arc(cx: number, cy: number, r: number, a0: number, a1: number) {
  const p = (a: number) => [cx + r * Math.cos(a), cy + r * Math.sin(a)];
  const [x0, y0] = p(a0);
  const [x1, y1] = p(a1);
  const large = a1 - a0 > Math.PI ? 1 : 0;
  return `M ${x0} ${y0} A ${r} ${r} 0 ${large} 1 ${x1} ${y1}`;
}

/** Donut with an optional inner ring (e.g. entity share) and hover readout. */
export function Donut({ slices, inner, size = 240, thickness = 30, center, onSelect, selected }: {
  slices: Slice[];
  inner?: Slice[];
  size?: number;
  thickness?: number;
  center?: ReactNode;
  onSelect?: (key: string | null) => void;
  selected?: string | null;
}) {
  const [hover, setHover] = useState<Slice | null>(null);
  const total = slices.reduce((s, x) => s + Math.max(0, x.value), 0);
  const cx = size / 2;
  const r = size / 2 - thickness / 2 - 4;
  const gap = slices.length > 1 ? 0.012 : 0;
  let a = -Math.PI / 2;
  const ring = (list: Slice[], radius: number, width: number, interactive: boolean) => {
    const t = list.reduce((s, x) => s + Math.max(0, x.value), 0);
    let start = -Math.PI / 2;
    return list.map((s) => {
      const frac = t > 0 ? Math.max(0, s.value) / t : 0;
      const a0 = start + gap / 2;
      const a1 = start + frac * Math.PI * 2 - gap / 2;
      start += frac * Math.PI * 2;
      if (frac <= 0) return null;
      const dim = selected && selected !== s.key;
      if (frac >= 0.9999)
        return <circle key={s.key} cx={cx} cy={cx} r={radius} fill="none" stroke={s.color} strokeWidth={width} opacity={dim ? 0.3 : 1} />;
      return (
        <path
          key={s.key}
          d={arc(cx, cx, radius, a0, Math.max(a0 + 0.001, a1))}
          fill="none"
          stroke={s.color}
          strokeWidth={hover?.key === s.key && interactive ? width + 6 : width}
          opacity={dim ? 0.3 : 1}
          style={{ transition: "stroke-width .12s, opacity .12s", cursor: interactive && onSelect ? "pointer" : "default" }}
          onMouseEnter={() => interactive && setHover(s)}
          onMouseLeave={() => interactive && setHover(null)}
          onClick={() => interactive && onSelect?.(selected === s.key ? null : s.key)}
        />
      );
    });
  };
  void a;
  return (
    <div className="relative" style={{ width: size, height: size }}>
      <svg width={size} height={size}>
        {total === 0 && <circle cx={cx} cy={cx} r={r} fill="none" stroke="#eef0f4" strokeWidth={thickness} />}
        {ring(slices, r, thickness, true)}
        {inner && ring(inner, r - thickness / 2 - 9, 8, false)}
      </svg>
      <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center text-center">
        {hover ? (
          <>
            <div className="max-w-[60%] truncate text-[12px] font-medium text-slate-500">{hover.label}</div>
            <div className="tabular text-[20px] font-bold">{money(hover.value)}</div>
            <div className="text-[12px] text-slate-400">{total ? Math.round((hover.value / total) * 100) : 0}%</div>
          </>
        ) : (
          center
        )}
      </div>
    </div>
  );
}

export function Legend({ slices, total, onSelect, selected, max = 12 }: { slices: Slice[]; total: number; onSelect?: (k: string | null) => void; selected?: string | null; max?: number }) {
  const shown = slices.slice(0, max);
  return (
    <div className="flex flex-col gap-0.5">
      {shown.map((s) => (
        <button
          key={s.key}
          onClick={() => onSelect?.(selected === s.key ? null : s.key)}
          className={`flex items-center gap-2.5 rounded-lg px-2 py-1.5 text-left transition hover:bg-slate-50 ${selected === s.key ? "bg-slate-100" : ""}`}
        >
          <span className="h-2.5 w-2.5 shrink-0 rounded-sm" style={{ background: s.color }} />
          <span className="min-w-0 flex-1 truncate text-[13px] font-medium text-slate-700">
            {s.label}
            {s.sub && <span className="ml-1.5 text-[11.5px] font-normal text-slate-400">{s.sub}</span>}
          </span>
          <span className="tabular text-[12px] text-slate-400">{total ? Math.round((s.value / total) * 100) : 0}%</span>
          <span className="tabular w-24 text-right text-[13px] font-semibold">{money(s.value)}</span>
        </button>
      ))}
      {slices.length > max && <div className="px-2 pt-1 text-[12px] text-slate-400">+{slices.length - max} more</div>}
    </div>
  );
}

export function HBars({ rows, color = "#6366f1" }: { rows: { label: ReactNode; value: number; color?: string; sub?: ReactNode }[]; color?: string }) {
  const max = Math.max(1, ...rows.map((r) => Math.abs(r.value)));
  return (
    <div className="flex flex-col gap-2">
      {rows.map((r, i) => (
        <div key={i}>
          <div className="mb-1 flex items-baseline justify-between text-[12.5px]">
            <span className="truncate font-medium text-slate-700">{r.label}</span>
            <span className="tabular font-semibold">{money(r.value)}</span>
          </div>
          <div className="h-2 overflow-hidden rounded-full bg-slate-100">
            <div className="h-full rounded-full" style={{ width: `${(Math.abs(r.value) / max) * 100}%`, background: r.color ?? color }} />
          </div>
          {r.sub && <div className="mt-0.5 text-[11.5px] text-slate-400">{r.sub}</div>}
        </div>
      ))}
    </div>
  );
}

/** Paired monthly bars: income vs spending. */
export function TrendBars({ data, height = 150 }: { data: { month: string; income: number; spending: number }[]; height?: number }) {
  const max = Math.max(1, ...data.flatMap((d) => [d.income, d.spending]));
  const [hover, setHover] = useState<number | null>(null);
  return (
    <div>
      <div className="flex items-end gap-3" style={{ height }}>
        {data.map((d, i) => (
          <div key={d.month} className="relative flex flex-1 items-end justify-center gap-1" style={{ height }} onMouseEnter={() => setHover(i)} onMouseLeave={() => setHover(null)}>
            <div className="w-1/2 max-w-4 rounded-t bg-emerald-400/80" style={{ height: `${(d.income / max) * 100}%` }} />
            <div className="w-1/2 max-w-4 rounded-t bg-indigo-400/90" style={{ height: `${(d.spending / max) * 100}%` }} />
            {hover === i && (
              <div className="absolute bottom-full z-10 mb-1 rounded-lg bg-slate-900 px-2 py-1 text-[11px] whitespace-nowrap text-white shadow-lg">
                In {compact(d.income)} · Out {compact(d.spending)}
              </div>
            )}
          </div>
        ))}
      </div>
      <div className="mt-1.5 flex gap-3">
        {data.map((d) => (
          <div key={d.month} className="flex-1 text-center text-[10.5px] text-slate-400">
            {["J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D"][Number(d.month.slice(5)) - 1]}
          </div>
        ))}
      </div>
    </div>
  );
}

export function LineChart({ points, height = 160, color = "#4f46e5" }: { points: { date: string; value: number }[]; height?: number; color?: string }) {
  const [hover, setHover] = useState<number | null>(null);
  if (points.length < 2) return <div className="flex items-center justify-center text-[12px] text-slate-400" style={{ height }}>History builds up as Ledger syncs each day.</div>;
  const w = 600;
  const vals = points.map((p) => p.value);
  const min = Math.min(...vals);
  const max = Math.max(...vals);
  const pad = (max - min) * 0.1 || 1;
  const y = (v: number) => height - 8 - ((v - (min - pad)) / (max - min + 2 * pad)) * (height - 16);
  const x = (i: number) => (i / (points.length - 1)) * w;
  const d = points.map((p, i) => `${i ? "L" : "M"}${x(i)},${y(p.value)}`).join(" ");
  return (
    <div className="relative">
      <svg viewBox={`0 0 ${w} ${height}`} preserveAspectRatio="none" className="w-full" style={{ height }}
        onMouseMove={(e) => {
          const r = (e.currentTarget as SVGSVGElement).getBoundingClientRect();
          setHover(Math.round(((e.clientX - r.left) / r.width) * (points.length - 1)));
        }}
        onMouseLeave={() => setHover(null)}>
        <defs>
          <linearGradient id="lc" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stopColor={color} stopOpacity="0.18" />
            <stop offset="1" stopColor={color} stopOpacity="0" />
          </linearGradient>
        </defs>
        <path d={`${d} L${w},${height} L0,${height} Z`} fill="url(#lc)" />
        <path d={d} fill="none" stroke={color} strokeWidth={2.2} vectorEffect="non-scaling-stroke" />
        {hover != null && <line x1={x(hover)} x2={x(hover)} y1={0} y2={height} stroke="#cbd5e1" vectorEffect="non-scaling-stroke" />}
      </svg>
      {hover != null && points[hover] && (
        <div className="pointer-events-none absolute top-0 right-0 rounded-lg bg-slate-900 px-2 py-1 text-[11px] text-white">
          {points[hover].date} · {money(points[hover].value)}
        </div>
      )}
    </div>
  );
}

export const PALETTES: Record<string, string[]> = {
  household: ["#0d9488", "#14b8a6", "#2dd4bf", "#5eead4", "#0f766e", "#99f6e4", "#115e59", "#06b6d4", "#22d3ee", "#67e8f9", "#0891b2", "#a5f3fc", "#155e75", "#38bdf8", "#7dd3fc"],
  business: ["#2563eb", "#3b82f6", "#60a5fa", "#1d4ed8", "#93c5fd", "#1e40af", "#7c3aed", "#8b5cf6", "#a78bfa", "#6d28d9", "#c4b5fd", "#e11d48", "#f43f5e", "#fb7185", "#be123c"],
};

/** Shade of an entity color for the i-th slice so businesses read as one family. */
export function shade(hex: string, i: number) {
  const n = parseInt(hex.slice(1), 16);
  const [r, g, b] = [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  const t = [0, 0.22, -0.18, 0.38, -0.32, 0.5, 0.12, -0.08, 0.3, 0.6][i % 10];
  const mix = (c: number) => Math.round(t >= 0 ? c + (255 - c) * t : c * (1 + t));
  return `#${[mix(r), mix(g), mix(b)].map((c) => c.toString(16).padStart(2, "0")).join("")}`;
}
