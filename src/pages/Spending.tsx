import { useMemo, useState } from "react";
import { Link } from "react-router-dom";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { useApi, useEntities, useToday } from "../lib/hooks";
import { addMonths, compact, money, monthLabel, monthRange } from "../lib/format";
import { Donut, HBars, Legend, shade, TrendBars, type Slice } from "../components/charts";
import { EntityDot, Loading, PageHeader, Segmented, Stat } from "../components/ui";

type Mode = "month" | "year" | "custom";

export default function Spending() {
  const [view, setView] = useState<"categories" | "tags">("categories");
  return view === "categories" ? <Categories view={view} setView={setView} /> : <Tags view={view} setView={setView} />;
}

function ViewToggle({ view, setView }: { view: "categories" | "tags"; setView: (v: "categories" | "tags") => void }) {
  return <Segmented value={view} onChange={setView} options={[{ value: "categories", label: "Categories" }, { value: "tags", label: "Tags" }]} />;
}

function Tags({ view, setView }: { view: "categories" | "tags"; setView: (v: "categories" | "tags") => void }) {
  const today = useToday();
  const [year, setYear] = useState(Number(today.slice(0, 4)));
  const [sel, setSel] = useState<number | null>(null);
  const r = useApi<any>("tags.report", { start: `${year}-01-01`, end: `${year}-12-31`, tag_id: sel });
  const tags: any[] = r.data?.tags ?? [];
  const selected = tags.find((t) => t.id === sel);
  return (
    <div className="pb-10">
      <PageHeader title="Spending" subtitle="Tags are your own labels (a side project, a trip, a renovation). They cut across categories and businesses and don't affect the books.">
        <ViewToggle view={view} setView={setView} />
      </PageHeader>
      <div className="flex items-center gap-1 px-8 pb-5">
        <button className="btn-ghost p-1.5" onClick={() => setYear(year - 1)} aria-label="Previous year"><ChevronLeft size={16} /></button>
        <div className="w-20 text-center text-[15px] font-semibold">{year}</div>
        <button className="btn-ghost p-1.5" onClick={() => setYear(year + 1)} aria-label="Next year"><ChevronRight size={16} /></button>
      </div>
      {!r.data ? <Loading /> : tags.length === 0 ? (
        <div className="px-8"><div className="card p-10 text-center text-[13px] text-slate-500">No tags yet. Add one in the Tags field while labeling a transaction.</div></div>
      ) : (
        <div className="grid grid-cols-12 gap-5 px-8">
          <div className="card col-span-5 p-5">
            <div className="mb-3 text-[13px] font-semibold text-slate-500">By tag · {year}</div>
            <div className="flex flex-col gap-1">
              {tags.map((t) => (
                <button key={t.id} onClick={() => setSel(sel === t.id ? null : t.id)} data-testid={`tag-row-${t.name}`}
                  className={`flex items-center gap-3 rounded-lg px-2 py-2 text-left transition hover:bg-slate-50 ${sel === t.id ? "bg-slate-100" : ""}`}>
                  <span className="h-2.5 w-2.5 rounded-sm" style={{ background: t.color }} />
                  <span className="flex-1 text-[13px] font-medium">{t.name} <span className="font-normal text-slate-400">· {t.count}</span></span>
                  <span className="tabular w-24 text-right text-[12.5px]">{money(t.spent)} out</span>
                  {t.received > 0 && <span className="tabular w-24 text-right text-[12.5px] text-emerald-600">{money(t.received)} in</span>}
                </button>
              ))}
            </div>
          </div>
          <div className="card col-span-7 p-5">
            {selected ? (
              <>
                <div className="mb-4 grid grid-cols-3 gap-4">
                  <Stat label={`${selected.name} · out`} value={compact(selected.spent)} />
                  <Stat label="In" value={compact(selected.received)} tone="good" />
                  <Stat label="Net" value={compact(selected.net)} tone={selected.net >= 0 ? "good" : "bad"} />
                </div>
                <div className="mb-2 text-[12px] text-slate-500">Last 12 months</div>
                <TrendBars data={r.data.months} height={160} />
              </>
            ) : (
              <HBars rows={tags.filter((t) => t.spent > 0).map((t) => ({ label: t.name, value: t.spent, color: t.color, sub: t.received ? `${money(t.received)} came in` : undefined }))} />
            )}
          </div>
        </div>
      )}
    </div>
  );
}

function Categories({ view, setView }: { view: "categories" | "tags"; setView: (v: "categories" | "tags") => void }) {
  const today = useToday();
  const entities = useEntities();
  const [mode, setMode] = useState<Mode>("month");
  const [ym, setYm] = useState(today.slice(0, 7));
  const [year, setYear] = useState(Number(today.slice(0, 4)));
  const [custom, setCustom] = useState<[string, string]>([`${today.slice(0, 4)}-01-01`, today]);
  const [on, setOn] = useState<Set<number> | null>(null);
  const [selected, setSelected] = useState<string | null>(null);

  const [start, end] = mode === "month" ? monthRange(ym) : mode === "year" ? [`${year}-01-01`, `${year}-12-31`] : custom;
  const active = on ?? new Set(entities.map((e) => e.id));
  const ids = [...active];
  const data = useApi<any>("reports.spending", { start, end, entity_ids: ids }, { enabled: entities.length > 0 });
  const trend = useApi<any[]>("reports.trend", { months: 12 });

  const { slices, inner, catsBySlice } = useMemo(() => {
    const groups: any[] = data.data?.groups ?? [];
    const idx: Record<number, number> = {};
    const slices: Slice[] = groups.map((g) => {
      const i = (idx[g.entity_id] = (idx[g.entity_id] ?? -1) + 1);
      return { key: `${g.entity_id}|${g.group}`, label: g.group, sub: g.entity_short, value: g.amount, color: shade(g.entity_color, i) };
    });
    const byEnt = new Map<number, { label: string; value: number; color: string }>();
    for (const g of groups) {
      const e = byEnt.get(g.entity_id) ?? { label: g.entity_short, value: 0, color: g.entity_color };
      e.value += g.amount;
      byEnt.set(g.entity_id, e);
    }
    const inner: Slice[] = [...byEnt.entries()].map(([id, e]) => ({ key: String(id), ...e }));
    const catsBySlice: Record<string, any[]> = {};
    for (const c of data.data?.categories ?? []) {
      const k = `${c.entity_id}|${c.group}`;
      (catsBySlice[k] ??= []).push(c);
    }
    return { slices, inner, catsBySlice };
  }, [data.data]);

  const toggle = (id: number) => {
    const n = new Set(active);
    if (n.has(id)) n.delete(id);
    else n.add(id);
    if (n.size === 0) return;
    setOn(n);
    setSelected(null);
  };

  const total = data.data?.total ?? 0;
  const income = data.data?.total_income ?? 0;
  const detail = selected ? catsBySlice[selected] ?? [] : (data.data?.categories ?? []).slice(0, 12);
  const selSlice = slices.find((s) => s.key === selected);

  return (
    <div className="pb-10">
      <PageHeader title="Spending" subtitle="Labeled transactions only. Transfers, card payments, and savings moves are never counted as spending.">
        <ViewToggle view={view} setView={setView} />
        <Segmented value={mode} onChange={(m) => { setMode(m); setSelected(null); }} options={[{ value: "month", label: "Month" }, { value: "year", label: "Year" }, { value: "custom", label: "Custom" }]} />
      </PageHeader>
      <div className="flex flex-wrap items-center gap-3 px-8 pb-5">
        {mode === "month" && (
          <div className="flex items-center gap-1">
            <button className="btn-ghost p-1.5" onClick={() => setYm(addMonths(ym, -1))} aria-label="Previous month"><ChevronLeft size={16} /></button>
            <div className="w-36 text-center text-[15px] font-semibold" data-testid="period-label">{monthLabel(ym, true)}</div>
            <button className="btn-ghost p-1.5" onClick={() => setYm(addMonths(ym, 1))} aria-label="Next month"><ChevronRight size={16} /></button>
            {ym !== today.slice(0, 7) && <button className="btn-ghost text-[12px]" onClick={() => setYm(today.slice(0, 7))}>This month</button>}
          </div>
        )}
        {mode === "year" && (
          <div className="flex items-center gap-1">
            <button className="btn-ghost p-1.5" onClick={() => setYear(year - 1)} aria-label="Previous year"><ChevronLeft size={16} /></button>
            <div className="w-20 text-center text-[15px] font-semibold" data-testid="period-label">{year}</div>
            <button className="btn-ghost p-1.5" onClick={() => setYear(year + 1)} aria-label="Next year"><ChevronRight size={16} /></button>
          </div>
        )}
        {mode === "custom" && (
          <div className="flex items-center gap-2">
            <input type="date" className="field !w-auto !py-1" value={custom[0]} onChange={(e) => setCustom([e.target.value, custom[1]])} />
            <span className="text-slate-400">–</span>
            <input type="date" className="field !w-auto !py-1" value={custom[1]} onChange={(e) => setCustom([custom[0], e.target.value])} />
          </div>
        )}
        <div className="ml-auto flex gap-1.5">
          {entities.map((e) => (
            <button key={e.id} onClick={() => toggle(e.id)} data-testid={`spend-toggle-${e.slug}`}
              className={`flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[12px] font-semibold transition ${active.has(e.id) ? "border-transparent text-white" : "border-line bg-white text-slate-400"}`}
              style={active.has(e.id) ? { background: e.color } : undefined}>
              <EntityDot color={active.has(e.id) ? "#fff" : e.color} size={6} /> {e.short_name}
            </button>
          ))}
        </div>
      </div>

      {!data.data ? <Loading /> : (
        <div className="grid grid-cols-12 gap-5 px-8">
          <div className="card col-span-7 p-6">
            <div className="flex items-center gap-8">
              <Donut slices={slices} inner={inner} size={290} thickness={36} selected={selected} onSelect={setSelected}
                center={<><div className="text-[12px] font-medium text-slate-400">{selSlice ? selSlice.label : "Total spent"}</div><div className="tabular text-[26px] font-bold" data-testid="spend-total">{money(selSlice ? selSlice.value : total)}</div>{data.data.unlabeled > 0 && <Link to="/inbox" className="pointer-events-auto text-[11px] text-amber-600 hover:underline">{data.data.unlabeled} unlabeled</Link>}</>} />
              <div className="min-w-0 flex-1"><Legend slices={slices} total={total} selected={selected} onSelect={setSelected} max={14} /></div>
            </div>
            <div className="mt-4 flex flex-wrap gap-4 border-t border-line pt-3 text-[11.5px] text-slate-500">
              {inner.map((i) => <span key={i.key} className="flex items-center gap-1.5"><EntityDot color={i.color} /> {i.label} {compact(i.value)} ({total ? Math.round((i.value / total) * 100) : 0}%)</span>)}
              <span className="ml-auto">Inner ring: business vs household share</span>
            </div>
          </div>
          <div className="col-span-5 flex flex-col gap-5">
            <div className="card grid grid-cols-3 gap-4 p-5">
              <Stat label="Spent" value={compact(total)} />
              <Stat label="Income" value={compact(income)} tone="good" />
              <Stat label="Net" value={compact(income - total)} tone={income - total >= 0 ? "good" : "bad"} />
            </div>
            <div className="card flex-1 p-5">
              <div className="mb-3 text-[13px] font-semibold text-slate-500">{selSlice ? `${selSlice.label} · ${selSlice.sub}` : "Top categories"}</div>
              <HBars rows={detail.map((c: any) => ({ label: c.name, value: c.amount, color: c.entity_color, sub: `${c.entity_short} · ${c.count} transaction${c.count === 1 ? "" : "s"}` }))} />
            </div>
          </div>
          <div className="card col-span-12 p-5">
            <div className="mb-4 text-[13px] font-semibold text-slate-500">Last 12 months · all entities</div>
            {trend.data && <TrendBars data={trend.data} height={140} />}
          </div>
        </div>
      )}
    </div>
  );
}
