import { useEffect, useMemo, useState, type ReactNode } from "react";
import { ArrowLeft, Ban, CheckCircle2, Download, FileText, FolderOpen, Mail, Plus, Send, Trash2, Users, X } from "lucide-react";
import { api } from "../lib/api";
import { useAction, useApi, useEntities, useEntityMap, useToday } from "../lib/hooks";
import { date, money, parseMoney, centsToInput } from "../lib/format";
import type { Client } from "../lib/types";
import { Badge, Empty, EntityChip, Field, Loading, Modal, PageHeader, Segmented } from "../components/ui";
import { NewClientModal } from "../components/LabelPanel";
import { toast } from "../components/Toast";
const STATUS_TONE: Record<string, "slate" | "blue" | "green" | "red" | "amber"> = { draft: "slate", sent: "blue", paid: "green", void: "slate" };

export default function Invoices() {
  const [editing, setEditing] = useState<number | "new" | null>(null);
  const [filter, setFilter] = useState("all");
  const [clientsOpen, setClientsOpen] = useState(false);
  const list = useApi<any[]>("invoices.list");
  const emap = useEntityMap();
  if (editing != null) return <InvoiceEditor id={editing === "new" ? null : editing} onClose={() => setEditing(null)} onCreated={(id) => setEditing(id)} />;
  const rows = (list.data ?? []).filter((i) => filter === "all" || (filter === "overdue" ? i.overdue : i.status === filter));
  const sum = (st: string) => (list.data ?? []).filter((i) => i.status === st).reduce((s, i) => s + i.total, 0);
  return (
    <div className="pb-10">
      <PageHeader title="Invoices" subtitle="Bill clients for your work plus pass-through costs you've marked while labeling.">
        <button className="btn" onClick={() => setClientsOpen(true)}><Users size={14} /> Clients</button>
        <button className="btn-primary" onClick={() => setEditing("new")} data-testid="new-invoice"><Plus size={14} /> New invoice</button>
      </PageHeader>
      <div className="grid grid-cols-3 gap-4 px-8 pb-5">
        <div className="card p-4"><div className="label">Awaiting payment</div><div className="tabular text-[22px] font-bold">{money(sum("sent"))}</div></div>
        <div className="card p-4"><div className="label">Overdue</div><div className="tabular text-[22px] font-bold text-red-600">{money((list.data ?? []).filter((i) => i.overdue).reduce((s, i) => s + i.total, 0))}</div></div>
        <div className="card p-4"><div className="label">Paid this year</div><div className="tabular text-[22px] font-bold text-emerald-600">{money((list.data ?? []).filter((i) => i.status === "paid" && (i.paid_at ?? "").startsWith(new Date().getFullYear().toString())).reduce((s, i) => s + i.total, 0))}</div></div>
      </div>
      <div className="px-8 pb-3"><Segmented size="sm" value={filter} onChange={setFilter} options={[{ value: "all", label: "All" }, { value: "draft", label: "Drafts" }, { value: "sent", label: "Sent" }, { value: "overdue", label: "Overdue" }, { value: "paid", label: "Paid" }, { value: "void", label: "Void" }]} /></div>
      <div className="px-8">
        <div className="card overflow-hidden">
          {list.isLoading ? <Loading /> : rows.length === 0 ? <Empty icon={<FileText size={36} />} title="No invoices yet">Create one, then add your hours and any pass-through costs you've marked billable.</Empty> : (
            <table className="w-full text-[13px]">
              <thead className="bg-slate-50 text-left text-[11px] font-semibold tracking-wide text-slate-500 uppercase">
                <tr><th className="px-5 py-2">Number</th><th className="px-2 py-2">Client</th><th className="px-2 py-2">Business</th><th className="px-2 py-2">Issued</th><th className="px-2 py-2">Due</th><th className="px-2 py-2">Status</th><th className="px-5 py-2 text-right">Total</th></tr>
              </thead>
              <tbody>
                {rows.map((i) => (
                  <tr key={i.id} className="cursor-pointer border-t border-slate-100 hover:bg-slate-50" onClick={() => setEditing(i.id)} data-testid="invoice-row">
                    <td className="px-5 py-2.5 font-semibold">#{i.number}</td>
                    <td className="px-2 py-2.5">{i.client_name}</td>
                    <td className="px-2 py-2.5"><EntityChip e={emap[i.entity_id]} /></td>
                    <td className="px-2 py-2.5 text-slate-500">{date(i.issue_date, { year: true })}</td>
                    <td className="px-2 py-2.5 text-slate-500">{date(i.due_date, { year: true })}</td>
                    <td className="px-2 py-2.5">{i.overdue ? <Badge tone="red">Overdue</Badge> : <Badge tone={STATUS_TONE[i.status]}>{i.status === "paid" ? `Paid ${date(i.paid_at)}` : i.status[0].toUpperCase() + i.status.slice(1)}</Badge>}</td>
                    <td className="tabular px-5 py-2.5 text-right font-semibold">{money(i.total)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </div>
      {clientsOpen && <ClientsModal onClose={() => setClientsOpen(false)} />}
    </div>
  );
}

interface Line {
  key: string;
  kind: "service" | "passthrough";
  description: string;
  quantity: string;
  unit_price: string;
  source_line_id?: number;
  date?: string | null;
  base?: number;
  markup_pct: string;
}

let k = 0;
const key = () => `l${++k}`;

function InvoiceEditor({ id, onClose, onCreated }: { id: number | null; onClose: () => void; onCreated: (id: number) => void }) {
  const today = useToday();
  const entities = useEntities().filter((e) => e.kind !== "household");
  const existing = useApi<any>("invoices.get", { id }, { enabled: id != null });
  const inv = existing.data;
  const [entityId, setEntityId] = useState<number | null>(null);
  const [clientId, setClientId] = useState<number | null>(null);
  const [number, setNumber] = useState("");
  const [issue, setIssue] = useState(today);
  const [due, setDue] = useState("");
  const [memo, setMemo] = useState("");
  const [lines, setLines] = useState<Line[]>([{ key: key(), kind: "service", description: "", quantity: "1", unit_price: "", markup_pct: "0" }]);
  const [loaded, setLoaded] = useState(id == null);
  const [newClient, setNewClient] = useState(false);
  const [paidModal, setPaidModal] = useState(false);
  const [busy, setBusy] = useState("");

  useEffect(() => {
    if (id == null && entityId == null && entities.length) setEntityId(entities[0].id);
  }, [entities, entityId, id]);
  useEffect(() => {
    if (!inv || loaded) return;
    setEntityId(inv.entity_id);
    setClientId(inv.client_id);
    setNumber(inv.number);
    setIssue(inv.issue_date);
    setDue(inv.due_date);
    setMemo(inv.memo ?? "");
    setLines(inv.lines.map((l: any) => ({ key: key(), kind: l.kind, description: l.description, quantity: String(l.quantity), unit_price: centsToInput(l.unit_price), source_line_id: l.source_line_id ?? undefined, date: l.date, base: l.unit_price, markup_pct: String(l.markup_pct ?? 0) })));
    setLoaded(true);
  }, [inv, loaded]);

  const clients = useApi<Client[]>("clients.list", { entity_id: entityId }, { enabled: entityId != null });
  const client = (clients.data ?? []).find((c) => c.id === clientId);
  const unbilled = useApi<any[]>("clients.unbilled", { client_id: clientId }, { enabled: clientId != null });
  const elsewhere = useApi<any[]>("clients.billed_elsewhere", { client_id: clientId }, { enabled: clientId != null });
  const [elsewhereOpen, setElsewhereOpen] = useState(false);
  const ent = useEntityMap()[entityId ?? -1];
  const locked = inv && (inv.status === "paid" || inv.status === "void");

  const lineAmount = (l: Line) => l.kind === "service" ? Math.round((Number(l.quantity) || 0) * (parseMoney(l.unit_price) ?? 0)) : Math.round((l.base ?? 0) * (1 + (Number(l.markup_pct) || 0) / 100));
  const services = lines.filter((l) => l.kind === "service");
  const pass = lines.filter((l) => l.kind === "passthrough");
  const total = lines.reduce((s, l) => s + lineAmount(l), 0);
  const included = new Set(pass.map((l) => l.source_line_id));
  const available = (unbilled.data ?? []).filter((u) => !included.has(u.line_id));
  const marked = elsewhere.data ?? [];
  const missing = [
    ent && !ent.address && `${ent.short_name}'s mailing address (Settings → Businesses)`,
    ent && ent.payment_instructions && /_{3,}/.test(ent.payment_instructions) && `the routing and account numbers in ${ent.short_name}'s payment instructions (Settings → Businesses)`,
    client && !client.email && `${client.name}'s billing email (Clients)`,
    client && !client.address && `${client.name}'s address (Clients)`,
  ].filter(Boolean) as string[];

  const payload = () => ({
    id: inv?.id, entity_id: entityId, client_id: clientId, number: number || undefined, issue_date: issue, due_date: due || undefined, memo,
    lines: lines.filter((l) => l.kind === "passthrough" || l.description.trim() || parseMoney(l.unit_price)).map((l) =>
      l.kind === "service" ? { kind: "service", description: l.description, quantity: Number(l.quantity) || 0, unit_price: parseMoney(l.unit_price) ?? 0 } : { kind: "passthrough", source_line_id: l.source_line_id, description: l.description, markup_pct: Number(l.markup_pct) || 0 }),
  });

  const save = async (quiet = false): Promise<any | null> => {
    if (!clientId) { toast("Pick a client", "error"); return null; }
    try {
      const r = await api<any>("invoices.save", payload());
      if (!quiet) toast(`Invoice #${r.number} saved`, "success");
      if (!inv) onCreated(r.id);
      existing.refetch();
      return r;
    } catch (e: any) {
      toast(e.message, "error");
      return null;
    }
  };

  const makePdf = async () => {
    setBusy("pdf");
    try {
      const saved = locked ? inv : await save(true);
      if (!saved) return;
      const full = await api<any>("invoices.get", { id: saved.id });
      const { invoicePdfBase64 } = await import("../pdf/InvoicePdf");
      const b64 = await invoicePdfBase64(full);
      const r = await api<any>("invoices.save_pdf", { id: saved.id, data_base64: b64 });
      toast("PDF saved", "success");
      existing.refetch();
      return r.path as string;
    } catch (e: any) {
      toast(e.message, "error");
    } finally {
      setBusy("");
    }
  };

  const status = useAction<any, any>("invoices.set_status", { success: (r) => `Invoice #${r.number} is ${r.status}` });
  const del = useAction("invoices.delete", { success: "Invoice deleted" });

  if (id != null && !loaded) return <Loading />;
  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center gap-3 border-b border-line bg-white px-8 pt-6 pb-4">
        <button className="btn-ghost p-1.5" onClick={onClose} aria-label="Back"><ArrowLeft size={16} /></button>
        <h1 className="text-[20px] font-bold tracking-tight">{inv ? `Invoice #${inv.number}` : "New invoice"}</h1>
        {inv && (inv.overdue ? <Badge tone="red">Overdue</Badge> : <Badge tone={STATUS_TONE[inv.status]}>{inv.status}</Badge>)}
        <div className="ml-auto flex items-center gap-2">
          {inv?.status === "draft" && <button className="btn-danger" onClick={() => del.mutate({ id: inv.id }, { onSuccess: onClose })}><Trash2 size={13} /> Delete</button>}
          {inv && inv.status !== "void" && inv.status !== "paid" && <button className="btn" onClick={() => status.mutate({ id: inv.id, status: "void" })} data-testid="void-invoice"><Ban size={13} /> Void</button>}
          {!locked && <button className="btn" onClick={() => save()} data-testid="save-invoice">Save draft</button>}
          <button className="btn" onClick={makePdf} disabled={!!busy || !clientId} data-testid="make-pdf"><Download size={14} /> {busy === "pdf" ? "Making PDF…" : "Save PDF"}</button>
          {inv?.pdf_path && <button className="btn" onClick={() => api("files.open", { path: inv.pdf_path })} data-testid="open-pdf"><FolderOpen size={14} /> Open PDF</button>}
          {inv?.pdf_path && inv.status !== "void" && <button className="btn" onClick={() => api("invoices.email", { id: inv.id }).then(() => toast("Draft opened in Mail", "success")).catch((e) => toast(e.message, "error"))}><Mail size={14} /> Email draft</button>}
          {inv?.status === "draft" && <button className="btn-primary" onClick={async () => { const s = await save(true); if (s) status.mutate({ id: s.id, status: "sent", date: today }); }} data-testid="mark-sent"><Send size={14} /> Mark as sent</button>}
          {inv?.status === "sent" && <button className="btn-primary" onClick={() => setPaidModal(true)} data-testid="mark-paid"><CheckCircle2 size={14} /> Mark paid</button>}
        </div>
      </div>
      <div className="flex min-h-0 flex-1">
        <div className="w-[560px] shrink-0 overflow-y-auto border-r border-line bg-white px-8 py-6">
          {inv?.payment && <div className="mb-4 rounded-xl bg-emerald-50 px-3.5 py-2.5 text-[12.5px] text-emerald-800">Paid by the deposit on {date(inv.payment.date, { year: true })}. Unlabel that deposit to reopen this invoice.</div>}
          {inv?.status === "sent" && !inv.payment && <div className="mb-4 rounded-xl bg-sky-50 px-3.5 py-2.5 text-[12.5px] text-sky-800">When the ACH lands, label the deposit as <b>Invoice paid</b> in the inbox to close this out and record the income.</div>}
          <fieldset disabled={!!locked} className="flex flex-col gap-4">
            <div className="grid grid-cols-2 gap-3">
              <Field label="From">
                <select className="field" value={entityId ?? ""} onChange={(e) => { setEntityId(Number(e.target.value)); setClientId(null); setLines((ls) => ls.filter((l) => l.kind === "service")); }} disabled={!!inv} data-testid="invoice-entity">
                  {entities.map((e) => <option key={e.id} value={e.id}>{e.name}</option>)}
                </select>
              </Field>
              <Field label="Client">
                <div className="flex gap-1">
                  <select className="field" value={clientId ?? ""} onChange={(e) => { setClientId(e.target.value ? Number(e.target.value) : null); setLines((ls) => ls.filter((l) => l.kind === "service")); }} data-testid="invoice-client">
                    <option value="">Pick a client…</option>
                    {(clients.data ?? []).filter((c) => c.active).map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
                  </select>
                  <button type="button" className="btn !px-2" onClick={() => setNewClient(true)} aria-label="New client"><Plus size={14} /></button>
                </div>
              </Field>
              <Field label="Invoice number"><input className="field" value={number} placeholder={ent ? `${ent.invoice_prefix}${ent.next_invoice_number}` : ""} onChange={(e) => setNumber(e.target.value)} /></Field>
              <div className="grid grid-cols-2 gap-2">
                <Field label="Issued"><input type="date" className="field" value={issue} onChange={(e) => setIssue(e.target.value)} /></Field>
                <Field label="Due"><input type="date" className="field" value={due} placeholder="auto" onChange={(e) => setDue(e.target.value)} /></Field>
              </div>
            </div>

            <div>
              <span className="label">Services</span>
              <div className="flex flex-col gap-1.5">
                {services.map((l) => (
                  <div key={l.key} className="flex gap-1.5">
                    <input className="field flex-1" placeholder="Description" value={l.description} onChange={(e) => setLines((ls) => ls.map((x) => (x.key === l.key ? { ...x, description: e.target.value } : x)))} data-testid="line-desc" />
                    <input className="field !w-16 text-right" value={l.quantity} onChange={(e) => setLines((ls) => ls.map((x) => (x.key === l.key ? { ...x, quantity: e.target.value } : x)))} aria-label="Quantity" data-testid="line-qty" />
                    <input className="field !w-24 text-right" placeholder="Rate" value={l.unit_price} onChange={(e) => setLines((ls) => ls.map((x) => (x.key === l.key ? { ...x, unit_price: e.target.value } : x)))} aria-label="Rate" data-testid="line-rate" />
                    <span className="tabular w-24 self-center text-right font-medium">{money(lineAmount(l))}</span>
                    <button type="button" className="btn-ghost p-1" onClick={() => setLines((ls) => ls.filter((x) => x.key !== l.key))} aria-label="Remove line"><X size={13} /></button>
                  </div>
                ))}
                <button type="button" className="btn-ghost self-start text-[12.5px]" onClick={() => setLines((ls) => [...ls, { key: key(), kind: "service", description: "", quantity: "1", unit_price: "", markup_pct: "0" }])} data-testid="add-line"><Plus size={13} /> Add line</button>
              </div>
            </div>

            <div>
              <span className="label">Pass-through costs</span>
              {pass.map((l) => (
                <div key={l.key} className="flex items-center gap-1.5 py-1">
                  <span className="w-14 text-[12px] text-slate-400">{date(l.date)}</span>
                  <input className="field flex-1 !py-1" value={l.description} onChange={(e) => setLines((ls) => ls.map((x) => (x.key === l.key ? { ...x, description: e.target.value } : x)))} />
                  <div className="flex items-center gap-0.5"><span className="text-[11px] text-slate-400">+</span><input className="field !w-12 !px-1 !py-1 text-right text-[12px]" value={l.markup_pct} onChange={(e) => setLines((ls) => ls.map((x) => (x.key === l.key ? { ...x, markup_pct: e.target.value } : x)))} aria-label="Markup percent" /><span className="text-[11px] text-slate-400">%</span></div>
                  <span className="tabular w-24 text-right font-medium">{money(lineAmount(l))}</span>
                  <button type="button" className="btn-ghost p-1" onClick={() => setLines((ls) => ls.filter((x) => x.key !== l.key))} aria-label="Remove cost"><X size={13} /></button>
                </div>
              ))}
              {clientId == null ? <div className="text-[12.5px] text-slate-400">Pick a client to see their unbilled costs.</div> : available.length === 0 ? (
                <div className="text-[12.5px] text-slate-400">{pass.length ? "All unbilled costs for this client are on the invoice." : "No unbilled pass-through costs for this client. Mark expenses as \"Bill as pass-through\" while labeling."}</div>
              ) : (
                <div className="mt-1 rounded-xl border border-dashed border-indigo-200 bg-indigo-50/40 p-2">
                  <div className="mb-1 flex items-center justify-between px-1 text-[11.5px] font-semibold text-indigo-800">
                    <span>{available.length} unbilled · {money(available.reduce((s, u) => s + u.amount, 0))}</span>
                    <button type="button" className="hover:underline" onClick={() => setLines((ls) => [...ls, ...available.map((u) => ({ key: key(), kind: "passthrough" as const, description: u.memo ?? u.account_name, quantity: "1", unit_price: centsToInput(u.amount), base: u.amount, source_line_id: u.line_id, date: u.date, markup_pct: "0" }))])} data-testid="add-all-passthrough">Add all</button>
                  </div>
                  {available.map((u) => (
                    <button type="button" key={u.line_id} className="flex w-full items-center gap-2 rounded-lg px-1 py-1 text-left text-[12.5px] hover:bg-white" data-testid="unbilled-item"
                      onClick={() => setLines((ls) => [...ls, { key: key(), kind: "passthrough", description: u.memo ?? u.account_name, quantity: "1", unit_price: centsToInput(u.amount), base: u.amount, source_line_id: u.line_id, date: u.date, markup_pct: "0" }])}>
                      <Plus size={12} className="text-indigo-500" />
                      <span className="w-14 text-slate-400">{date(u.date)}</span>
                      <span className="flex-1 truncate">{u.memo ?? u.bank_name} <span className="text-slate-400">· {u.account_name}</span></span>
                      <span className="tabular font-medium">{money(u.amount)}</span>
                    </button>
                  ))}
                </div>
              )}
              {clientId != null && (available.length > 0 || marked.length > 0) && (
                <button type="button" className="btn-ghost mt-1 text-[12px] text-slate-500" onClick={() => setElsewhereOpen(true)} data-testid="billed-elsewhere">
                  Already billed outside Ledger{marked.length ? ` · ${marked.length} marked (${money(marked.reduce((s, u) => s + u.amount, 0))})` : "…"}
                </button>
              )}
            </div>

            <Field label="Note on invoice"><textarea className="field" rows={2} value={memo} onChange={(e) => setMemo(e.target.value)} placeholder="Thanks for the great month!" /></Field>
            <div className="flex items-center justify-between rounded-xl bg-slate-50 px-4 py-3">
              <span className="text-[13px] font-semibold text-slate-600">Total</span>
              <span className="tabular text-[20px] font-bold" data-testid="invoice-total">{money(total)}</span>
            </div>
            {ent && !ent.payment_instructions && <div className="text-[12px] text-amber-700">Add ACH payment instructions for {ent.short_name} in Settings → Businesses so they print on the invoice.</div>}
            {missing.length > 0 && (
              <div className="rounded-xl bg-amber-50 px-3.5 py-2.5 text-[12px] text-amber-800" data-testid="invoice-missing">
                <div className="font-semibold">Before sending, add:</div>
                <ul className="mt-0.5 list-disc pl-4">{missing.map((m) => <li key={m}>{m}</li>)}</ul>
              </div>
            )}
          </fieldset>
        </div>
        <div className="min-w-0 flex-1 overflow-y-auto bg-slate-100 p-8">
          <Preview ent={ent} client={client} number={number || (inv?.number ?? (ent ? `${ent.invoice_prefix}${ent.next_invoice_number}` : ""))} issue={issue} due={due || inv?.due_date} lines={lines} lineAmount={lineAmount} total={total} memo={memo} />
        </div>
      </div>
      {entityId != null && <NewClientModal open={newClient} onClose={() => setNewClient(false)} entityId={entityId} onCreated={(c) => setClientId(c.id)} />}
      {paidModal && inv && <PaidModal inv={inv} onClose={() => setPaidModal(false)} />}
      {elsewhereOpen && client && <BilledElsewhereModal client={client} available={available} marked={marked} onClose={() => setElsewhereOpen(false)} />}
    </div>
  );
}

function BilledElsewhereModal({ client, available, marked, onClose }: { client: Client; available: any[]; marked: any[]; onClose: () => void }) {
  const [through, setThrough] = useState("");
  const [note, setNote] = useState("QuickBooks");
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const set = useAction("clients.set_billed_elsewhere");
  const chosen = available.filter((u) => picked.has(u.line_id));
  const toggle = (id: number) => setPicked((p) => { const n = new Set(p); if (n.has(id)) n.delete(id); else n.add(id); return n; });
  const row = (u: any, right: ReactNode) => (
    <div key={u.line_id} className="flex items-center gap-2 px-1 py-1 text-[12.5px]">
      {right}
      <span className="w-24 shrink-0 whitespace-nowrap text-slate-400">{date(u.date, { year: true })}</span>
      <span className="flex-1 truncate">{u.memo ?? u.bank_name} <span className="text-slate-400">· {u.account_name}</span></span>
      <span className="tabular font-medium">{money(u.amount)}</span>
    </div>
  );
  return (
    <Modal open onClose={onClose} title={`Already billed to ${client.name}`} width={620}
      footer={<><button className="btn" onClick={onClose}>Done</button>
        <button className="btn-primary" disabled={!chosen.length || set.isPending} data-testid="confirm-billed-elsewhere"
          onClick={() => set.mutate({ line_ids: chosen.map((u) => u.line_id), note }, { onSuccess: () => { toast(`${chosen.length} marked as billed (${note})`, "success"); setPicked(new Set()); } })}>
          Mark {chosen.length || ""} as already billed{chosen.length ? ` · ${money(chosen.reduce((s, u) => s + u.amount, 0))}` : ""}
        </button></>}>
      <p className="mb-3 text-[12.5px] text-slate-600">For costs the client already paid on an invoice sent from QuickBooks (or anywhere else). They leave the unbilled list and stay in the books as expenses. The reimbursement itself is recorded when you label that payment.</p>
      <div className="mb-2 grid grid-cols-2 gap-3">
        <Field label="Select everything on or before">
          <input type="date" className="field" value={through} data-testid="billed-through"
            onChange={(e) => { setThrough(e.target.value); setPicked(new Set(available.filter((u) => e.target.value && u.date <= e.target.value).map((u) => u.line_id))); }} />
        </Field>
        <Field label="Billed on"><input className="field" value={note} onChange={(e) => setNote(e.target.value)} placeholder="QuickBooks invoice 1027" /></Field>
      </div>
      {available.length === 0 ? <div className="px-1 py-2 text-[12.5px] text-slate-400">No unbilled costs left.</div> : (
        <div className="max-h-64 overflow-y-auto rounded-xl border border-slate-200 p-1">
          {available.map((u) => row(u, <input type="checkbox" checked={picked.has(u.line_id)} onChange={() => toggle(u.line_id)} aria-label={`Already billed ${u.date}`} />))}
        </div>
      )}
      {marked.length > 0 && (
        <div className="mt-4">
          <div className="mb-1 flex items-center justify-between">
            <span className="label !mb-0">Marked as billed elsewhere</span>
            <button className="btn-ghost text-[12px]" onClick={() => set.mutate({ line_ids: marked.map((u) => u.line_id), note: null })}>Undo all</button>
          </div>
          <div className="max-h-48 overflow-y-auto rounded-xl bg-slate-50 p-1">
            {marked.map((u) => row(u, <button className="btn-ghost !px-1.5 !py-0.5 text-[11.5px]" onClick={() => set.mutate({ line_ids: [u.line_id], note: null })}>Undo</button>))}
          </div>
          <div className="mt-1 px-1 text-[11.5px] text-slate-400">{[...new Set(marked.map((u) => u.billed_elsewhere))].join(", ")}</div>
        </div>
      )}
    </Modal>
  );
}

function Preview({ ent, client, number, issue, due, lines, lineAmount, total, memo }: any) {
  const services = lines.filter((l: Line) => l.kind === "service" && (l.description || l.unit_price));
  const pass = lines.filter((l: Line) => l.kind === "passthrough");
  if (!ent) return null;
  return (
    <div className="mx-auto max-w-[640px] overflow-hidden rounded-md bg-white text-[12px] shadow-xl" data-testid="invoice-preview">
      <div className="h-1.5" style={{ background: ent.color }} />
      <div className="p-10">
        <div className="flex justify-between">
          <div>
            <div className="text-[19px] font-bold">{ent.legal_name || ent.name}</div>
            <div className="whitespace-pre-line text-slate-500">{ent.address}</div>
            <div className="text-slate-500">{ent.email}</div>
          </div>
          <div className="text-right">
            <div className="text-[22px] font-bold tracking-[0.15em]" style={{ color: ent.color }}>INVOICE</div>
            <div className="font-semibold">#{number}</div>
          </div>
        </div>
        <div className="mt-8 flex justify-between">
          <div>
            <div className="text-[9.5px] font-bold tracking-wider text-slate-400">BILL TO</div>
            <div className="font-semibold">{client?.name ?? "—"}</div>
            <div className="whitespace-pre-line text-slate-500">{client?.address}</div>
            <div className="text-slate-500">{client?.email}</div>
          </div>
          <div className="flex gap-6">
            <div><div className="text-[9.5px] font-bold tracking-wider text-slate-400">ISSUED</div>{date(issue, { year: true })}</div>
            <div><div className="text-[9.5px] font-bold tracking-wider text-slate-400">DUE</div>{due ? date(due, { year: true }) : `Net ${client?.terms_days ?? 15}`}</div>
          </div>
        </div>
        {services.length > 0 && (
          <table className="mt-8 w-full">
            <thead><tr className="border-b border-slate-200 text-[9.5px] tracking-wider text-slate-400"><th className="py-1.5 text-left">DESCRIPTION</th><th className="pl-4 text-right">QTY</th><th className="pl-4 text-right">RATE</th><th className="pl-4 text-right">AMOUNT</th></tr></thead>
            <tbody>{services.map((l: Line) => <tr key={l.key} className="border-b border-slate-100"><td className="py-1.5">{l.description}</td><td className="pl-4 text-right">{l.quantity}</td><td className="pl-4 text-right whitespace-nowrap">{money(parseMoney(l.unit_price) ?? 0)}</td><td className="pl-4 text-right whitespace-nowrap">{money(lineAmount(l))}</td></tr>)}</tbody>
          </table>
        )}
        {pass.length > 0 && (
          <>
            <div className="mt-5 font-semibold">Pass-through costs</div>
            <table className="w-full"><tbody>{pass.map((l: Line) => <tr key={l.key} className="border-b border-slate-100"><td className="w-16 py-1.5 text-slate-500">{date(l.date)}</td><td>{l.description}</td><td className="text-right">{money(lineAmount(l))}</td></tr>)}</tbody></table>
          </>
        )}
        <div className="mt-5 ml-auto flex w-56 justify-between rounded px-3 py-2 font-bold" style={{ background: `${ent.color}14` }}><span>Total due</span><span>{money(total)}</span></div>
        {memo && <p className="mt-5 text-slate-600">{memo}</p>}
        {ent.payment_instructions && <div className="mt-6 rounded border border-slate-200 p-3 whitespace-pre-line"><div className="mb-1 text-[9.5px] font-bold tracking-wider text-slate-400">HOW TO PAY</div>{ent.payment_instructions}</div>}
      </div>
    </div>
  );
}

function PaidModal({ inv, onClose }: { inv: any; onClose: () => void }) {
  const today = useToday();
  const [d, setD] = useState(today);
  const status = useAction("invoices.set_status", { success: "Marked paid" });
  return (
    <Modal open onClose={onClose} title={`Mark #${inv.number} paid`} width={480}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn-primary" data-testid="confirm-paid" onClick={() => status.mutate({ id: inv.id, status: "paid", date: d }, { onSuccess: onClose })}>Mark paid</button></>}>
      <p className="mb-3 text-[13px] text-slate-600">Best practice: label the ACH deposit as <b>Invoice paid</b> in the inbox. That closes the invoice <i>and</i> records the income in one step. Use this only for payments that never hit a linked account (a check deposited elsewhere, for example).</p>
      <Field label="Paid on"><input type="date" className="field" value={d} onChange={(e) => setD(e.target.value)} /></Field>
    </Modal>
  );
}

function ClientsModal({ onClose }: { onClose: () => void }) {
  const list = useApi<Client[]>("clients.list");
  const emap = useEntityMap();
  const entities = useEntities().filter((e) => e.kind !== "household");
  const [edit, setEdit] = useState<Partial<Client> | null>(null);
  const save = useAction("clients.save", { success: "Client saved" });
  const grouped = useMemo(() => entities.map((e) => ({ e, cs: (list.data ?? []).filter((c) => c.entity_id === e.id) })), [list.data, entities]);
  return (
    <Modal open onClose={onClose} title="Clients" width={720}>
      {edit ? (
        <div className="grid grid-cols-2 gap-3">
          {!edit.id && <Field label="Business"><select className="field" value={edit.entity_id} onChange={(e) => setEdit({ ...edit, entity_id: Number(e.target.value) })}>{entities.map((e) => <option key={e.id} value={e.id}>{e.short_name}</option>)}</select></Field>}
          <Field label="Name"><input className="field" value={edit.name ?? ""} onChange={(e) => setEdit({ ...edit, name: e.target.value })} /></Field>
          <Field label="Contact"><input className="field" value={edit.contact_name ?? ""} onChange={(e) => setEdit({ ...edit, contact_name: e.target.value })} /></Field>
          <Field label="Email"><input className="field" value={edit.email ?? ""} onChange={(e) => setEdit({ ...edit, email: e.target.value })} /></Field>
          <Field label="Terms (days)"><input className="field" value={edit.terms_days ?? 15} onChange={(e) => setEdit({ ...edit, terms_days: Number(e.target.value) || 0 })} /></Field>
          <div className="col-span-2"><Field label="Address"><textarea className="field" rows={2} value={edit.address ?? ""} onChange={(e) => setEdit({ ...edit, address: e.target.value })} /></Field></div>
          <div className="col-span-2 flex justify-end gap-2"><button className="btn" onClick={() => setEdit(null)}>Back</button><button className="btn-primary" onClick={() => save.mutate(edit as any, { onSuccess: () => setEdit(null) })}>Save</button></div>
        </div>
      ) : (
        <>
          {grouped.map(({ e, cs }) => (
            <div key={e.id} className="mb-3">
              <div className="mb-1"><EntityChip e={emap[e.id]} /></div>
              {cs.length === 0 && <div className="px-1 text-[12.5px] text-slate-400">No clients</div>}
              {cs.map((c) => (
                <button key={c.id} className="flex w-full items-center gap-3 rounded-lg px-2 py-1.5 text-left text-[13px] hover:bg-slate-50" onClick={() => setEdit(c)}>
                  <span className="flex-1 font-medium">{c.name}</span>
                  <span className="text-slate-400">{c.email}</span>
                  {c.unbilled_count > 0 && <Badge tone="indigo">{c.unbilled_count} unbilled · {money(c.unbilled_total)}</Badge>}
                </button>
              ))}
            </div>
          ))}
          <button className="btn" onClick={() => setEdit({ entity_id: entities[0]?.id, terms_days: 15 })}><Plus size={13} /> Add client</button>
        </>
      )}
    </Modal>
  );
}
