import { useEffect, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { ArrowLeftRight, Copy, X } from "lucide-react";
import { api } from "../lib/api";
import { date, flow, money } from "../lib/format";
import { Badge, Modal } from "./ui";
import { toast } from "./Toast";

let show: (id: number) => void = () => {};

/** After a label is saved: offer to label the same charge on other dates. */
export function offerSimilar(txnId: number) {
  show(txnId);
}

export function SimilarOffer() {
  const qc = useQueryClient();
  const [data, setData] = useState<any | null>(null);
  const [open, setOpen] = useState(false);
  const [checked, setChecked] = useState<Set<number>>(new Set());
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const mine = async (id: number) => {
      try {
        const r = await api<any>("txns.similar", { id });
        if (!r.rows?.length) return;
        setData(r);
        setChecked(new Set(r.rows.filter((x: any) => !x.no_match).map((x: any) => x.id)));
        setOpen(false);
      } catch {
        /* nothing to offer */
      }
    };
    show = mine;
    return () => {
      if (show === mine) show = () => {};
    };
  }, []);

  if (!data) return null;
  const t = data.template;
  const rows: any[] = data.rows;
  const first = rows[rows.length - 1]?.date;
  const last = rows[0]?.date;
  const varied = data.min !== data.max;

  const apply = async () => {
    setBusy(true);
    try {
      const r = await api<any>("txns.apply_similar", { id: t.id, txn_ids: [...checked] });
      toast(`Labeled ${r.labeled} more${r.errors?.length ? ` · ${r.errors.length} couldn't be labeled` : ""}`, r.errors?.length ? "info" : "success");
      qc.invalidateQueries();
      setData(null);
    } catch (e: any) {
      toast(e.message, "error");
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      {!open && (
        <div className="pop-in flex items-center gap-3 border-b border-indigo-100 bg-indigo-50/80 px-6 py-2.5" data-testid="similar-offer">
          <Copy size={17} className="shrink-0 text-indigo-500" />
          <div className="min-w-0 flex-1 text-[13px]">
            <div className="font-semibold">{rows.length} more like this · label them the same?</div>
            <div className="truncate text-[12px] text-slate-500">
              {t.name} · {date(first)}–{date(last)} · {varied ? `${money(data.min)}–${money(data.max)}` : money(data.max)}
            </div>
          </div>
          <button className="btn-primary !py-1" onClick={() => setOpen(true)} data-testid="similar-review">Review & label</button>
          <button className="btn-ghost p-1" onClick={() => setData(null)} aria-label="Dismiss"><X size={14} /></button>
        </div>
      )}
      <Modal open={open} onClose={() => setOpen(false)} title={`Label ${rows.length} more “${t.name}” the same way`} width={680}
        footer={<>
          <span className="mr-auto self-center text-[12px] text-slate-500">{checked.size} selected</span>
          <button className="btn" onClick={() => setOpen(false)}>Not now</button>
          <button className="btn-primary" onClick={apply} disabled={busy || checked.size === 0} data-testid="similar-apply">Label {checked.size}</button>
        </>}>
        <div className="mb-3 flex flex-wrap items-center gap-2 text-[12.5px]">
          <Badge tone="indigo">{t.label || t.kind}</Badge>
          {t.recurring_name && <Badge>Recurring · {t.recurring_name}</Badge>}
          {t.vendor && <Badge>Vendor · {t.vendor}</Badge>}
          <span className="text-slate-500">from {t.account_name}</span>
        </div>
        {t.counterpart_account && (
          <div className="mb-3 flex items-center gap-2 rounded-xl bg-slate-50 px-3 py-2 text-[12.5px] text-slate-600">
            <ArrowLeftRight size={13} /> Each one is matched to its other side in <b>{t.counterpart_account}</b>. Rows without one stay unchecked.
          </div>
        )}
        {varied && <div className="mb-3 text-[12px] text-slate-500">Amounts differ (price changes, variable bills). Each keeps its own amount; only the label is copied.</div>}
        <div className="max-h-[420px] overflow-y-auto rounded-xl border border-line">
          <label className="flex items-center gap-3 border-b border-line bg-slate-50 px-3 py-1.5 text-[12px] font-medium text-slate-500">
            <input type="checkbox" checked={checked.size === rows.length} onChange={(e) => setChecked(e.target.checked ? new Set(rows.map((r) => r.id)) : new Set())} />
            Select all
          </label>
          {rows.map((r) => (
            <label key={r.id} className="flex cursor-pointer items-center gap-3 border-b border-slate-100 px-3 py-2 text-[13px] last:border-0" data-testid="similar-row">
              <input type="checkbox" checked={checked.has(r.id)} onChange={(e) => {
                const n = new Set(checked);
                if (e.target.checked) n.add(r.id); else n.delete(r.id);
                setChecked(n);
              }} />
              <span className="w-28 text-slate-500">{date(r.date, { year: true })}</span>
              <span className="min-w-0 flex-1 truncate">{r.name}</span>
              {r.match && <span className="text-[11.5px] text-emerald-600">↔ {date(r.match.date)}</span>}
              {r.no_match && <span className="text-[11.5px] text-amber-600">no matching deposit</span>}
              {!r.same_amount && <Badge tone="amber">different amount</Badge>}
              <span className={`tabular w-24 text-right font-semibold ${r.amount < 0 ? "text-emerald-600" : ""}`}>{flow(r.amount)}</span>
            </label>
          ))}
        </div>
      </Modal>
    </>
  );
}
