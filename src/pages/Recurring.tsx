import { useState } from "react";
import { Pencil, Plus, Sparkles, Trash2, X } from "lucide-react";
import { api } from "../lib/api";
import { useAccounts, useAction, useApi, useEntities, useEntityMap } from "../lib/hooks";
import { date, flow, FREQ_LABEL, money, parseMoney, centsToInput } from "../lib/format";
import { Badge, EntityChip, Field, Loading, Modal, PageHeader, Empty, Segmented } from "../components/ui";
import { CategoryPicker } from "../components/CategoryPicker";
import { toast } from "../components/Toast";
import { useQueryClient } from "@tanstack/react-query";

const KIND_BADGE: Record<string, { label: string; tone: "slate" | "green" | "blue" | "indigo" }> = {
  expense: { label: "Bill", tone: "slate" },
  income: { label: "Income", tone: "green" },
  transfer: { label: "Transfer", tone: "blue" },
  asset: { label: "Saving", tone: "indigo" },
  owner: { label: "Owner", tone: "indigo" },
  payroll: { label: "Payroll", tone: "slate" },
};

const needsCategory = (kind: string) => ["expense", "income", "asset"].includes(kind);

export default function Recurring() {
  const list = useApi<any[]>("recurring.list");
  const cands = useApi<any[]>("recurring.candidates");
  const entities = useEntities();
  const emap = useEntityMap();
  const [edit, setEdit] = useState<any | null>(null);
  const [adding, setAdding] = useState<any | null>(null);
  const [series, setSeries] = useState<number | null>(null);
  const [showEnded, setShowEnded] = useState(false);
  const dismiss = useAction("recurring.dismiss");
  const save = useAction("recurring.save", { success: "Marked as ended" });
  if (!list.data) return <Loading />;
  const active = list.data.filter((r) => r.active);
  const ended = list.data.filter((r) => !r.active);

  const row = (r: any) => (
    <tr key={r.id} className={`border-t border-slate-100 ${r.active ? "" : "opacity-50"}`} data-testid="recurring-row">
      <td className="px-5 py-2.5">
        <div className="font-medium">{r.name}</div>
        {r.paid_from && <div className="text-[11.5px] text-slate-400">{r.paid_from}</div>}
      </td>
      <td className="px-2 py-2.5"><Badge tone={KIND_BADGE[r.kind]?.tone ?? "slate"}>{KIND_BADGE[r.kind]?.label ?? r.kind}</Badge></td>
      <td className="px-2 py-2.5 text-slate-600">{FREQ_LABEL[r.frequency]}</td>
      <td className="px-2 py-2.5 text-slate-500">{r.account_name ?? (needsCategory(r.kind) ? <span className="text-amber-600">No category yet</span> : "—")}</td>
      <td className="px-2 py-2.5 text-slate-500">{r.last_date ? date(r.last_date, { year: true }) : "—"}</td>
      <td className="px-2 py-2.5">
        {r.status === "stopped" ? (
          <span className="flex items-center gap-1.5"><Badge>Seems to have stopped</Badge><button className="text-[11.5px] text-indigo-600 hover:underline" onClick={() => save.mutate({ ...r, active: false })}>Ended</button></span>
        ) : r.next_due ? (
          r.status === "late" ? <Badge tone="amber">Late · {date(r.next_due)}</Badge> : r.status === "due_soon" ? <Badge tone="blue">{date(r.next_due)}</Badge> : <span className="text-slate-500">{date(r.next_due)}</span>
        ) : "—"}
      </td>
      <td className="tabular px-2 py-2.5 text-right font-semibold">
        {money(r.amount)}
        {r.pattern?.type === "price_change" && <div className="text-[11px] font-medium text-amber-600" data-testid="price-change">{r.pattern.to > r.pattern.from ? "↑" : "↓"} from {money(r.pattern.from)} since {date(r.pattern.since)}</div>}
        {r.pattern?.type === "varies" && <div className="text-[11px] font-medium text-slate-400">varies {money(r.pattern.min)}–{money(r.pattern.max)}</div>}
      </td>
      <td className="px-3 text-right whitespace-nowrap">
        {r.unlabeled > 0 && r.active && <button className="btn !py-0.5 text-[12px]" onClick={() => setSeries(r.id)} data-testid="label-series">Label {r.unlabeled}</button>}
        <button className="btn-ghost p-1" onClick={() => setEdit({ ...r, expected_amount: r.expected_amount != null ? centsToInput(r.expected_amount) : "" })} aria-label="Edit"><Pencil size={13} /></button>
      </td>
    </tr>
  );

  return (
    <div className="pb-10">
      <PageHeader title="Recurring" subtitle="Bills, subscriptions, paychecks, and regular transfers, with when each last hit and when it's next expected. Totals live on the Spending page.">
        <button className="btn-primary" onClick={() => setEdit({ entity_id: entities[0]?.id, name: "", frequency: "monthly", kind: "expense", expected_amount: "" })} data-testid="add-recurring"><Plus size={14} /> Add recurring</button>
      </PageHeader>

      {(cands.data ?? []).length > 0 && (
        <div className="mx-8 mb-5 rounded-2xl border border-indigo-100 bg-indigo-50/50 p-4">
          <div className="mb-2 flex items-center gap-2 text-[13px] font-semibold text-indigo-900"><Sparkles size={15} /> Looks recurring. Add them?</div>
          <div className="flex flex-col gap-1.5">
            {(cands.data ?? []).slice(0, 8).map((c) => (
              <div key={c.key} className="flex items-center gap-3 rounded-xl bg-white px-3 py-2 text-[13px]" data-testid="recurring-candidate">
                <EntityChip e={emap[c.entity_id]} />
                <span className="flex-1 truncate font-medium">{c.name} <span className="font-normal text-slate-400">· {c.account_name}</span></span>
                <span className="text-slate-500">{FREQ_LABEL[c.frequency]} · {c.count}× · last {date(c.last_date)}</span>
                <span className="tabular w-24 text-right font-semibold">{flow(c.money_in ? -c.amount : c.amount)}</span>
                <button className="btn !py-1 text-[12px]" onClick={() => setAdding(c)} data-testid="candidate-add"><Plus size={12} /> Add</button>
                <button className="btn-ghost p-1" onClick={() => dismiss.mutate({ key: c.key })} aria-label="Dismiss"><X size={13} /></button>
              </div>
            ))}
          </div>
        </div>
      )}

      <div className="flex flex-col gap-5 px-8">
        {active.length === 0 && <div className="card"><Empty title="No recurring items yet">When labeling, pick "New recurring…", or add one of the suggestions above.</Empty></div>}
        {entities.map((e) => {
          const rs = active.filter((r) => r.entity_id === e.id);
          if (!rs.length) return null;
          return (
            <div key={e.id} className="card overflow-hidden" data-testid={`recurring-group-${e.slug}`}>
              <div className="flex items-center gap-2 border-b border-line px-5 py-2.5"><EntityChip e={e} short={false} /><span className="text-[12px] text-slate-400">{rs.length} items</span></div>
              <table className="w-full text-[13px]">
                <thead className="bg-slate-50 text-left text-[11px] font-semibold tracking-wide text-slate-500 uppercase">
                  <tr><th className="px-5 py-2">Name</th><th className="px-2">Type</th><th className="px-2">How often</th><th className="px-2">Category</th><th className="px-2">Last</th><th className="px-2">Next expected</th><th className="px-2 text-right">Last amount</th><th /></tr>
                </thead>
                <tbody>{rs.map(row)}</tbody>
              </table>
            </div>
          );
        })}
        {ended.length > 0 && (
          <div>
            <button className="btn-ghost text-[12.5px]" onClick={() => setShowEnded((s) => !s)}>{showEnded ? "Hide" : "Show"} {ended.length} ended</button>
            {showEnded && <div className="card mt-2 overflow-hidden"><table className="w-full text-[13px]"><tbody>{ended.map(row)}</tbody></table></div>}
          </div>
        )}
      </div>
      {edit && <RecurringModal r={edit} onClose={() => setEdit(null)} />}
      {adding && <AddCandidateModal c={adding} onClose={() => setAdding(null)} onAdded={(id) => { setAdding(null); setSeries(id); }} />}
      {series != null && <SeriesModal id={series} onClose={() => setSeries(null)} />}
    </div>
  );
}

function AddCandidateModal({ c, onClose, onAdded }: { c: any; onClose: () => void; onAdded: (id: number) => void }) {
  const [name, setName] = useState(c.name);
  const [freq, setFreq] = useState(c.frequency);
  const [kind, setKind] = useState<string>(c.money_in ? "income" : "expense");
  const [account, setAccount] = useState<number | null>(null);
  const accounts = useAccounts(c.entity_id);
  const qc = useQueryClient();
  const add = async () => {
    if (needsCategory(kind) && !account) return toast("Pick a category so these charges can be labeled", "error");
    try {
      const r = await api<any>("recurring.accept", { name, frequency: freq, kind, account_id: account, bank_account_id: c.bank_account_id, mkey: c.mkey, amount: c.amount });
      qc.invalidateQueries();
      onAdded(r.id);
    } catch (e: any) {
      toast(e.message, "error");
    }
  };
  return (
    <Modal open onClose={onClose} title="Add recurring" width={520}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn-primary" onClick={add} data-testid="candidate-save">Add</button></>}>
      <div className="mb-3 text-[12.5px] text-slate-500">{c.count} charges from {c.account_name}, last {date(c.last_date, { year: true })}.</div>
      <div className="grid grid-cols-2 gap-3">
        <div className="col-span-2"><Field label="Name"><input className="field" value={name} onChange={(e) => setName(e.target.value)} data-testid="candidate-name" /></Field></div>
        <Field label="How often"><select className="field" value={freq} onChange={(e) => setFreq(e.target.value)}>{Object.entries(FREQ_LABEL).map(([k, l]) => <option key={k} value={k}>{l}</option>)}</select></Field>
        <Field label="Type">
          <Segmented size="sm" value={kind} onChange={(k) => { setKind(k); setAccount(null); }} options={c.money_in ? [{ value: "income", label: "Income" }, { value: "transfer", label: "Transfer" }] : [{ value: "expense", label: "Bill" }, { value: "transfer", label: "Transfer" }, { value: "asset", label: "Saving" }]} />
        </Field>
        {needsCategory(kind) && <div className="col-span-2"><Field label="Category"><CategoryPicker accounts={accounts.filter((a) => (kind === "asset" ? a.type === "asset" && ["investment", "fixed_asset", "business_contributions"].includes(a.role ?? "") : a.type === kind))} value={account} onChange={setAccount} testId="candidate-category" /></Field></div>}
      </div>
    </Modal>
  );
}

/** Reviewed one-click labeling of a series' unlabeled charges. */
export function SeriesModal({ id, onClose }: { id: number; onClose: () => void }) {
  const list = useApi<any[]>("recurring.list");
  const r = (list.data ?? []).find((x) => x.id === id);
  const rows = useApi<any[]>("recurring.unlabeled", { id });
  const accounts = useAccounts(r?.entity_id);
  const [unchecked, setUnchecked] = useState<Set<number>>(new Set());
  const [busy, setBusy] = useState(false);
  const save = useAction("recurring.save", { silent: true });
  const qc = useQueryClient();
  if (!r || !rows.data) return null;
  const missingCategory = needsCategory(r.kind) && !r.account_id;
  const chosen = rows.data.filter((x) => !unchecked.has(x.id)).map((x) => x.id);
  const apply = async () => {
    setBusy(true);
    try {
      const res = await api<any>("recurring.label_series", { id, txn_ids: chosen });
      toast(`Labeled ${res.labeled}${res.errors?.length ? ` · ${res.errors.length} skipped` : ""}`, res.errors?.length ? "info" : "success");
      qc.invalidateQueries();
      onClose();
    } catch (e: any) {
      toast(e.message, "error");
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal open onClose={onClose} title={`Label ${r.name}`} width={620}
      footer={<><span className="mr-auto self-center text-[12px] text-slate-500">{chosen.length} selected</span><button className="btn" onClick={onClose}>Not now</button><button className="btn-primary" disabled={busy || missingCategory || chosen.length === 0} onClick={apply} data-testid="series-apply">Label {chosen.length}</button></>}>
      <div className="mb-3 flex flex-wrap items-center gap-2 text-[12.5px]">
        <Badge tone={KIND_BADGE[r.kind]?.tone ?? "slate"}>{KIND_BADGE[r.kind]?.label ?? r.kind}</Badge>
        {r.account_name && <Badge tone="indigo">{r.account_name}</Badge>}
        <span className="text-slate-500">{r.paid_from}</span>
      </div>
      {missingCategory && (
        <div className="mb-3 rounded-xl bg-amber-50 p-3">
          <div className="mb-1.5 text-[12.5px] font-medium text-amber-900">Pick the category for this recurring item. Future charges will suggest it too.</div>
          <CategoryPicker accounts={accounts.filter((a) => a.type === (r.kind === "asset" ? "asset" : r.kind))} value={null} testId="series-category"
            onChange={(acct) => save.mutate({ ...r, account_id: acct, expected_amount: r.expected_amount })} />
        </div>
      )}
      {rows.data.length === 0 ? <Empty title="Nothing left to label" /> : (
        <div className="max-h-[400px] overflow-y-auto rounded-xl border border-line">
          {rows.data.map((x) => (
            <label key={x.id} className="flex cursor-pointer items-center gap-3 border-b border-slate-100 px-3 py-2 text-[13px] last:border-0" data-testid="series-row">
              <input type="checkbox" checked={!unchecked.has(x.id)} onChange={(e) => { const n = new Set(unchecked); if (e.target.checked) n.delete(x.id); else n.add(x.id); setUnchecked(n); }} />
              <span className="w-28 text-slate-500">{date(x.date, { year: true })}</span>
              <span className="min-w-0 flex-1 truncate">{x.name}</span>
              {x.match && <span className="text-[11.5px] text-emerald-600">↔ {date(x.match.date)}</span>}
              <span className={`tabular w-24 text-right font-semibold ${x.amount < 0 ? "text-emerald-600" : ""}`}>{flow(x.amount)}</span>
            </label>
          ))}
        </div>
      )}
    </Modal>
  );
}

function RecurringModal({ r, onClose }: { r: any; onClose: () => void }) {
  const entities = useEntities();
  const [v, setV] = useState(r);
  const accounts = useAccounts(v.entity_id);
  const save = useAction("recurring.save", { success: "Saved" });
  const del = useAction("recurring.delete", { success: "Deleted" });
  return (
    <Modal open onClose={onClose} title={r.id ? "Edit recurring" : "Add recurring"}
      footer={<>
        {r.id && <button className="btn-danger mr-auto" onClick={() => del.mutate({ id: r.id }, { onSuccess: onClose })}><Trash2 size={13} /> Delete</button>}
        <button className="btn" onClick={onClose}>Cancel</button>
        <button className="btn-primary" data-testid="recurring-save" onClick={() => save.mutate({ ...v, expected_amount: parseMoney(String(v.expected_amount)) }, { onSuccess: onClose })}>Save</button>
      </>}>
      <div className="grid grid-cols-2 gap-3">
        <div className="col-span-2"><Field label="Name"><input className="field" autoFocus value={v.name} onChange={(e) => setV({ ...v, name: e.target.value })} data-testid="recurring-name-input" /></Field></div>
        {!r.id && (
          <Field label="Entity">
            <select className="field" value={v.entity_id} onChange={(e) => setV({ ...v, entity_id: Number(e.target.value), account_id: null })}>
              {entities.map((e) => <option key={e.id} value={e.id}>{e.short_name}</option>)}
            </select>
          </Field>
        )}
        <Field label="How often">
          <select className="field" value={v.frequency} onChange={(e) => setV({ ...v, frequency: e.target.value })}>
            {Object.entries(FREQ_LABEL).map(([k, l]) => <option key={k} value={k}>{l}</option>)}
          </select>
        </Field>
        <Field label="Type">
          <select className="field" value={v.kind} onChange={(e) => setV({ ...v, kind: e.target.value, account_id: null })}>
            <option value="expense">Bill / expense</option><option value="income">Income</option><option value="transfer">Transfer</option><option value="asset">Saving / investing</option>
          </select>
        </Field>
        <Field label="Expected amount"><input className="field tabular" value={v.expected_amount} onChange={(e) => setV({ ...v, expected_amount: e.target.value })} /></Field>
        {needsCategory(v.kind) && <div className="col-span-2"><Field label="Category" hint="Charges in this series suggest this category."><CategoryPicker accounts={accounts.filter((a) => a.type === (v.kind === "asset" ? "asset" : v.kind))} value={v.account_id ?? null} onChange={(id) => setV({ ...v, account_id: id })} testId="recurring-category" /></Field></div>}
        {r.id && <label className="col-span-2 flex items-center gap-2 text-[13px]"><input type="checkbox" checked={v.active} onChange={(e) => setV({ ...v, active: e.target.checked })} /> Still active</label>}
      </div>
    </Modal>
  );
}
