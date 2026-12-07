import { useState } from "react";
import { Lock, Plus, Trash2, Unlock, X } from "lucide-react";
import { useAccounts, useAction, useApi, useEntities, useToday } from "../lib/hooks";
import { date, money, parseMoney, centsToInput } from "../lib/format";
import type { Entity, LedgerAccount } from "../lib/types";
import { Badge, EntityDot, Field, Loading, Modal, PageHeader, Segmented, Empty } from "../components/ui";
import { CategoryPicker } from "../components/CategoryPicker";

type Tab = "journal" | "payroll" | "opening" | "chart" | "vendors" | "periods";

export default function Books() {
  const entities = useEntities();
  const [eid, setEid] = useState<number | null>(null);
  const ent = entities.find((e) => e.id === eid) ?? entities.find((e) => e.kind === "s_corp") ?? entities[0];
  const [tab, setTab] = useState<Tab>("journal");
  if (!ent) return <Loading />;
  const tabs: { value: Tab; label: string }[] = [
    { value: "journal", label: "Journal entries" },
    ...(ent.kind === "s_corp" ? [{ value: "payroll" as Tab, label: "Payroll (Gusto)" }] : []),
    { value: "opening", label: "Opening balances" },
    { value: "chart", label: "Chart of accounts" },
    { value: "vendors", label: "Vendors" },
    { value: "periods", label: "Books start & lock" },
  ];
  return (
    <div className="pb-10">
      <PageHeader title="Books" subtitle="The accounting underneath: manual entries from your accountant, payroll runs, and the chart of accounts." />
      <div className="flex items-center gap-3 px-8 pb-4">
        <div className="flex gap-1">
          {entities.map((e) => (
            <button key={e.id} onClick={() => { setEid(e.id); if (tab === "payroll" && e.kind !== "s_corp") setTab("journal"); }}
              className={`flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-[12.5px] font-medium ${ent.id === e.id ? "bg-slate-900 text-white" : "text-slate-600 hover:bg-slate-100"}`} data-testid={`books-entity-${e.slug}`}>
              <EntityDot color={e.color} size={7} /> {e.short_name}
            </button>
          ))}
        </div>
        <div className="ml-auto"><Segmented size="sm" value={tab} onChange={setTab} options={tabs} /></div>
      </div>
      <div className="px-8">
        {tab === "journal" && <Journal ent={ent} />}
        {tab === "payroll" && <Payroll ent={ent} />}
        {tab === "opening" && <Opening ent={ent} />}
        {tab === "chart" && <Chart ent={ent} />}
        {tab === "vendors" && <Vendors />}
        {tab === "periods" && <Periods ent={ent} />}
      </div>
    </div>
  );
}

function Journal({ ent }: { ent: Entity }) {
  const list = useApi<any[]>("entries.list_manual", { entity_id: ent.id });
  const [edit, setEdit] = useState<any | null>(null);
  const del = useAction("entries.delete", { success: "Entry deleted" });
  return (
    <div className="card overflow-hidden">
      <div className="flex items-center justify-between border-b border-line px-5 py-3">
        <div className="text-[12.5px] text-slate-500">Adjusting entries (depreciation, corrections, reclassifications) your accountant gives you. Debits must equal credits.</div>
        <button className="btn-primary" onClick={() => setEdit({ date: "", memo: "", lines: [{ account_id: null, debit: "", credit: "" }, { account_id: null, debit: "", credit: "" }] })} data-testid="new-entry"><Plus size={14} /> New entry</button>
      </div>
      {!list.data ? <Loading /> : list.data.length === 0 ? <Empty title="No manual entries" /> : list.data.map((e) => (
        <div key={e.id} className="border-b border-slate-100 px-5 py-3">
          <div className="flex items-center gap-3">
            <span className="w-24 text-[12.5px] text-slate-500">{date(e.date, { year: true })}</span>
            <span className="flex-1 text-[13px] font-medium">{e.memo || "Journal entry"}</span>
            <Badge tone={e.source === "opening" ? "indigo" : e.source === "payroll" ? "blue" : "slate"}>{e.source}</Badge>
            {e.source === "manual" && <button className="btn-ghost text-[12px]" onClick={() => setEdit({ ...e, lines: e.lines.map((l: any) => ({ account_id: l.account_id, debit: l.amount > 0 ? centsToInput(l.amount) : "", credit: l.amount < 0 ? centsToInput(-l.amount) : "", memo: l.memo })) })}>Edit</button>}
            <button className="btn-ghost p-1 text-slate-400" onClick={() => del.mutate({ id: e.id })} aria-label="Delete entry"><Trash2 size={13} /></button>
          </div>
          <table className="mt-1 ml-24 w-[calc(100%-6rem)] text-[12px] text-slate-600">
            <tbody>{e.lines.map((l: any) => <tr key={l.id}><td className="py-0.5">{l.account_number} {l.account_name}</td><td className="tabular w-28 text-right">{l.amount > 0 ? money(l.amount) : ""}</td><td className="tabular w-28 text-right">{l.amount < 0 ? money(-l.amount) : ""}</td></tr>)}</tbody>
          </table>
        </div>
      ))}
      {edit && <EntryModal ent={ent} entry={edit} onClose={() => setEdit(null)} />}
    </div>
  );
}

function EntryModal({ ent, entry, onClose }: { ent: Entity; entry: any; onClose: () => void }) {
  const today = useToday();
  const accounts = useAccounts(ent.id);
  const [d, setD] = useState({ ...entry, date: entry.date || today });
  const save = useAction("entries.save", { success: "Entry saved" });
  const dr = d.lines.reduce((s: number, l: any) => s + (parseMoney(l.debit) ?? 0), 0);
  const cr = d.lines.reduce((s: number, l: any) => s + (parseMoney(l.credit) ?? 0), 0);
  const setLine = (i: number, p: any) => setD({ ...d, lines: d.lines.map((l: any, j: number) => (j === i ? { ...l, ...p } : l)) });
  return (
    <Modal open onClose={onClose} title={entry.id ? "Edit journal entry" : `New journal entry · ${ent.short_name}`} width={720}
      footer={<><span className={`tabular mr-auto self-center text-[12.5px] font-medium ${dr === cr && dr > 0 ? "text-emerald-600" : "text-amber-600"}`}>Debits {money(dr)} · Credits {money(cr)}</span><button className="btn" onClick={onClose}>Cancel</button><button className="btn-primary" data-testid="entry-save" onClick={() => save.mutate({ id: entry.id, entity_id: ent.id, date: d.date, memo: d.memo, lines: d.lines.filter((l: any) => l.account_id).map((l: any) => ({ account_id: l.account_id, debit: parseMoney(l.debit) ?? 0, credit: parseMoney(l.credit) ?? 0, memo: l.memo })) }, { onSuccess: onClose })}>Save entry</button></>}>
      <div className="mb-3 grid grid-cols-3 gap-3">
        <Field label="Date"><input type="date" className="field" value={d.date} onChange={(e) => setD({ ...d, date: e.target.value })} /></Field>
        <div className="col-span-2"><Field label="Memo"><input className="field" value={d.memo ?? ""} onChange={(e) => setD({ ...d, memo: e.target.value })} placeholder="AJE #1 – 2026 depreciation" data-testid="entry-memo" /></Field></div>
      </div>
      <div className="flex flex-col gap-1.5">
        <div className="flex gap-2 text-[11px] font-semibold tracking-wide text-slate-400 uppercase"><span className="flex-1">Account</span><span className="w-28 text-right">Debit</span><span className="w-28 text-right">Credit</span><span className="w-7" /></div>
        {d.lines.map((l: any, i: number) => (
          <div key={i} className="flex gap-2">
            <div className="flex-1"><CategoryPicker accounts={accounts} value={l.account_id} onChange={(id) => setLine(i, { account_id: id })} placeholder="Account" testId={`entry-account-${i}`} /></div>
            <input className="field !w-28 text-right" value={l.debit} onChange={(e) => setLine(i, { debit: e.target.value, credit: e.target.value ? "" : l.credit })} data-testid={`entry-debit-${i}`} />
            <input className="field !w-28 text-right" value={l.credit} onChange={(e) => setLine(i, { credit: e.target.value, debit: e.target.value ? "" : l.debit })} data-testid={`entry-credit-${i}`} />
            <button className="btn-ghost p-1" onClick={() => setD({ ...d, lines: d.lines.filter((_: any, j: number) => j !== i) })} aria-label="Remove line"><X size={13} /></button>
          </div>
        ))}
        <button className="btn-ghost self-start text-[12.5px]" onClick={() => setD({ ...d, lines: [...d.lines, { account_id: null, debit: "", credit: "" }] })}><Plus size={13} /> Add line</button>
      </div>
    </Modal>
  );
}

function Payroll({ ent }: { ent: Entity }) {
  const today = useToday();
  const list = useApi<any[]>("entries.list_manual", { entity_id: ent.id });
  const [f, setF] = useState({ date: today, gross: "", taxes: "", officer: true, memo: "Gusto payroll" });
  const save = useAction("entries.payroll", { success: "Pay run recorded" });
  const runs = (list.data ?? []).filter((e) => e.source === "payroll");
  return (
    <div className="grid grid-cols-12 gap-5">
      <div className="card col-span-5 p-5">
        <div className="mb-1 text-[14px] font-semibold">Record a Gusto pay run</div>
        <p className="mb-4 text-[12.5px] text-slate-500">Copy two numbers from Gusto's payroll summary. Then label Gusto's bank debits as <b>Payroll</b> in the inbox; they clear against this run so nothing is counted twice.</p>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Pay date"><input type="date" className="field" value={f.date} onChange={(e) => setF({ ...f, date: e.target.value })} /></Field>
          <Field label="Gross wages"><input className="field tabular" value={f.gross} onChange={(e) => setF({ ...f, gross: e.target.value })} placeholder="4,000.00" data-testid="payroll-gross" /></Field>
          <Field label="Employer taxes" hint="Employer's share of FICA, FUTA, FL reemployment"><input className="field tabular" value={f.taxes} onChange={(e) => setF({ ...f, taxes: e.target.value })} placeholder="306.00" data-testid="payroll-taxes" /></Field>
          <Field label="Memo"><input className="field" value={f.memo} onChange={(e) => setF({ ...f, memo: e.target.value })} /></Field>
          <label className="col-span-2 flex items-center gap-2 text-[13px]"><input type="checkbox" checked={f.officer} onChange={(e) => setF({ ...f, officer: e.target.checked })} /> Officer (owner) wages, reported separately on the 1120-S</label>
        </div>
        <div className="mt-3 rounded-lg bg-slate-50 px-3 py-2 text-[12.5px] text-slate-600">Gusto will debit about <b className="tabular">{money((parseMoney(f.gross) ?? 0) + (parseMoney(f.taxes) ?? 0))}</b> in total (net pay + all taxes).</div>
        <button className="btn-primary mt-4" onClick={() => save.mutate({ entity_id: ent.id, date: f.date, gross_wages: parseMoney(f.gross), employer_taxes: parseMoney(f.taxes) ?? 0, officer: f.officer, memo: f.memo }, { onSuccess: () => setF({ ...f, gross: "", taxes: "" }) })} data-testid="payroll-save">Record pay run</button>
      </div>
      <div className="card col-span-7 overflow-hidden">
        <div className="border-b border-line px-5 py-3 text-[13px] font-semibold">Pay runs</div>
        {runs.length === 0 ? <Empty title="No pay runs recorded" /> : runs.map((r) => {
          const gross = r.lines.filter((l: any) => l.amount > 0 && l.account_name !== "Payroll Taxes").reduce((s: number, l: any) => s + l.amount, 0);
          const tax = r.lines.filter((l: any) => l.account_name === "Payroll Taxes").reduce((s: number, l: any) => s + l.amount, 0);
          return (
            <div key={r.id} className="flex items-center gap-3 border-b border-slate-100 px-5 py-2.5 text-[13px]">
              <span className="w-28 text-slate-500">{date(r.date, { year: true })}</span>
              <span className="flex-1">{r.memo}</span>
              <span className="tabular text-slate-500">wages {money(gross)} · taxes {money(tax)}</span>
            </div>
          );
        })}
      </div>
    </div>
  );
}

function Opening({ ent }: { ent: Entity }) {
  const sug = useApi<any>("entries.opening_suggest", { entity_id: ent.id });
  const check = useApi<any[]>("reports.bank_check");
  const set = useAction("entries.opening_set", { success: "Opening balances set" });
  const rows = (check.data ?? []).filter((c) => c.entity_short === ent.short_name);
  return (
    <div className="card p-6">
      <div className="mb-1 text-[14px] font-semibold">Opening balances on {date(ent.books_start, { year: true })}</div>
      <p className="mb-4 max-w-3xl text-[12.5px] text-slate-500">
        Ledger works backward from each account's balance today and every transaction since the books start, so once everything is labeled your books match the bank to the penny. For a clean year-end handoff, your accountant can add other opening items (equipment, loans, retained earnings) as a journal entry.
      </p>
      {!sug.data ? <Loading /> : (
        <table className="mb-4 w-full max-w-2xl text-[13px]">
          <tbody>{sug.data.accounts.map((a: any) => <tr key={a.bank_account_id} className="border-b border-slate-100"><td className="py-1.5">{a.name}</td><td className="tabular text-right font-medium">{money(a.opening)}</td></tr>)}</tbody>
        </table>
      )}
      <button className="btn-primary" onClick={() => set.mutate({ entity_id: ent.id })} data-testid="set-opening">Set opening balances</button>
      {rows.length > 0 && (
        <div className="mt-6">
          <div className="label">Books vs bank today</div>
          <table className="w-full max-w-3xl text-[12.5px]">
            <thead><tr className="text-left text-[11px] text-slate-400"><th className="py-1">Account</th><th className="text-right">Bank</th><th className="text-right">Books</th><th className="text-right">Unlabeled</th><th className="text-right">Difference</th></tr></thead>
            <tbody>{rows.map((r) => <tr key={r.bank_account_id} className="border-t border-slate-100"><td className="py-1.5">{r.name}</td><td className="tabular text-right">{money(r.bank_balance)}</td><td className="tabular text-right">{money(r.books_balance)}</td><td className="tabular text-right text-slate-500">{r.unlabeled_count} · {money(r.unlabeled_effect)}</td><td className={`tabular text-right font-semibold ${r.has_opening ? (r.difference === 0 ? "text-emerald-600" : r.settling ? "text-slate-400" : "text-red-600") : "text-slate-300"}`} title={r.settling ? "Recent transactions are still posting at the bank; this clears on its own." : ""}>{r.has_opening ? (r.settling ? `${money(r.difference)} settling` : money(r.difference)) : "set opening first"}</td></tr>)}</tbody>
          </table>
        </div>
      )}
    </div>
  );
}

function Chart({ ent }: { ent: Entity }) {
  const accounts = useAccounts(ent.id);
  const [edit, setEdit] = useState<Partial<LedgerAccount> | null>(null);
  const save = useAction("ledger_accounts.save", { success: "Account saved" });
  const types = ["asset", "liability", "equity", "income", "expense"] as const;
  return (
    <div className="card overflow-hidden">
      <div className="flex items-center justify-between border-b border-line px-5 py-3">
        <div className="text-[12.5px] text-slate-500">Each account maps to a tax-form line so the trial balance drops straight onto the return.</div>
        <button className="btn-primary" onClick={() => setEdit({ entity_id: ent.id, type: "expense", name: "", group_name: "" })} data-testid="add-account"><Plus size={14} /> Add category</button>
      </div>
      {types.map((t) => (
        <div key={t}>
          <div className="bg-slate-50 px-5 py-1.5 text-[11px] font-semibold tracking-wide text-slate-500 uppercase">{t}</div>
          {accounts.filter((a) => a.type === t).map((a) => (
            <button key={a.id} onClick={() => setEdit(a)} className={`flex w-full items-center gap-3 border-t border-slate-100 px-5 py-1.5 text-left text-[13px] hover:bg-slate-50 ${a.active ? "" : "opacity-40"}`}>
              <span className="tabular w-12 text-slate-400">{a.number}</span>
              <span className="flex-1 font-medium">{a.name}</span>
              <span className="w-40 truncate text-[12px] text-slate-400">{a.group_name}</span>
              <span className="w-72 truncate text-right text-[11.5px] text-slate-500">{a.tax_line}</span>
            </button>
          ))}
        </div>
      ))}
      {edit && (
        <Modal open onClose={() => setEdit(null)} title={edit.id ? `Edit ${edit.name}` : "Add category"} footer={<><button className="btn" onClick={() => setEdit(null)}>Cancel</button><button className="btn-primary" data-testid="account-save" onClick={() => save.mutate(edit as any, { onSuccess: () => setEdit(null) })}>Save</button></>}>
          <div className="grid grid-cols-2 gap-3">
            <div className="col-span-2"><Field label="Name"><input className="field" autoFocus value={edit.name ?? ""} onChange={(e) => setEdit({ ...edit, name: e.target.value })} data-testid="account-name" /></Field></div>
            {!edit.id && <Field label="Type"><select className="field" value={edit.type} onChange={(e) => setEdit({ ...edit, type: e.target.value as any })}>{types.map((t) => <option key={t}>{t}</option>)}</select></Field>}
            <Field label="Number"><input className="field" value={edit.number ?? ""} placeholder="auto" onChange={(e) => setEdit({ ...edit, number: e.target.value })} /></Field>
            <Field label="Group (for pie charts)"><input className="field" value={edit.group_name ?? ""} onChange={(e) => setEdit({ ...edit, group_name: e.target.value })} /></Field>
            <Field label="Tax line"><input className="field" value={edit.tax_line ?? ""} onChange={(e) => setEdit({ ...edit, tax_line: e.target.value })} /></Field>
            {edit.id && <label className="col-span-2 flex items-center gap-2 text-[13px]"><input type="checkbox" checked={edit.active} onChange={(e) => setEdit({ ...edit, active: e.target.checked })} /> Active (uncheck to archive)</label>}
          </div>
        </Modal>
      )}
    </div>
  );
}

function Vendors() {
  const list = useApi<any[]>("vendors.list");
  const save = useAction("vendors.save", { success: "Vendor saved" });
  const [edit, setEdit] = useState<any | null>(null);
  return (
    <div className="card overflow-hidden">
      <div className="border-b border-line px-5 py-3 text-[12.5px] text-slate-500">Vendors come from the "Vendor" field while labeling. Mark contractors you pay by bank transfer or check as 1099 vendors and keep their W-9 details here.</div>
      {(list.data ?? []).length === 0 ? <Empty title="No vendors yet" /> : (list.data ?? []).map((v) => (
        <button key={v.id} onClick={() => setEdit(v)} className="flex w-full items-center gap-3 border-b border-slate-100 px-5 py-2 text-left text-[13px] hover:bg-slate-50">
          <span className="flex-1 font-medium">{v.name}</span>
          {v.is_1099 && <Badge tone="amber">1099</Badge>}
          {v.w9_on_file && <Badge tone="green">W-9</Badge>}
          <span className="w-32 text-right text-slate-400">{v.tin ? `TIN ••${String(v.tin).slice(-4)}` : ""}</span>
        </button>
      ))}
      {edit && (
        <Modal open onClose={() => setEdit(null)} title={edit.name} footer={<><button className="btn" onClick={() => setEdit(null)}>Cancel</button><button className="btn-primary" onClick={() => save.mutate(edit, { onSuccess: () => setEdit(null) })}>Save</button></>}>
          <div className="grid grid-cols-2 gap-3">
            <label className="flex items-center gap-2 text-[13px]"><input type="checkbox" checked={edit.is_1099} onChange={(e) => setEdit({ ...edit, is_1099: e.target.checked })} /> 1099 contractor</label>
            <label className="flex items-center gap-2 text-[13px]"><input type="checkbox" checked={edit.w9_on_file} onChange={(e) => setEdit({ ...edit, w9_on_file: e.target.checked })} /> W-9 on file</label>
            <Field label="TIN / SSN"><input className="field" value={edit.tin ?? ""} onChange={(e) => setEdit({ ...edit, tin: e.target.value })} /></Field>
            <Field label="Email"><input className="field" value={edit.email ?? ""} onChange={(e) => setEdit({ ...edit, email: e.target.value })} /></Field>
            <div className="col-span-2"><Field label="Address"><textarea className="field" rows={2} value={edit.address ?? ""} onChange={(e) => setEdit({ ...edit, address: e.target.value })} /></Field></div>
          </div>
        </Modal>
      )}
    </div>
  );
}

function Periods({ ent }: { ent: Entity }) {
  const [start, setStart] = useState(ent.books_start);
  const [lock, setLock] = useState(ent.locked_through ?? "");
  const update = useAction("entities.update", { success: "Saved" });
  return (
    <div className="grid max-w-4xl grid-cols-2 gap-5">
      <div className="card p-5">
        <div className="mb-1 text-[14px] font-semibold">Books start</div>
        <p className="mb-3 text-[12.5px] text-slate-500">Transactions before this date stay out of the inbox and reports. Switching from other bookkeeping software? Set this to the first day after the last period it covers.</p>
        <div className="flex gap-2"><input type="date" className="field !w-auto" value={start} onChange={(e) => setStart(e.target.value)} data-testid="books-start" /><button className="btn" onClick={() => update.mutate({ id: ent.id, books_start: start })}>Save</button></div>
      </div>
      <div className="card p-5">
        <div className="mb-1 flex items-center gap-2 text-[14px] font-semibold">{ent.locked_through ? <Lock size={14} /> : <Unlock size={14} />} Lock period</div>
        <p className="mb-3 text-[12.5px] text-slate-500">After you send your accountant a year's package, lock it so nothing in that year can change by accident.</p>
        <div className="flex gap-2">
          <input type="date" className="field !w-auto" value={lock} onChange={(e) => setLock(e.target.value)} data-testid="lock-date" />
          <button className="btn" onClick={() => update.mutate({ id: ent.id, locked_through: lock || null })} data-testid="lock-save">{lock ? "Lock through date" : "Unlock"}</button>
        </div>
        {ent.locked_through && <div className="mt-2 text-[12px] text-slate-500">Locked through {date(ent.locked_through, { year: true })}.</div>}
      </div>
    </div>
  );
}
