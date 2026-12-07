import { useEffect, useMemo, useState } from "react";
import { Upload } from "lucide-react";
import { api } from "../lib/api";
import { useAction } from "../lib/hooks";
import { date, money } from "../lib/format";
import { Field, Modal } from "./ui";
import { toast } from "./Toast";

type Row = { date: string; amount: number; name: string };

/** Minimal CSV reader: quoted fields, doubled quotes, CRLF. */
export function parseCsv(text: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let cur = "";
  let q = false;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (q) {
      if (ch === '"' && text[i + 1] === '"') { cur += '"'; i++; }
      else if (ch === '"') q = false;
      else cur += ch;
    } else if (ch === '"') q = true;
    else if (ch === ",") { row.push(cur); cur = ""; }
    else if (ch === "\n" || ch === "\r") {
      if (ch === "\r" && text[i + 1] === "\n") i++;
      row.push(cur); cur = "";
      if (row.some((c) => c.trim() !== "")) rows.push(row);
      row = [];
    } else cur += ch;
  }
  row.push(cur);
  if (row.some((c) => c.trim() !== "")) rows.push(row);
  return rows;
}

function isoDate(s: string): string | null {
  const t = s.trim();
  let m = t.match(/^(\d{1,2})\/(\d{1,2})\/(\d{4})$/);
  if (m) return `${m[3]}-${m[1].padStart(2, "0")}-${m[2].padStart(2, "0")}`;
  m = t.match(/^(\d{1,2})\/(\d{1,2})\/(\d{2})$/);
  if (m) return `20${m[3]}-${m[1].padStart(2, "0")}-${m[2].padStart(2, "0")}`;
  m = t.match(/^(\d{4})-(\d{2})-(\d{2})/);
  return m ? `${m[1]}-${m[2]}-${m[3]}` : null;
}

function cents(s: string): number | null {
  const t = s.trim().replace(/[$,\s]/g, "");
  if (!t) return null;
  const neg = /^\(.*\)$/.test(t) || t.startsWith("-");
  const n = Number(t.replace(/[()\-+]/g, ""));
  return Number.isFinite(n) ? Math.round(n * 100) * (neg ? -1 : 1) : null;
}

/** Reads a bank export into rows (amounts still in the file's own sign). */
export function readBankCsv(text: string): { rows: Row[]; skipped: number; columns: string } {
  const all = parseCsv(text);
  if (all.length < 2) throw new Error("That file has no transactions in it.");
  const head = all[0].map((h) => h.trim().toLowerCase());
  const find = (...res: RegExp[]) => { for (const re of res) { const i = head.findIndex((h) => re.test(h)); if (i >= 0) return i; } return -1; };
  const dCol = find(/post/, /^date$/, /date/);
  const nCol = find(/description/, /^name$/, /payee/, /memo/);
  const aCol = find(/^amount$/);
  const debit = find(/debit|withdrawal/);
  const credit = find(/credit|deposit/);
  if (dCol < 0 || nCol < 0 || (aCol < 0 && debit < 0)) throw new Error(`Couldn't find date, description and amount columns. Headers: ${all[0].join(", ")}`);
  const rows: Row[] = [];
  let skipped = 0;
  for (const r of all.slice(1)) {
    const d = isoDate(r[dCol] ?? "");
    let a = aCol >= 0 ? cents(r[aCol] ?? "") : null;
    if (a == null && debit >= 0) {
      const out = cents(r[debit] ?? "");
      const inn = credit >= 0 ? cents(r[credit] ?? "") : null;
      a = out != null && out !== 0 ? Math.abs(out) : inn != null ? -Math.abs(inn) : null;
    }
    if (!d || a == null) { skipped++; continue; }
    rows.push({ date: d, amount: a, name: (r[nCol] ?? "").trim() || "(no description)" });
  }
  return { rows, skipped, columns: `${all[0][dCol]} · ${all[0][nCol]} · ${aCol >= 0 ? all[0][aCol] : `${all[0][debit]}/${credit >= 0 ? all[0][credit] : "?"}`}` };
}

export default function ImportHistory({ account, onClose }: { account: any; onClose: () => void }) {
  const [file, setFile] = useState<{ name: string; rows: Row[]; skipped: number; columns: string } | null>(null);
  const [error, setError] = useState("");
  // Plaid and most card issuers report charges as positive; Chase CSVs report them as negative.
  const [positiveIsOut, setPositiveIsOut] = useState(true);
  const [since, setSince] = useState("2026-01-01");
  const [preview, setPreview] = useState<any>(null);
  const run = useAction("txns.import", { silent: true });

  const rows = useMemo(() => (file ? file.rows.map((r) => ({ ...r, amount: positiveIsOut ? r.amount : -r.amount })) : []), [file, positiveIsOut]);

  useEffect(() => {
    if (!rows.length) { setPreview(null); return; }
    let live = true;
    api("txns.import", { bank_account_id: account.id, rows, since, dry_run: true }).then((r) => live && setPreview(r)).catch((e: Error) => live && setError(e.message));
    return () => { live = false; };
  }, [rows, since, account.id]);

  const pick = async (f: File | undefined) => {
    if (!f) return;
    setError(""); setPreview(null);
    try {
      const r = readBankCsv(await f.text());
      setFile({ name: f.name, ...r });
      // Guess the sign from the data: a card's charges outnumber its payments.
      const pos = r.rows.filter((x) => x.amount > 0).length;
      setPositiveIsOut(account.type === "credit" ? pos >= r.rows.length / 2 : pos < r.rows.length / 2);
    } catch (e: any) { setFile(null); setError(e.message); }
  };

  const go = () => run.mutate({ bank_account_id: account.id, rows, since }, {
    onSuccess: (r: any) => { toast(`Added ${r.added} transactions to ${account.nickname || account.name}`, "success"); onClose(); },
    onError: (e: Error) => setError(e.message),
  });

  const sample = rows.filter((r) => r.date >= since).slice(0, 4);
  return (
    <Modal open onClose={onClose} title={`Import history into ${account.nickname || `${account.institution} ${account.name}`}`} width={600}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn-primary" disabled={!preview || preview.added === 0 || run.isPending} onClick={go} data-testid="import-go"><Upload size={13} /> Add {preview?.added ?? 0} transactions</button></>}>
      <div className="flex flex-col gap-3 text-[13px] text-slate-600">
        <p>Use this for months the bank connection can't reach. Pick the CSV from the bank. Anything already here (same amount, within a few days) is skipped, so overlap is safe and importing twice adds nothing.</p>
        <Field label="CSV file"><input type="file" accept=".csv,text/csv" onChange={(e) => pick(e.target.files?.[0])} data-testid="import-file" /></Field>
        {file && (
          <>
            <div className="grid grid-cols-2 gap-3">
              <Field label="In this file, charges are"><select className="field" value={positiveIsOut ? "pos" : "neg"} onChange={(e) => setPositiveIsOut(e.target.value === "pos")}><option value="pos">Positive numbers</option><option value="neg">Negative numbers</option></select></Field>
              <Field label="Import from"><input className="field" type="date" value={since} onChange={(e) => setSince(e.target.value)} /></Field>
            </div>
            <div className="rounded-lg bg-slate-50 p-3 text-[12px]">
              <div className="mb-1 text-slate-500">{file.name} · {file.rows.length} rows ({file.columns}){file.skipped ? ` · ${file.skipped} unreadable rows skipped` : ""}</div>
              {sample.map((r, i) => <div key={i} className="flex justify-between gap-3"><span className="truncate">{date(r.date, { year: true })} · {r.name}</span><span className="tabular">{money(r.amount)}</span></div>)}
              <div className="mt-1 text-slate-400">Positive amounts are money out (a charge, a withdrawal).</div>
            </div>
            {preview && <p data-testid="import-preview"><b>{preview.added}</b> new, {preview.already_there} already here{preview.out_of_range ? `, ${preview.out_of_range} before ${date(since, { year: true })}` : ""}.</p>}
          </>
        )}
        {error && <p className="text-red-600">{error}</p>}
      </div>
    </Modal>
  );
}
