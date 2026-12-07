import { useState, type ReactNode } from "react";
import { AlertTriangle, CheckCircle2, FolderOpen, Package } from "lucide-react";
import { api } from "../lib/api";
import { useApi, useEntities, useToday } from "../lib/hooks";
import { date, money } from "../lib/format";
import { Badge, EntityDot, Loading, Modal, PageHeader, Segmented } from "../components/ui";
import { toast } from "../components/Toast";
type Tab = "pnl" | "bs" | "tb" | "gl" | "equity" | "1099" | "payroll" | "tax";

export default function Reports() {
  const today = useToday();
  const entities = useEntities();
  const [entityId, setEntityId] = useState<number | null>(null);
  const ent = entities.find((e) => e.id === entityId) ?? entities.find((e) => e.kind !== "household") ?? entities[0];
  const [tab, setTab] = useState<Tab>("pnl");
  const [year, setYear] = useState(Number(today.slice(0, 4)));
  const [monthly, setMonthly] = useState(false);
  const [compare, setCompare] = useState(false);
  const [pkg, setPkg] = useState(false);
  if (!ent) return <Loading />;
  const start = `${year}-01-01`;
  const end = `${year}-12-31` > today && year === Number(today.slice(0, 4)) ? today : `${year}-12-31`;
  const tabs: { value: Tab; label: string }[] = [
    { value: "pnl", label: "Profit & Loss" },
    { value: "bs", label: "Balance Sheet" },
    { value: "tb", label: "Trial Balance" },
    { value: "gl", label: "General Ledger" },
    ...(ent.kind !== "household" ? [{ value: "equity" as Tab, label: "Owner equity" }, { value: "1099" as Tab, label: "1099s" }] : []),
    ...(ent.kind === "s_corp" ? [{ value: "payroll" as Tab, label: "Payroll" }] : []),
    { value: "tax", label: "Tax summary" },
  ];
  return (
    <div className="pb-10">
      <PageHeader title="Reports" subtitle="Cash-basis books in the formats every accountant expects.">
        <select className="field !w-auto" value={year} onChange={(e) => setYear(Number(e.target.value))} data-testid="report-year">
          {[0, 1, 2, 3].map((i) => <option key={i} value={Number(today.slice(0, 4)) - i}>{Number(today.slice(0, 4)) - i}</option>)}
        </select>
        {ent.kind !== "household" && <button className="btn-primary" onClick={() => setPkg(true)} data-testid="accountant-package"><Package size={14} /> Accountant package</button>}
      </PageHeader>
      <div className="flex flex-wrap items-center gap-3 px-8 pb-4">
        <div className="flex gap-1">
          {entities.map((e) => (
            <button key={e.id} onClick={() => { setEntityId(e.id); if (!["pnl", "bs", "tb", "gl", "tax"].includes(tab)) setTab("pnl"); }} data-testid={`report-entity-${e.slug}`}
              className={`flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-[12.5px] font-medium ${ent.id === e.id ? "bg-slate-900 text-white" : "text-slate-600 hover:bg-slate-100"}`}>
              <EntityDot color={e.color} size={7} /> {e.short_name}
            </button>
          ))}
        </div>
        <div className="ml-auto"><Segmented size="sm" value={tab} onChange={setTab} options={tabs} /></div>
      </div>
      <div className="px-8">
        {tab === "pnl" && (
          <>
            <div className="mb-3 flex gap-4 text-[12.5px]">
              <label className="flex items-center gap-1.5"><input type="checkbox" checked={monthly} onChange={(e) => setMonthly(e.target.checked)} /> Monthly columns</label>
              <label className="flex items-center gap-1.5"><input type="checkbox" checked={compare} onChange={(e) => setCompare(e.target.checked)} /> Compare to prior year</label>
            </div>
            <Pnl entityId={ent.id} start={start} end={end} monthly={monthly} compare={compare} />
          </>
        )}
        {tab === "bs" && <BalanceSheet entityId={ent.id} asOf={end} />}
        {tab === "tb" && <TrialBalance entityId={ent.id} asOf={end} />}
        {tab === "gl" && <GeneralLedger entityId={ent.id} start={start} end={end} />}
        {tab === "equity" && <Equity entityId={ent.id} start={start} end={end} />}
        {tab === "1099" && <Vendors1099 entityId={ent.id} year={year} />}
        {tab === "payroll" && <Payroll entityId={ent.id} year={year} />}
        {tab === "tax" && <TaxSummary year={year} />}
      </div>
      {pkg && <PackageModal entity={ent} year={year} onClose={() => setPkg(false)} />}
    </div>
  );
}

function Sheet({ children, title, sub, warn }: { children: ReactNode; title: string; sub: string; warn?: ReactNode }) {
  return (
    <div className="card mx-auto max-w-[980px] p-8" data-testid="report-sheet">
      <div className="mb-5 text-center">
        <div className="text-[17px] font-bold">{title}</div>
        <div className="text-[12.5px] text-slate-500">{sub}</div>
      </div>
      {warn}
      {children}
    </div>
  );
}

function Unlabeled({ n }: { n: number }) {
  if (!n) return null;
  return <div className="mb-4 flex items-center gap-2 rounded-xl bg-amber-50 px-3.5 py-2 text-[12.5px] text-amber-800"><AlertTriangle size={14} /> {n} transactions in this period are unlabeled and not included yet.</div>;
}

const td = "py-1.5 tabular text-right";

function Pnl({ entityId, start, end, monthly, compare }: { entityId: number; start: string; end: string; monthly: boolean; compare: boolean }) {
  const r = useApi<any>("reports.pnl", { entity_id: entityId, start, end, monthly, compare });
  if (!r.data) return <Loading />;
  const d = r.data;
  const months: string[] = d.months;
  const sections: [string, string, string][] = [["income", "Income", "income"], ["cogs", "Cost of goods sold", "cogs"], ["expenses", "Expenses", "expenses"], ["other_income", "Other income", "other_income"]];
  const cols = (x: any) => (
    <>
      {months.map((_, i) => <td key={i} className={`${td} px-2 text-slate-600`}>{x.months[i] ? money(x.months[i]) : ""}</td>)}
      <td className={`${td} pl-3 font-medium`}>{money(x.amount)}</td>
      {compare && <td className={`${td} pl-3 text-slate-400`}>{money(x.prior)}</td>}
    </>
  );
  return (
    <Sheet title={`${d.entity.name} · Profit & Loss`} sub={`${date(start, { year: true })} – ${date(end, { year: true })} · Cash basis`} warn={<Unlabeled n={d.unlabeled} />}>
      <div className="overflow-x-auto">
        <table className="w-full text-[12.5px]">
          <thead><tr className="border-b border-slate-200 text-[10.5px] font-semibold tracking-wide text-slate-400 uppercase"><th className="py-1.5 text-left">Account</th>{months.map((m) => <th key={m} className="px-2 text-right">{m.slice(5)}</th>)}<th className="pl-3 text-right">Total</th>{compare && <th className="pl-3 text-right">Prior yr</th>}</tr></thead>
          <tbody>
            {sections.map(([k, label, t]) => d[k].length > 0 && (
              <SectionRows key={k} label={label} span={months.length + 2 + (compare ? 1 : 0)}>
                {d[k].map((a: any) => (
                  <tr key={a.account_id} className="border-b border-slate-50"><td className="py-1.5 pl-4" title={a.tax_line ?? ""}>{a.name}</td>{cols(a)}</tr>
                ))}
                <tr className="border-t border-slate-300 font-semibold"><td className="py-1.5">Total {label.toLowerCase()}</td>{cols(d.totals[t])}</tr>
              </SectionRows>
            ))}
            <tr className="border-t-2 border-slate-900 text-[13.5px] font-bold"><td className="py-2">Net income</td>{cols(d.totals.net_income)}</tr>
          </tbody>
        </table>
      </div>
    </Sheet>
  );
}

function SectionRows({ label, span, children }: { label: string; span: number; children: ReactNode }) {
  return (
    <>
      <tr><td colSpan={span} className="pt-4 pb-1 text-[12px] font-bold tracking-wide text-slate-700 uppercase">{label}</td></tr>
      {children}
    </>
  );
}

function BalanceSheet({ entityId, asOf }: { entityId: number; asOf: string }) {
  const r = useApi<any>("reports.balance_sheet", { entity_id: entityId, as_of: asOf });
  if (!r.data) return <Loading />;
  const d = r.data;
  return (
    <Sheet title={`${d.entity.name} · Balance Sheet`} sub={`As of ${date(asOf, { year: true })}`} warn={<Unlabeled n={d.unlabeled} />}>
      <table className="w-full text-[12.5px]">
        <tbody>
          {(["assets", "liabilities", "equity"] as const).map((k) => (
            <SectionRows key={k} label={k} span={2}>
              {d[k].map((a: any, i: number) => <tr key={i} className="border-b border-slate-50"><td className="py-1.5 pl-4">{a.number} {a.name}</td><td className={td}>{money(a.amount)}</td></tr>)}
              <tr className="border-t border-slate-300 font-semibold"><td className="py-1.5">Total {k}</td><td className={td}>{money(d.totals[k])}</td></tr>
            </SectionRows>
          ))}
          <tr className="border-t-2 border-slate-900 font-bold"><td className="py-2">Total liabilities & equity</td><td className={td}>{money(d.totals.liabilities_and_equity)}</td></tr>
        </tbody>
      </table>
      <div className="mt-4 flex justify-center">{d.balanced ? <Badge tone="green"><CheckCircle2 size={12} /> Balanced</Badge> : <Badge tone="red">Out of balance</Badge>}</div>
    </Sheet>
  );
}

function TrialBalance({ entityId, asOf }: { entityId: number; asOf: string }) {
  const r = useApi<any>("reports.trial_balance", { entity_id: entityId, as_of: asOf });
  if (!r.data) return <Loading />;
  const d = r.data;
  return (
    <Sheet title={`${d.entity.name} · Trial Balance`} sub={`As of ${date(asOf, { year: true })} · tax lines map each account to the return`}>
      <table className="w-full text-[12.5px]">
        <thead><tr className="border-b border-slate-200 text-left text-[10.5px] font-semibold tracking-wide text-slate-400 uppercase"><th className="py-1.5">No.</th><th>Account</th><th>Tax line</th><th className="text-right">Debit</th><th className="text-right">Credit</th></tr></thead>
        <tbody>
          {d.rows.map((a: any) => <tr key={a.account_id} className="border-b border-slate-50"><td className="py-1.5 text-slate-400">{a.number}</td><td>{a.name}</td><td className="text-[11.5px] text-slate-500">{a.tax_line}</td><td className={td}>{a.debit ? money(a.debit) : ""}</td><td className={td}>{a.credit ? money(a.credit) : ""}</td></tr>)}
          <tr className="border-t-2 border-slate-900 font-bold"><td colSpan={3} className="py-2">Total</td><td className={td}>{money(d.totals.debit)}</td><td className={td}>{money(d.totals.credit)}</td></tr>
        </tbody>
      </table>
      <div className="mt-4 flex justify-center">{d.balanced ? <Badge tone="green"><CheckCircle2 size={12} /> Debits equal credits</Badge> : <Badge tone="red">Out of balance</Badge>}</div>
    </Sheet>
  );
}

function GeneralLedger({ entityId, start, end }: { entityId: number; start: string; end: string }) {
  const r = useApi<any>("reports.general_ledger", { entity_id: entityId, start, end });
  if (!r.data) return <Loading />;
  return (
    <Sheet title={`${r.data.entity.name} · General Ledger`} sub={`${date(start, { year: true })} – ${date(end, { year: true })}`}>
      {r.data.accounts.map((a: any) => (
        <details key={a.account_id} className="border-b border-slate-100 py-1.5">
          <summary className="flex cursor-pointer items-center gap-3 text-[13px]">
            <span className="flex-1 font-semibold">{a.number} {a.name}</span>
            <span className="text-[11.5px] text-slate-400">{a.lines.length} entries</span>
            <span className="tabular w-28 text-right font-semibold">{money(a.closing)}</span>
          </summary>
          <table className="mt-1 mb-2 w-full text-[12px]">
            <tbody>
              <tr className="text-slate-400"><td className="py-1">Opening</td><td colSpan={4} /><td className={td}>{money(a.opening)}</td></tr>
              {a.lines.map((l: any, i: number) => (
                <tr key={i} className="border-t border-slate-50"><td className="py-1 text-slate-500">{date(l.date)}</td><td className="max-w-[220px] truncate">{l.payee}</td><td className="max-w-[200px] truncate text-slate-400">{l.split}</td><td className={td}>{l.debit ? money(l.debit) : ""}</td><td className={td}>{l.credit ? money(l.credit) : ""}</td><td className={`${td} text-slate-600`}>{money(l.balance)}</td></tr>
              ))}
            </tbody>
          </table>
        </details>
      ))}
    </Sheet>
  );
}

function Equity({ entityId, start, end }: { entityId: number; start: string; end: string }) {
  const r = useApi<any>("reports.equity", { entity_id: entityId, start, end });
  if (!r.data) return <Loading />;
  return (
    <Sheet title="Owner contributions & distributions" sub={`${date(start, { year: true })} – ${date(end, { year: true })}`}>
      <div className="mb-4 flex flex-wrap gap-3">{Object.entries(r.data.totals).map(([k, v]: any) => <div key={k} className="rounded-xl bg-slate-50 px-3 py-2"><div className="text-[11px] text-slate-500">{k}</div><div className="tabular font-bold">{money(-v)}</div></div>)}</div>
      <table className="w-full text-[12.5px]"><tbody>{r.data.rows.map((x: any, i: number) => <tr key={i} className="border-b border-slate-50"><td className="py-1.5 text-slate-500">{date(x.date, { year: true })}</td><td>{x.account}</td><td className="text-slate-500">{x.memo}</td><td className={td}>{money(-x.amount)}</td></tr>)}</tbody></table>
    </Sheet>
  );
}

function Vendors1099({ entityId, year }: { entityId: number; year: number }) {
  const r = useApi<any>("reports.vendor_1099", { entity_id: entityId, year });
  if (!r.data) return <Loading />;
  return (
    <Sheet title={`1099-NEC vendors · ${year}`} sub={`Threshold ${money(r.data.threshold)} paid by bank transfer or check. Card payments are excluded (the card network reports those).`}>
      {r.data.rows.length === 0 ? <div className="py-6 text-center text-[13px] text-slate-400">No vendor payments yet. Fill in "Vendor" when labeling contractor payments.</div> : (
        <table className="w-full text-[12.5px]">
          <thead><tr className="border-b border-slate-200 text-left text-[10.5px] font-semibold tracking-wide text-slate-400 uppercase"><th className="py-1.5">Vendor</th><th>1099 vendor?</th><th>W-9</th><th className="text-right">By bank/check</th><th className="text-right">All payments</th><th className="text-right">File 1099</th></tr></thead>
          <tbody>{r.data.rows.map((v: any) => <tr key={v.vendor_id} className="border-b border-slate-50"><td className="py-1.5 font-medium">{v.name}</td><td>{v.is_1099 ? "Yes" : <span className="text-slate-400">No</span>}</td><td>{v.w9_on_file ? "On file" : <span className="text-slate-400">—</span>}</td><td className={td}>{money(v.paid_by_bank)}</td><td className={td}>{money(v.paid_total)}</td><td className="text-right">{v.requires_1099 ? <Badge tone="amber">Required</Badge> : ""}</td></tr>)}</tbody>
        </table>
      )}
      <div className="mt-3 text-[12px] text-slate-500">Mark contractors as 1099 vendors and add their TIN in Books → Vendors.</div>
    </Sheet>
  );
}

function Payroll({ entityId, year }: { entityId: number; year: number }) {
  const r = useApi<any>("reports.payroll", { entity_id: entityId, year });
  if (!r.data) return <Loading />;
  return (
    <Sheet title={`Payroll summary · ${year}`} sub="From pay runs recorded in Books → Payroll (Gusto files the actual forms)">
      <table className="w-full text-[12.5px]">
        <thead><tr className="border-b border-slate-200 text-[10.5px] font-semibold tracking-wide text-slate-400 uppercase"><th className="py-1.5 text-left">Quarter</th><th className="text-right">Officer comp</th><th className="text-right">Wages</th><th className="text-right">Employer taxes</th></tr></thead>
        <tbody>{r.data.quarters.map((q: any) => <tr key={q.quarter} className="border-b border-slate-50"><td className="py-1.5">{q.quarter}</td><td className={td}>{money(q.officer_comp)}</td><td className={td}>{money(q.wages)}</td><td className={td}>{money(q.payroll_taxes)}</td></tr>)}</tbody>
      </table>
      <div className="mt-4 text-[12.5px]">Payroll clearing balance: <b className={r.data.clearing_balance === 0 ? "text-emerald-600" : "text-amber-600"}>{money(r.data.clearing_balance)}</b> {r.data.clearing_balance !== 0 && "· some Gusto debits or pay runs aren't recorded yet"}</div>
    </Sheet>
  );
}

function TaxSummary({ year }: { year: number }) {
  const r = useApi<any>("reports.tax_summary", { year });
  if (!r.data) return <Loading />;
  return (
    <Sheet title={`Tax summary · ${year}`} sub="Starting point for your 1040 conversation. Your CPA makes the final calls.">
      <div className="mb-2 text-[12px] font-bold tracking-wide text-slate-700 uppercase">Household</div>
      {r.data.household.length === 0 ? <div className="text-[12.5px] text-slate-400">Nothing tax-relevant labeled yet (giving, medical, childcare, IRA, estimated payments).</div> : (
        <table className="mb-6 w-full text-[12.5px]"><tbody>{r.data.household.map((h: any, i: number) => <tr key={i} className="border-b border-slate-50"><td className="py-1.5">{h.account}</td><td className="text-[11.5px] text-slate-500">{h.tax_line}</td><td className={td}>{money(h.amount)}</td></tr>)}</tbody></table>
      )}
      <div className="mt-4 mb-2 text-[12px] font-bold tracking-wide text-slate-700 uppercase">IRA / Roth contributions</div>
      {r.data.retirement.length === 0 ? <div className="mb-6 text-[12.5px] text-slate-400">No IRA deposits reported by your brokerages for {year}.</div> : (
        <table className="mb-2 w-full text-[12.5px]" data-testid="ira-table">
          <thead><tr className="border-b border-slate-200 text-left text-[10.5px] font-semibold tracking-wide text-slate-400 uppercase"><th className="py-1.5">Account</th><th>Owner</th><th className="text-right">Deposits</th><th className="text-right">Contributed</th><th className="text-right">Year-end pace</th><th className="text-right">Limit</th></tr></thead>
          <tbody>{r.data.retirement.map((x: any) => <tr key={x.bank_account_id} className="border-b border-slate-50"><td className="py-1.5 font-medium">{x.name}{x.moved_in > 0 && <div className="text-[11px] font-normal text-slate-400">+{money(x.moved_in)} moved in from your other accounts (conversion/rollover, not counted)</div>}</td><td className="text-slate-500">{x.owner}</td><td className={td}>{x.deposits}</td><td className={td}>{money(x.total)}</td><td className={`${td} ${x.over ? "font-semibold text-red-600" : ""}`}>{money(x.projected)}</td><td className={td}>{money(x.limit)}{x.over && <Badge tone="red">Over</Badge>}</td></tr>)}</tbody>
        </table>
      )}
      <div className="mb-6 text-[11.5px] text-slate-400">The limit is per person across all of their IRAs and Roth IRAs (under age 50). Deposits come straight from the brokerage via Plaid.</div>
      <div className="mt-4 mb-2 text-[12px] font-bold tracking-wide text-slate-700 uppercase">Businesses</div>
      <table className="w-full text-[12.5px]">
        <thead><tr className="border-b border-slate-200 text-left text-[10.5px] font-semibold tracking-wide text-slate-400 uppercase"><th className="py-1.5">Business</th><th>Return</th><th className="text-right">Net income</th><th className="text-right">Your share</th><th className="text-right">Distributions</th></tr></thead>
        <tbody>{r.data.businesses.map((b: any) => <tr key={b.entity_id} className="border-b border-slate-50"><td className="py-1.5 font-medium">{b.name}{b.unlabeled > 0 && <span className="ml-2 text-[11px] text-amber-600">{b.unlabeled} unlabeled</span>}</td><td className="text-slate-500">{b.form}</td><td className={td}>{money(b.net_income)}</td><td className={td}>{money(b.our_share)} <span className="text-slate-400">({b.our_share_pct}%)</span></td><td className={td}>{money(b.distributions)}</td></tr>)}</tbody>
      </table>
    </Sheet>
  );
}

function PackageModal({ entity, year, onClose }: { entity: any; year: number; onClose: () => void }) {
  const [state, setState] = useState<"idle" | "busy" | "done">("idle");
  const [result, setResult] = useState<any>(null);
  const [step, setStep] = useState("");
  const run = async () => {
    setState("busy");
    try {
      setStep("Writing workbook, CSVs and receipts…");
      const r = await api<any>("export.package", { entity_id: entity.id, year });
      const s = `${year}-01-01`;
      const e = `${year}-12-31`;
      setStep("Rendering PDFs…");
      const { BalanceSheetDoc, PnlDoc, TrialBalanceDoc, toBase64 } = await import("../pdf/ReportPdf");
      const [pnl, bs, tb] = await Promise.all([
        api("reports.pnl", { entity_id: entity.id, start: s, end: e, compare: true }),
        api("reports.balance_sheet", { entity_id: entity.id, as_of: e }),
        api("reports.trial_balance", { entity_id: entity.id, as_of: e }),
      ]);
      const docs: [string, any][] = [[`Profit and Loss ${year}.pdf`, <PnlDoc r={pnl} />], [`Balance Sheet ${year}.pdf`, <BalanceSheetDoc r={bs} />], [`Trial Balance ${year}.pdf`, <TrialBalanceDoc r={tb} />]];
      for (const [name, doc] of docs) await api("export.write_file", { folder: r.folder, filename: name, data_base64: await toBase64(doc) });
      setStep("Zipping…");
      const z = await api<any>("export.zip", { folder: r.folder });
      setResult({ ...r, zip: z.zip });
      setState("done");
    } catch (err: any) {
      toast(err.message, "error");
      setState("idle");
    }
  };
  return (
    <Modal open onClose={onClose} title={`Accountant package · ${entity.name} · ${year}`} width={560}
      footer={state === "done" ? <><button className="btn" onClick={onClose}>Close</button><button className="btn-primary" onClick={() => api("files.reveal", { path: result.zip })}><FolderOpen size={14} /> Show in Finder</button></> : <><button className="btn" onClick={onClose}>Cancel</button><button className="btn-primary" onClick={run} disabled={state === "busy"} data-testid="build-package">{state === "busy" ? step : "Build package"}</button></>}>
      {state !== "done" ? (
        <div className="text-[13px] text-slate-600">
          <p>Builds a folder (and .zip) your accountant can work from directly:</p>
          <ul className="mt-2 list-disc pl-5 leading-6">
            <li>Profit & Loss, Balance Sheet, Trial Balance (PDF)</li>
            <li>Excel workbook: P&L (also by month), Balance Sheet, Trial Balance with tax lines, General Ledger, reconciliations, owner equity, 1099 vendors, fixed assets, invoices{entity.kind === "s_corp" ? ", payroll" : ""}</li>
            <li>CSV Trial Balance and General Ledger for tax software import</li>
            <li>Receipts you attached, named by date, payee, and amount</li>
          </ul>
        </div>
      ) : (
        <div className="text-[13px]" data-testid="package-done">
          <div className="mb-2 flex items-center gap-2 font-semibold text-emerald-700"><CheckCircle2 size={16} /> Package ready</div>
          {result.notes.slice(2).map((n: string, i: number) => <div key={i} className={n.startsWith("WARNING") ? "text-amber-700" : "text-slate-600"}>{n}</div>)}
          <div className="selectable mt-3 rounded-lg bg-slate-50 px-3 py-2 font-mono text-[11.5px] break-all text-slate-500">{result.zip}</div>
        </div>
      )}
    </Modal>
  );
}
