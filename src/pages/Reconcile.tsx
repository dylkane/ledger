import { useState } from "react";
import { ArrowLeft, CheckCircle2, CheckSquare, RotateCcw } from "lucide-react";
import { Link } from "react-router-dom";
import { useAction, useApi, useEntityMap, useToday } from "../lib/hooks";
import { date, money, parseMoney } from "../lib/format";
import { Badge, EntityChip, Empty, Field, Loading, Modal, PageHeader } from "../components/ui";

export default function Reconcile() {
  const [open, setOpen] = useState<number | null>(null);
  const [start, setStart] = useState<any | null>(null);
  const accounts = useApi<any[]>("recon.accounts");
  const emap = useEntityMap();
  if (open != null) return <Session id={open} onClose={() => setOpen(null)} />;
  return (
    <div className="pb-10">
      <PageHeader title="Reconcile" subtitle="Once a month, check your books against each statement's ending balance. It proves nothing is missing or doubled." />
      <div className="px-8">
        <div className="card overflow-hidden">
          {!accounts.data ? <Loading /> : accounts.data.length === 0 ? <Empty title="No bank accounts in the books yet" /> : accounts.data.map((a) => (
            <div key={a.account_id} className="flex items-center gap-4 border-b border-slate-100 px-5 py-3 text-[13px]" data-testid="recon-account">
              <EntityChip e={emap[a.entity_id]} />
              <span className="flex-1 font-medium">{a.name}</span>
              <span className="text-slate-500">{a.last_reconciled ? `Reconciled through ${date(a.last_reconciled, { year: true })}` : "Never reconciled"}</span>
              <span className="tabular w-32 text-right">{money(a.book_balance)}</span>
              {a.open_id ? <button className="btn-primary" onClick={() => setOpen(a.open_id)}>Continue</button> : <button className="btn" onClick={() => setStart(a)} data-testid="recon-start">Reconcile</button>}
            </div>
          ))}
        </div>
      </div>
      {start && <StartModal acct={start} onClose={() => setStart(null)} onStarted={(id) => { setStart(null); setOpen(id); }} />}
    </div>
  );
}

function StartModal({ acct, onClose, onStarted }: { acct: any; onClose: () => void; onStarted: (id: number) => void }) {
  const today = useToday();
  const lastMonthEnd = (() => { const d = new Date(today); d.setDate(0); return d.toISOString().slice(0, 10); })();
  const [d, setD] = useState(lastMonthEnd);
  const [bal, setBal] = useState("");
  const startRec = useAction<any, any>("recon.start");
  return (
    <Modal open onClose={onClose} title={`Reconcile ${acct.name}`} width={480}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn-primary" data-testid="recon-begin" onClick={() => startRec.mutate({ account_id: acct.account_id, statement_date: d, statement_balance: parseMoney(bal) ?? 0 }, { onSuccess: (r) => onStarted(r.id) })}>Start</button></>}>
      <p className="mb-3 text-[12.5px] text-slate-500">Grab the statement from {acct.type === "liability" ? "your card issuer" : "your bank"} and enter its closing date and {acct.type === "liability" ? "new balance (what you owed)" : "ending balance"}.</p>
      <div className="grid grid-cols-2 gap-3">
        <Field label="Statement ending date"><input type="date" className="field" value={d} onChange={(e) => setD(e.target.value)} data-testid="recon-date" /></Field>
        <Field label="Ending balance"><input className="field tabular" value={bal} onChange={(e) => setBal(e.target.value)} placeholder="0.00" data-testid="recon-balance" /></Field>
      </div>
    </Modal>
  );
}

function Session({ id, onClose }: { id: number; onClose: () => void }) {
  const r = useApi<any>("recon.detail", { id });
  const toggle = useAction("recon.toggle", { silent: false });
  const finish = useAction("recon.finish", { success: "Reconciled. Nice work." });
  const discard = useAction("recon.discard");
  const reopen = useAction("recon.reopen");
  if (!r.data) return <Loading />;
  const d = r.data;
  const done = d.status === "done";
  const allIds = d.lines.map((l: any) => l.line_id);
  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center gap-3 border-b border-line bg-white px-8 pt-6 pb-4">
        <button className="btn-ghost p-1.5" onClick={onClose} aria-label="Back"><ArrowLeft size={16} /></button>
        <div>
          <h1 className="text-[19px] font-bold">{d.account_name}</h1>
          <div className="text-[12.5px] text-slate-500">Statement ending {date(d.statement_date, { year: true })}</div>
        </div>
        <div className="ml-auto flex items-center gap-6">
          <Num label="Statement" v={d.statement_balance} />
          <Num label="Cleared" v={d.cleared_balance} />
          <Num label="Difference" v={d.difference} tone={d.difference === 0 ? "good" : "bad"} testId="recon-diff" />
          {done ? (
            <button className="btn" onClick={() => reopen.mutate({ id })}><RotateCcw size={13} /> Reopen</button>
          ) : (
            <>
              <button className="btn" onClick={() => discard.mutate({ id }, { onSuccess: onClose })}>Discard</button>
              <button className="btn-primary" disabled={d.difference !== 0} onClick={() => finish.mutate({ id })} data-testid="recon-finish"><CheckCircle2 size={14} /> Finish</button>
            </>
          )}
        </div>
      </div>
      {d.unlabeled_count > 0 && <Link to="/inbox" className="mx-8 mt-4 rounded-xl bg-amber-50 px-4 py-2.5 text-[12.5px] text-amber-800">{d.unlabeled_count} transactions on this account through {date(d.statement_date)} are still unlabeled. Label them first; unlabeled transactions aren't in the books, so they can't be checked off.</Link>}
      {done && <div className="mx-8 mt-4 flex items-center gap-2 rounded-xl bg-emerald-50 px-4 py-2.5 text-[12.5px] text-emerald-800"><CheckSquare size={14} /> Reconciled {date(d.completed_at, { year: true })}</div>}
      <div className="min-h-0 flex-1 overflow-y-auto px-8 py-4">
        <div className="card overflow-hidden">
          <div className="flex items-center gap-3 border-b border-line bg-slate-50 px-5 py-2 text-[12px]">
            <span className="text-slate-500">Beginning cleared balance {money(d.beginning_balance)}</span>
            {!done && <><button className="btn-ghost ml-auto text-[12px]" onClick={() => toggle.mutate({ id, line_ids: allIds, cleared: true })} data-testid="recon-all">Check all</button><button className="btn-ghost text-[12px]" onClick={() => toggle.mutate({ id, line_ids: allIds, cleared: false })}>Uncheck all</button></>}
          </div>
          {d.lines.length === 0 ? <Empty title="No uncleared transactions through this date" /> : d.lines.map((l: any) => (
            <label key={l.line_id} className={`flex cursor-pointer items-center gap-3 border-b border-slate-100 px-5 py-2 text-[13px] ${l.cleared ? "bg-emerald-50/40" : ""}`} data-testid="recon-line">
              <input type="checkbox" disabled={done} checked={l.cleared} onChange={(e) => toggle.mutate({ id, line_ids: [l.line_id], cleared: e.target.checked })} />
              <span className="w-24 text-slate-500">{date(l.date, { year: true })}</span>
              <span className="flex-1 truncate">{l.payee}</span>
              <Badge>{l.kind}</Badge>
              <span className={`tabular w-28 text-right font-semibold ${l.amount > 0 && !d.is_card ? "text-emerald-600" : ""}`}>{money(l.amount)}</span>
            </label>
          ))}
        </div>
      </div>
    </div>
  );
}

function Num({ label, v, tone, testId }: { label: string; v: number; tone?: "good" | "bad"; testId?: string }) {
  return (
    <div className="text-right">
      <div className="text-[10.5px] font-semibold tracking-wide text-slate-400 uppercase">{label}</div>
      <div data-testid={testId} className={`tabular text-[16px] font-bold ${tone === "good" ? "text-emerald-600" : tone === "bad" ? "text-red-600" : ""}`}>{money(v)}</div>
    </div>
  );
}
