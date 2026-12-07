import { useEffect, useMemo, useRef, useState } from "react";
import { CheckCheck, Inbox as InboxIcon, Lightbulb, PartyPopper, Search, Tags, X } from "lucide-react";
import { useAccounts, useAction, useApi, useEntities } from "../lib/hooks";
import { date, flow, titleCase } from "../lib/format";
import type { Txn } from "../lib/types";
import { LabelPanel } from "../components/LabelPanel";
import { CategoryPicker } from "../components/CategoryPicker";
import { Empty, EntityDot, Kbd, Loading, Segmented, Badge } from "../components/ui";
import { celebrate } from "../components/Confetti";
import { SimilarOffer } from "../components/SimilarOffer";
import { toast } from "../components/Toast";

type Row = Txn & { suggestion?: { label: string; kind: string; source: string } };

export default function Inbox() {
  const entities = useEntities();
  const [entity, setEntity] = useState<number | null>(null);
  const [view, setView] = useState<"inbox" | "backlog">("inbox");
  const [order, setOrder] = useState<"newest" | "oldest">("newest");
  const [search, setSearch] = useState("");
  const [selected, setSelected] = useState<number | null>(null);
  const [checked, setChecked] = useState<Set<number>>(new Set());
  const listRef = useRef<HTMLDivElement>(null);
  const counts = useApi<any>("txns.counts");
  const list = useApi<{ rows: Row[]; total: number }>("txns.list", { view, entity_id: entity, search, order, with_suggestions: true, limit: 2000 });
  const rows = list.data?.rows ?? [];
  const prevTotal = useRef<number | null>(null);

  useEffect(() => {
    const total = counts.data?.total;
    if (total === 0 && prevTotal.current && prevTotal.current > 0) {
      celebrate();
      toast("Inbox zero. Everything is labeled.", "success");
    }
    if (total != null) prevTotal.current = total;
  }, [counts.data?.total]);

  useEffect(() => {
    if (!rows.length) {
      setSelected(null);
      return;
    }
    if (selected == null || !rows.some((r) => r.id === selected)) setSelected(rows[0].id);
  }, [rows, selected]);

  const index = rows.findIndex((r) => r.id === selected);
  const move = (delta: number) => {
    if (!rows.length) return;
    const i = Math.max(0, Math.min(rows.length - 1, (index < 0 ? 0 : index) + delta));
    setSelected(rows[i].id);
    listRef.current?.querySelector(`[data-row="${rows[i].id}"]`)?.scrollIntoView({ block: "nearest" });
  };

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || document.querySelector('[role="dialog"]')) return;
      if (e.key === "ArrowDown") {
        e.preventDefault();
        move(1);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        move(-1);
      } else if (e.key === " " && selected != null) {
        e.preventDefault();
        toggle(selected);
      } else if (e.key === "/") {
        e.preventDefault();
        (document.querySelector("[data-testid=inbox-search]") as HTMLInputElement)?.focus();
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  });

  const toggle = (id: number, shift = false) => {
    setChecked((s) => {
      const n = new Set(s);
      if (shift && selected != null) {
        const a = rows.findIndex((r) => r.id === selected);
        const b = rows.findIndex((r) => r.id === id);
        for (let i = Math.min(a, b); i <= Math.max(a, b); i++) n.add(rows[i].id);
      } else if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });
  };

  const onDone = () => {
    const next = rows[index + 1] ?? rows[index - 1];
    setSelected(next?.id ?? null);
  };

  const tabs = [{ id: null as number | null, label: "All", color: undefined as string | undefined, n: counts.data?.total ?? 0 }].concat(
    entities.map((e) => ({ id: e.id, label: e.short_name, color: e.color, n: counts.data?.by_entity?.[String(e.id)] ?? 0 })),
  );

  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center gap-3 border-b border-line bg-white px-6 pt-6 pb-3">
        <h1 className="mr-2 text-[20px] font-bold tracking-tight">Inbox</h1>
        <div className="flex gap-1">
          {tabs.map((t) => (
            <button key={String(t.id)} data-testid={`entity-tab-${t.label}`} onClick={() => setEntity(t.id)}
              className={`flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-[12.5px] font-medium transition ${entity === t.id ? "bg-slate-900 text-white" : "text-slate-600 hover:bg-slate-100"}`}>
              {t.color && <EntityDot color={t.color} size={7} />}
              {t.label}
              <span className={`tabular text-[11px] ${entity === t.id ? "text-white/70" : "text-slate-400"}`}>{t.n}</span>
            </button>
          ))}
        </div>
        <div className="ml-auto flex items-center gap-2">
          {(counts.data?.backlog ?? 0) > 0 && (
            <Segmented size="sm" value={view} onChange={setView} options={[{ value: "inbox", label: "Inbox" }, { value: "backlog", label: `Before books start (${counts.data.backlog})` }]} />
          )}
          <Segmented size="sm" value={order} onChange={setOrder} options={[{ value: "newest", label: "Newest" }, { value: "oldest", label: "Oldest" }]} />
          <div className="field flex !w-56 items-center gap-1.5 !py-1">
            <Search size={13} className="text-slate-400" />
            <input data-testid="inbox-search" className="w-full bg-transparent outline-none" placeholder="Search name or amount" value={search} onChange={(e) => setSearch(e.target.value)} />
            <Kbd>/</Kbd>
          </div>
        </div>
      </div>

      <SimilarOffer />
      <div className="flex min-h-0 flex-1">
        <div className="flex w-[430px] shrink-0 flex-col border-r border-line bg-white">
          {checked.size > 0 && <BulkBar ids={[...checked]} entityId={entity} rows={rows} onClear={() => setChecked(new Set())} />}
          <div ref={listRef} className="min-h-0 flex-1 overflow-y-auto" data-testid="inbox-list">
            {list.isLoading ? (
              <Loading />
            ) : rows.length === 0 ? (
              <Empty icon={<PartyPopper size={40} />} title={search ? "Nothing matches" : "All caught up"}>
                {search ? "Try another search." : "New transactions land here after each sync. Label them and they flow into your reports."}
              </Empty>
            ) : (
              rows.map((r) => (
                <div key={r.id} data-row={r.id} data-testid="inbox-row" onClick={(e) => (e.metaKey || e.shiftKey ? toggle(r.id, e.shiftKey) : setSelected(r.id))}
                  className={`group flex cursor-pointer items-center gap-3 border-b border-slate-100 px-4 py-2.5 transition ${selected === r.id ? "bg-indigo-50/70" : "hover:bg-slate-50"}`}>
                  <input type="checkbox" checked={checked.has(r.id)} onClick={(e) => e.stopPropagation()} onChange={() => toggle(r.id)}
                    className={`shrink-0 ${checked.size || checked.has(r.id) ? "" : "opacity-0 group-hover:opacity-100"}`} aria-label="Select" />
                  <EntityDot color={r.entity_color} />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5">
                      <span className="truncate text-[13px] font-medium text-slate-800">{r.merchant_name ?? titleCase(r.name)}</span>
                      {r.pending && <Badge tone="amber">Pending</Badge>}
                    </div>
                    <div className="flex items-center gap-1.5 truncate text-[11.5px] text-slate-400">
                      <span className="truncate">{r.account_name}</span>
                      {r.suggestion && (
                        <span className="flex shrink-0 items-center gap-0.5 text-indigo-500"><Lightbulb size={10} />{r.suggestion.label}</span>
                      )}
                    </div>
                  </div>
                  <div className="text-right">
                    <div className={`tabular text-[13px] font-semibold ${r.amount < 0 ? "text-emerald-600" : ""}`}>{flow(r.amount)}</div>
                    <div className="text-[11px] text-slate-400">{date(r.date)}</div>
                  </div>
                </div>
              ))
            )}
          </div>
          <div className="flex items-center justify-between border-t border-line px-4 py-2 text-[11.5px] text-slate-400">
            <span className="tabular">{list.data?.total ?? 0} to label</span>
            <span><Kbd>↑</Kbd><Kbd>↓</Kbd> move · type to pick category · <Kbd>1</Kbd>–<Kbd>7</Kbd> type · <Kbd>⏎</Kbd> save</span>
          </div>
        </div>
        <div className="min-w-0 flex-1 overflow-y-auto bg-white">
          {selected != null ? <LabelPanel key={selected} txnId={selected} onDone={onDone} /> : <Empty icon={<InboxIcon size={40} />} title="Nothing selected" />}
        </div>
      </div>
    </div>
  );
}

function BulkBar({ ids, rows, entityId, onClear }: { ids: number[]; rows: Row[]; entityId: number | null; onClear: () => void }) {
  const accept = useAction<any, any>("txns.accept_suggestions", { success: (r) => `Labeled ${r.labeled}${r.skipped ? ` · ${r.skipped} had no suggestion` : ""}` });
  const bulk = useAction<any, any>("txns.label_bulk", { success: (r) => `Labeled ${r.labeled}${r.errors?.length ? ` · ${r.errors.length} failed` : ""}` });
  const sel = rows.filter((r) => ids.includes(r.id));
  const ents = useMemo(() => [...new Set(sel.map((r) => r.entity_id))], [sel]);
  const oneEntity = ents.length === 1 ? ents[0] : entityId;
  const accounts = useAccounts(oneEntity ?? -1);
  const [kind, setKind] = useState<"expense" | "income">(sel.every((r) => r.amount < 0) ? "income" : "expense");
  const [picking, setPicking] = useState(false);
  const withSug = sel.filter((r) => r.suggestion).length;
  return (
    <div className="pop-in flex flex-col gap-2 border-b border-indigo-100 bg-indigo-50/70 px-4 py-2.5" data-testid="bulk-bar">
      <div className="flex items-center gap-2">
        <span className="text-[12.5px] font-semibold text-indigo-900">{ids.length} selected</span>
        <button className="btn !py-1 text-[12px]" disabled={!withSug || accept.isPending} onClick={() => accept.mutate({ txn_ids: ids }, { onSuccess: onClear })} data-testid="bulk-accept">
          <CheckCheck size={13} /> Accept {withSug} suggestion{withSug === 1 ? "" : "s"}
        </button>
        <button className="btn !py-1 text-[12px]" disabled={ents.length > 1} title={ents.length > 1 ? "Select transactions from one entity" : ""} onClick={() => setPicking((p) => !p)} data-testid="bulk-label">
          <Tags size={13} /> Label all as…
        </button>
        <button className="btn-ghost ml-auto p-1" onClick={onClear} aria-label="Clear selection"><X size={14} /></button>
      </div>
      {picking && oneEntity && (
        <div className="flex items-center gap-2">
          <Segmented size="sm" value={kind} onChange={setKind} options={[{ value: "expense", label: "Expense" }, { value: "income", label: "Income" }]} />
          <div className="flex-1">
            <CategoryPicker accounts={accounts.filter((a) => a.type === kind)} value={null} autoFocus testId="bulk-category"
              onChange={(id) => bulk.mutate({ txn_ids: ids, kind, account_id: id }, { onSuccess: () => { setPicking(false); onClear(); } })} />
          </div>
        </div>
      )}
    </div>
  );
}
