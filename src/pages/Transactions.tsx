import { useState } from "react";
import { useSearchParams } from "react-router-dom";
import { Download, Link2, Paperclip, Search, X } from "lucide-react";
import { useAccounts, useAction, useApi, useEntities } from "../lib/hooks";
import { date, flow, KIND_LABEL, titleCase } from "../lib/format";
import type { Txn } from "../lib/types";
import { LabelPanel } from "../components/LabelPanel";
import { SimilarOffer } from "../components/SimilarOffer";
import { Badge, EntityDot, Loading, PageHeader, Segmented } from "../components/ui";
import { api } from "../lib/api";
import { toast } from "../components/Toast";

export default function Transactions() {
  const entities = useEntities();
  const [entity, setEntity] = useState<number | null>(null);
  const [params] = useSearchParams();
  const [view, setView] = useState(params.get("view") ?? "all");
  const [search, setSearch] = useState("");
  const [start, setStart] = useState("");
  const [end, setEnd] = useState("");
  const [bank, setBank] = useState<number | null>(null);
  const [category, setCategory] = useState<number | null>(null);
  const [tag, setTag] = useState<number | null>(null);
  const tags = useApi<any[]>("tags.list");
  const [page, setPage] = useState(0);
  const [open, setOpen] = useState<number | null>(null);
  const banks = useApi<any[]>("bank_accounts.list");
  const cats = useAccounts(entity);
  const pageSize = 200;
  const list = useApi<{ rows: Txn[]; total: number; sum: number }>("txns.list", { view, entity_id: entity, search, start, end, bank_account_id: bank, account_id: category, tag_id: tag, limit: pageSize, offset: page * pageSize });
  const exportCsv = useAction<any, any>("export.transactions_csv", { success: (r) => `Exported ${r.rows} transactions` });

  const reset = () => setPage(0);
  return (
    <div className="flex h-full flex-col">
      <PageHeader title="Transactions" subtitle={`${list.data?.total ?? "…"} transactions · net ${flow(list.data?.sum ?? 0)}`}>
        <button className="btn" onClick={() => exportCsv.mutate({}, { onSuccess: (r) => api("files.reveal", { path: r.path }).catch(() => {}) })}><Download size={14} /> Export CSV</button>
      </PageHeader>
      <div className="flex flex-wrap items-center gap-2 px-8 pb-3">
        <div className="field flex !w-64 items-center gap-1.5 !py-1">
          <Search size={13} className="text-slate-400" />
          <input className="w-full bg-transparent outline-none" placeholder="Search name, category, note, $ amount" value={search} onChange={(e) => { setSearch(e.target.value); reset(); }} data-testid="txn-search" />
        </div>
        <Segmented size="sm" value={view} onChange={(v) => { setView(v); reset(); }} options={[{ value: "all", label: "All" }, { value: "inbox", label: "Unlabeled" }, { value: "labeled", label: "Labeled" }, { value: "ignored", label: "Ignored" }, { value: "flagged", label: "Needs review" }]} />
        <select className="field !w-auto !py-1" value={entity ?? ""} onChange={(e) => { setEntity(e.target.value ? Number(e.target.value) : null); setCategory(null); reset(); }}>
          <option value="">All entities</option>
          {entities.map((e) => <option key={e.id} value={e.id}>{e.short_name}</option>)}
        </select>
        <select className="field !w-auto !py-1" value={bank ?? ""} onChange={(e) => { setBank(e.target.value ? Number(e.target.value) : null); reset(); }}>
          <option value="">All accounts</option>
          {(banks.data ?? []).filter((b) => b.track_transactions && !b.hidden).map((b) => <option key={b.id} value={b.id}>{b.institution} {b.nickname || b.name} ••{b.mask}</option>)}
        </select>
        {entity && (
          <select className="field !w-auto !py-1" value={category ?? ""} onChange={(e) => { setCategory(e.target.value ? Number(e.target.value) : null); reset(); }}>
            <option value="">All categories</option>
            {cats.filter((c) => c.type === "expense" || c.type === "income").map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
          </select>
        )}
        {(tags.data ?? []).length > 0 && (
          <select className="field !w-auto !py-1" value={tag ?? ""} onChange={(e) => { setTag(e.target.value ? Number(e.target.value) : null); reset(); }} data-testid="tag-filter">
            <option value="">All tags</option>
            {(tags.data ?? []).map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
          </select>
        )}
        <input type="date" className="field !w-auto !py-1" value={start} onChange={(e) => { setStart(e.target.value); reset(); }} aria-label="From" />
        <span className="text-slate-400">–</span>
        <input type="date" className="field !w-auto !py-1" value={end} onChange={(e) => { setEnd(e.target.value); reset(); }} aria-label="To" />
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto px-8 pb-8">
        <div className="card overflow-hidden">
          {list.isLoading ? <Loading /> : (
            <table className="w-full text-[13px]">
              <thead className="sticky top-0 z-10 bg-slate-50 text-left text-[11px] font-semibold tracking-wide text-slate-500 uppercase">
                <tr>
                  <th className="px-4 py-2">Date</th>
                  <th className="px-2 py-2">Description</th>
                  <th className="px-2 py-2">Account</th>
                  <th className="px-2 py-2">Category</th>
                  <th className="px-4 py-2 text-right">Amount</th>
                </tr>
              </thead>
              <tbody>
                {(list.data?.rows ?? []).map((r) => (
                  <tr key={r.id} onClick={() => setOpen(r.id)} data-testid="txn-row" className={`cursor-pointer border-t border-slate-100 hover:bg-slate-50 ${open === r.id ? "bg-indigo-50/60" : ""}`}>
                    <td className="tabular px-4 py-2 whitespace-nowrap text-slate-500">{date(r.date, { year: true })}</td>
                    <td className="max-w-[280px] px-2 py-2">
                      <div className="flex items-center gap-1.5">
                        <EntityDot color={r.entity_color} />
                        <span className="truncate font-medium">{r.merchant_name ?? titleCase(r.name)}</span>
                        {r.pending && <Badge tone="amber">Pending</Badge>}
                        {r.match_group && <Link2 size={12} className="shrink-0 text-emerald-500" />}
                        {r.attachments > 0 && <Paperclip size={12} className="shrink-0 text-slate-400" />}
                      </div>
                      {r.note && <div className="truncate text-[11.5px] text-slate-400">{r.note}</div>}
                    </td>
                    <td className="max-w-[200px] truncate px-2 py-2 text-slate-500">{r.account_name}</td>
                    <td className="px-2 py-2">
                      {r.status === "labeled" ? (
                        <span className="flex items-center gap-1.5">
                          <span className="truncate">{r.categories ?? KIND_LABEL[r.kind ?? ""] ?? r.kind}</span>
                          {r.clients && <Badge tone="indigo">{r.clients}{r.billable ? " · billable" : ""}</Badge>}
                          {r.recurring_frequency && <Badge>{r.recurring_frequency}</Badge>}
                          {r.tags && r.tags.split(", ").map((t) => <Badge key={t} tone="indigo"># {t}</Badge>)}
                        </span>
                      ) : r.status === "ignored" ? <span className="text-slate-400">Ignored</span> : <Badge tone="amber">Unlabeled</Badge>}
                    </td>
                    <td className={`tabular px-4 py-2 text-right font-semibold ${r.amount < 0 ? "text-emerald-600" : ""}`}>{flow(r.amount)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
        {(list.data?.total ?? 0) > pageSize && (
          <div className="mt-3 flex items-center justify-center gap-2 text-[12.5px]">
            <button className="btn" disabled={page === 0} onClick={() => setPage((p) => p - 1)}>Previous</button>
            <span className="text-slate-500">Page {page + 1} of {Math.ceil((list.data?.total ?? 0) / pageSize)}</span>
            <button className="btn" disabled={(page + 1) * pageSize >= (list.data?.total ?? 0)} onClick={() => setPage((p) => p + 1)}>Next</button>
          </div>
        )}
      </div>
      {open != null && (
        <div className="fixed inset-0 z-40 flex justify-end bg-slate-900/20" onMouseDown={() => setOpen(null)}>
          <div className="pop-in h-full w-[560px] overflow-y-auto border-l border-line bg-white shadow-2xl" onMouseDown={(e) => e.stopPropagation()} data-testid="txn-drawer">
            <div className="flex justify-end px-3 pt-3"><button className="btn-ghost p-1" onClick={() => setOpen(null)} aria-label="Close"><X size={16} /></button></div>
            <SimilarOffer />
            <LabelPanel txnId={open} autoFocus={false} onDone={() => toast("Saved", "success")} />
          </div>
        </div>
      )}
    </div>
  );
}
