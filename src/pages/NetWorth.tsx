import { useState } from "react";
import { Pencil, Plus, Trash2 } from "lucide-react";
import { useAction, useApi, useToday } from "../lib/hooks";
import { ago, date, money, money0, parseMoney, centsToInput } from "../lib/format";
import { Donut, Legend, LineChart } from "../components/charts";
import { Badge, Field, Loading, Modal, PageHeader } from "../components/ui";

const BUCKET_COLORS: Record<string, string> = {
  Cash: "#0d9488", Investments: "#4f46e5", Retirement: "#7c3aed", Crypto: "#f59e0b", Vehicles: "#0ea5e9", Boat: "#06b6d4",
  "Real estate": "#16a34a", "Other assets": "#64748b", "Credit cards": "#e11d48", Loans: "#be123c", Other: "#94a3b8",
};

export default function NetWorth() {
  const nw = useApi<any>("networth.summary");
  const assets = useApi<any[]>("assets.list");
  const [edit, setEdit] = useState<any | null>(null);
  if (!nw.data) return <Loading />;
  const d = nw.data;
  const pos = (d.buckets as any[]).filter((b) => b.value > 0).sort((a, b) => b.value - a.value);
  const slices = pos.map((b) => ({ key: b.name, label: b.name, value: b.value, color: BUCKET_COLORS[b.name] ?? "#94a3b8" }));
  const items = d.items as any[];
  const groups = [...new Set(items.map((i) => i.bucket))].sort((a, b) => {
    const sa = items.filter((i) => i.bucket === a).reduce((s, i) => s + i.value, 0);
    const sb = items.filter((i) => i.bucket === b).reduce((s, i) => s + i.value, 0);
    return sb - sa;
  });

  return (
    <div className="pb-10">
      <PageHeader title="Net worth" subtitle="Plaid balances plus things Plaid can't see. Business accounts count at your ownership share.">
        <button className="btn-primary" onClick={() => setEdit({ name: "", kind: "vehicle", value: "", is_liability: false })} data-testid="add-asset"><Plus size={14} /> Add asset or debt</button>
      </PageHeader>
      <div className="grid grid-cols-12 gap-5 px-8">
        <div className="card col-span-7 p-6">
          <div className="flex items-center gap-8">
            <Donut slices={slices} size={260} thickness={34} center={<><div className="text-[12px] font-medium text-slate-400">Net worth</div><div className="tabular text-[24px] font-bold" data-testid="networth-total">{money0(d.net_worth)}</div></>} />
            <div className="flex-1"><Legend slices={slices} total={d.assets} /></div>
          </div>
          <div className="mt-4 grid grid-cols-3 gap-4 border-t border-line pt-4">
            <div><div className="label">Assets</div><div className="tabular text-[18px] font-bold">{money0(d.assets)}</div></div>
            <div><div className="label">Debts</div><div className="tabular text-[18px] font-bold text-red-600">{money0(d.liabilities)}</div></div>
            <div><div className="label">Net</div><div className="tabular text-[18px] font-bold text-emerald-600">{money0(d.net_worth)}</div></div>
          </div>
        </div>
        <div className="card col-span-5 p-5">
          <div className="mb-3 text-[13px] font-semibold text-slate-500">History</div>
          <LineChart points={d.history} height={220} color="#0d9488" />
        </div>
        <div className="card col-span-12 overflow-hidden">
          {groups.map((g) => (
            <div key={g}>
              <div className="flex items-center justify-between bg-slate-50 px-5 py-2 text-[11.5px] font-semibold tracking-wide text-slate-500 uppercase">
                <span>{g}</span>
                <span className="tabular">{money(items.filter((i) => i.bucket === g).reduce((s, i) => s + i.value, 0))}</span>
              </div>
              {items.filter((i) => i.bucket === g).sort((a, b) => Math.abs(b.value) - Math.abs(a.value)).map((i) => (
                <div key={`${i.source}-${i.id}`} className="flex items-center gap-3 border-t border-slate-100 px-5 py-2.5 text-[13px]">
                  <span className="flex-1 font-medium">{i.name}</span>
                  {i.ownership_pct < 100 && <Badge tone="indigo">{i.ownership_pct}% yours of {money0(i.balance)}</Badge>}
                  <span className="w-28 text-[11.5px] text-slate-400">{i.source === "manual" ? `Updated ${date(i.updated)}` : `Plaid · ${ago(i.updated)}`}</span>
                  <span className={`tabular w-32 text-right font-semibold ${i.value < 0 ? "text-red-600" : ""}`}>{money(i.value)}</span>
                  {i.source === "manual" ? (
                    <button className="btn-ghost p-1" onClick={() => { const a = (assets.data ?? []).find((x) => x.id === i.id); setEdit({ ...a, value: centsToInput(Math.abs(i.value)) }); }} aria-label="Edit"><Pencil size={13} /></button>
                  ) : <span className="w-[26px]" />}
                </div>
              ))}
            </div>
          ))}
        </div>
      </div>
      {edit && <AssetModal asset={edit} onClose={() => setEdit(null)} />}
    </div>
  );
}

function AssetModal({ asset, onClose }: { asset: any; onClose: () => void }) {
  const today = useToday();
  const [a, setA] = useState({ ...asset, date: today });
  const save = useAction("assets.save", { success: "Saved" });
  const del = useAction("assets.delete", { success: "Removed" });
  const delValue = useAction("assets.delete_value");
  return (
    <Modal open onClose={onClose} title={asset.id ? `Update ${asset.name}` : "Add an asset or debt"}
      footer={<>
        {asset.id && <button className="btn-danger mr-auto" onClick={() => del.mutate({ id: asset.id }, { onSuccess: onClose })}><Trash2 size={13} /> Remove</button>}
        <button className="btn" onClick={onClose}>Cancel</button>
        <button className="btn-primary" data-testid="asset-save" onClick={() => save.mutate({ id: a.id, name: a.name, kind: a.kind, is_liability: a.is_liability, note: a.note, value: parseMoney(String(a.value)) ?? undefined, date: a.date }, { onSuccess: onClose })}>Save</button>
      </>}>
      <div className="grid grid-cols-2 gap-3">
        <div className="col-span-2"><Field label="Name"><input className="field" autoFocus value={a.name} onChange={(e) => setA({ ...a, name: e.target.value })} placeholder="2019 Honda Civic" data-testid="asset-name" /></Field></div>
        <Field label="Kind">
          <select className="field" value={a.kind} onChange={(e) => setA({ ...a, kind: e.target.value, is_liability: e.target.value === "liability" })} data-testid="asset-kind">
            <option value="vehicle">Vehicle</option><option value="boat">Boat</option><option value="property">Real estate</option><option value="cash">Cash on hand</option><option value="other">Other asset</option><option value="liability">Loan / debt</option>
          </select>
        </Field>
        <Field label="Value today"><input className="field tabular" value={a.value} onChange={(e) => setA({ ...a, value: e.target.value })} placeholder="28,000" data-testid="asset-value" /></Field>
        <Field label="As of"><input type="date" className="field" value={a.date} onChange={(e) => setA({ ...a, date: e.target.value })} /></Field>
        <Field label="Note"><input className="field" value={a.note ?? ""} onChange={(e) => setA({ ...a, note: e.target.value })} /></Field>
      </div>
      {asset.values?.length > 0 && (
        <div className="mt-4">
          <div className="label">Value history</div>
          {asset.values.map((v: any) => (
            <div key={v.id} className="flex items-center gap-2 py-1 text-[12.5px]">
              <span className="w-28 text-slate-500">{date(v.date, { year: true })}</span>
              <span className="tabular flex-1 font-medium">{money(v.value)}</span>
              <button className="btn-ghost p-1 text-slate-400" onClick={() => delValue.mutate({ id: v.id })} aria-label="Delete value"><Trash2 size={12} /></button>
            </div>
          ))}
        </div>
      )}
    </Modal>
  );
}
