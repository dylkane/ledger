import { useEffect, useState } from "react";
import { AlertTriangle, CheckCircle2, Database, Download, ExternalLink, History, Link2, Plus, RefreshCw, Save, Trash2, Upload } from "lucide-react";
import { api, autostart, isTauri, openUrl, syncNow } from "../lib/api";
import { useAction, useApi, useBootstrap, useEntities } from "../lib/hooks";
import { ago, date, money } from "../lib/format";
import type { Entity } from "../lib/types";
import { Badge, EntityChip, Field, Loading, Modal, PageHeader, Segmented } from "../components/ui";
import { toast } from "../components/Toast";
import ImportHistory from "../components/ImportHistory";

/** Connections whose history starts after this get a "Load full history" button. */
const HISTORY_FROM = "2026-01-01";

type Tab = "connections" | "accounts" | "businesses" | "app";

export default function Settings() {
  const [tab, setTab] = useState<Tab>("connections");
  return (
    <div className="pb-10">
      <PageHeader title="Settings">
        <Segmented value={tab} onChange={setTab} options={[{ value: "connections", label: "Connections" }, { value: "accounts", label: "Accounts" }, { value: "businesses", label: "Household & businesses" }, { value: "app", label: "App" }]} />
      </PageHeader>
      <div className="px-8">
        {tab === "connections" && <Connections />}
        {tab === "accounts" && <Accounts />}
        {tab === "businesses" && <Businesses />}
        {tab === "app" && <AppSettings />}
      </div>
    </div>
  );
}

function Connections() {
  const boot = useBootstrap();
  const items = useApi<any[]>("plaid.items");
  const [link, setLink] = useState<{ token: string; item?: string } | null>(null);
  const [historyFor, setHistoryFor] = useState<any | null>(null);
  const [syncing, setSyncing] = useState(false);
  const s = boot.data?.settings ?? {};
  const [keys, setKeys] = useState({ client_id: "", secret: "", env: "production" });
  const saveKeys = useAction("plaid.save_keys", { success: "Plaid keys saved" });

  useEffect(() => {
    if (!link) return;
    let stop = false;
    const tick = async () => {
      while (!stop) {
        await new Promise((r) => setTimeout(r, 3000));
        try {
          const r = await api<any>("plaid.link_status", { link_token: link.token, item_id: link.item });
          if (r.status === "completed") {
            const moved = r.moved?.length ?? 0;
            toast(moved ? `${r.institution} linked. ${moved} account${moved === 1 ? "" : "s"} moved over with their labels; Plaid is sending the full history now.` : `${r.institution ?? "Connection"} linked. Syncing…`, "success");
            for (const k of r.kept_items ?? []) toast(`The old ${r.institution} connection still has ${k.accounts.join(", ")}. Link again and tick those too, or leave it.`, "info");
            setLink(null);
            await syncNow().catch(() => {});
            items.refetch();
            boot.refetch();
            return;
          }
        } catch (e: any) {
          toast(e.message, "error");
          setLink(null);
          return;
        }
      }
    };
    tick();
    return () => { stop = true; };
  }, [link]);

  const startLink = async (item?: string) => {
    try {
      const r = await api<any>("plaid.link", { item_id: item });
      setLink({ token: r.link_token, item });
      await openUrl(r.url);
    } catch (e: any) {
      toast(e.message, "error");
    }
  };

  return (
    <div className="flex max-w-4xl flex-col gap-5">
      <div className="card p-5">
        <div className="flex items-center justify-between">
          <div>
            <div className="text-[14px] font-semibold">Plaid</div>
            <div className="text-[12.5px] text-slate-500">{s.has_plaid ? <>Connected · {s.plaid_env} · last sync {ago(s.last_sync)}</> : "Add your Plaid keys to connect banks and cards."}</div>
          </div>
          <div className="flex gap-2">
            <button className="btn" disabled={!s.has_plaid || syncing} onClick={async () => { setSyncing(true); try { await syncNow(); toast("Synced", "success"); } catch (e: any) { toast(e.message, "error"); } finally { setSyncing(false); items.refetch(); boot.refetch(); } }}><RefreshCw size={13} className={syncing ? "animate-spin" : ""} /> Sync now</button>
            <button className="btn-primary" disabled={!s.has_plaid || !!link} onClick={() => startLink()} data-testid="add-connection"><Plus size={14} /> Add bank or card</button>
          </div>
        </div>
        {link && <div className="mt-3 rounded-xl bg-indigo-50 px-4 py-3 text-[12.5px] text-indigo-900">Finish connecting in the browser window that just opened. Ledger will pick it up automatically. <button className="ml-2 underline" onClick={() => setLink(null)}>Cancel</button></div>}
        {!s.has_plaid && (
          <div className="mt-4 max-w-md rounded-xl border border-line p-4">
            <div className="mb-1 text-[13px] font-semibold">Plaid keys</div>
            <p className="mb-3 text-[12px] text-slate-500">From dashboard.plaid.com → Developers → Keys. Stored only on this Mac.</p>
            <div className="flex flex-col gap-2">
              <input className="field" placeholder="client_id" value={keys.client_id} onChange={(e) => setKeys({ ...keys, client_id: e.target.value })} data-testid="plaid-client-id" />
              <input className="field" placeholder="secret" type="password" value={keys.secret} onChange={(e) => setKeys({ ...keys, secret: e.target.value })} data-testid="plaid-secret" />
              <select className="field" value={keys.env} onChange={(e) => setKeys({ ...keys, env: e.target.value })}>
                <option value="production">Production (real banks)</option>
                <option value="sandbox">Sandbox (test data)</option>
              </select>
              <button className="btn" disabled={!keys.client_id.trim() || !keys.secret.trim()} onClick={() => saveKeys.mutate(keys)} data-testid="save-plaid-keys">Save keys</button>
            </div>
          </div>
        )}
      </div>
      {!items.data ? <Loading /> : items.data.map((i) => (
        <div key={i.item_id} className="card flex items-center gap-4 p-4" data-testid="connection">
          <div className={`flex h-9 w-9 items-center justify-center rounded-xl ${i.error_code ? "bg-amber-50 text-amber-600" : "bg-emerald-50 text-emerald-600"}`}>{i.error_code ? <AlertTriangle size={17} /> : <CheckCircle2 size={17} />}</div>
          <div className="min-w-0 flex-1">
            <div className="text-[13.5px] font-semibold">{i.institution} <span className="font-normal text-slate-400">· {i.accounts} account{i.accounts === 1 ? "" : "s"}</span></div>
            {i.account_names && <div className="truncate text-[12px] text-slate-500">{i.account_names}</div>}
            <div className={`truncate text-[12px] ${i.error_code ? "text-amber-700" : "text-slate-500"}`}>
              {i.error_code ? `${i.error_code}: ${i.error_message}` : `Synced ${ago(i.last_sync)}`}
              {i.earliest && <> · history from {date(i.earliest, { year: true })}</>}
              {i.history_status && i.history_status !== "HISTORICAL_UPDATE_COMPLETE" && <> · <span className="text-indigo-600">Plaid is still sending older history</span></>}
              {i.relink_waiting > 0 && <> · matching {i.relink_waiting} existing transactions</>}
            </div>
            {i.relink_missing > 0 && <a href="#/transactions?view=flagged" className="text-[12px] text-amber-700 underline">{i.relink_missing} earlier transaction{i.relink_missing === 1 ? "" : "s"} didn't come back from the new link. Review</a>}
          </div>
          {i.error_code && <button className="btn-primary" onClick={() => startLink(i.item_id)} data-testid="fix-connection"><Link2 size={13} /> Reconnect</button>}
          {!i.error_code && i.txn_accounts > 0 && !i.history_days && i.earliest > HISTORY_FROM && (
            <button className="btn" disabled={!!link} onClick={() => setHistoryFor(i)} data-testid="full-history"><History size={13} /> Load full history</button>
          )}
        </div>
      ))}
      {historyFor && (
        <Modal open onClose={() => setHistoryFor(null)} title={`Load full history for ${historyFor.institution}`} width={520}
          footer={<><button className="btn" onClick={() => setHistoryFor(null)}>Cancel</button><button className="btn-primary" onClick={() => { setHistoryFor(null); startLink(); }} data-testid="start-full-history"><Link2 size={13} /> Continue to {historyFor.institution}</button></>}>
          <div className="flex flex-col gap-2.5 text-[13px] text-slate-600">
            <p>This connection only goes back to {date(historyFor.earliest, { year: true })}. Plaid can't add history to an existing connection, so Ledger makes a new one that asks for 2 years.</p>
            <ol className="list-decimal pl-5">
              <li>Sign in to {historyFor.institution} in the browser window that opens. Use the same login as before.</li>
              <li><b>Tick every account</b>: {historyFor.account_names}.</li>
              <li>Ledger moves those accounts to the new connection with their labels, matches what's already here, and adds only what's missing. The old connection is removed once it's empty.</li>
            </ol>
            <p>Older history can take a few minutes to a few hours to arrive. Anything from before each book's start date goes to the backlog, not the inbox, and isn't announced.</p>
          </div>
        </Modal>
      )}
    </div>
  );
}

function Accounts() {
  const list = useApi<any[]>("bank_accounts.list");
  const entities = useEntities();
  const update = useAction("bank_accounts.update", { success: "Saved" });
  const [importing, setImporting] = useState<any>(null);
  if (!list.data) return <Loading />;
  return (
    <div className="card overflow-hidden">
      {importing && <ImportHistory account={importing} onClose={() => setImporting(null)} />}
      <div className="border-b border-line px-5 py-3 text-[12.5px] text-slate-500">Every account belongs to the household or one business. That's what sorts each transaction into the right books, and it's the only automatic labeling Ledger does.</div>
      <table className="w-full text-[13px]">
        <thead className="bg-slate-50 text-left text-[11px] font-semibold tracking-wide text-slate-500 uppercase"><tr><th className="px-5 py-2">Account</th><th className="px-2">Nickname</th><th className="px-2">Belongs to</th><th className="px-2">Owner</th><th className="px-2 text-right">Balance</th><th className="px-2 text-center">Net worth</th><th className="px-2 text-center">Hidden</th><th className="px-2"></th></tr></thead>
        <tbody>
          {list.data.map((a) => (
            <tr key={a.id} className={`border-t border-slate-100 ${a.hidden ? "opacity-50" : ""}`} data-testid="bank-account-row">
              <td className="px-5 py-2"><div className="font-medium">{a.institution} {a.name} {a.mask && <span className="text-slate-400">••{a.mask}</span>}</div><div className="text-[11.5px] text-slate-400">{a.subtype ?? a.type}{a.item_error ? " · connection error" : ""}{a.txn_count ? ` · ${a.txn_count} txns` : ""}</div></td>
              <td className="px-2"><InlineText value={a.nickname ?? ""} onSave={(v) => update.mutate({ id: a.id, nickname: v })} /></td>
              <td className="px-2">
                <select className="field !w-auto !py-1" value={a.entity_id ?? ""} onChange={(e) => update.mutate({ id: a.id, entity_id: e.target.value ? Number(e.target.value) : null })} data-testid={`assign-${a.mask}`}>
                  <option value="">Unassigned</option>
                  {entities.map((e) => <option key={e.id} value={e.id}>{e.short_name}</option>)}
                </select>
              </td>
              <td className="px-2"><InlineText value={a.owner ?? ""} onSave={(v) => update.mutate({ id: a.id, owner: v })} /></td>
              <td className="tabular px-2 text-right">{a.balance_current != null ? money(a.balance_current) : "—"}</td>
              <td className="px-2 text-center"><input type="checkbox" checked={a.in_net_worth} onChange={(e) => update.mutate({ id: a.id, in_net_worth: e.target.checked })} /></td>
              <td className="px-2 text-center"><input type="checkbox" checked={a.hidden} onChange={(e) => update.mutate({ id: a.id, hidden: e.target.checked })} /></td>
              <td className="px-2 text-right">{a.entity_id && a.track_transactions && !a.hidden && <button className="btn !py-1" onClick={() => setImporting(a)} data-testid={`import-${a.mask}`}><Upload size={12} /> Import CSV</button>}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function InlineText({ value, onSave }: { value: string; onSave: (v: string) => void }) {
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  return <input className="field !py-1" value={v} onChange={(e) => setV(e.target.value)} onBlur={() => v !== value && onSave(v)} onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()} />;
}

const KIND_LABEL: Record<Entity["kind"], string> = { household: "Household (Form 1040)", s_corp: "S corporation (Form 1120-S)", partnership: "Partnership (Form 1065)", sole_prop: "Single-member LLC or sole prop (Schedule C)" };

/** "Alex Doe 50%, Pat Roe 50%" ⇄ owners list. */
const ownersText = (owners: Entity["owners"]) => owners.map((o) => `${o.name} ${o.pct}%`).join(", ");
const parseOwners = (text: string): Entity["owners"] =>
  text.split(",").map((p) => p.trim()).filter(Boolean).map((p) => {
    const m = p.match(/^(.*?)\s*(\d+(?:\.\d+)?)\s*%?$/);
    return m ? { name: m[1].trim(), pct: Number(m[2]) } : { name: p, pct: 100 };
  });

function Businesses() {
  const entities = useEntities();
  const [adding, setAdding] = useState(false);
  return (
    <div className="flex flex-col gap-4">
      <div className="flex items-center justify-between">
        <div className="text-[12.5px] text-slate-500">Each business gets its own books and chart of accounts. The household is always here.</div>
        <button className="btn-primary" onClick={() => setAdding(true)} data-testid="add-business"><Plus size={14} /> Add a business</button>
      </div>
      <div className="grid grid-cols-2 gap-5">{entities.map((e) => <EntityCard key={e.id} e={e} />)}</div>
      {adding && <AddBusiness onClose={() => setAdding(false)} />}
    </div>
  );
}

function AddBusiness({ onClose }: { onClose: () => void }) {
  const [f, setF] = useState({ name: "", short_name: "", kind: "s_corp" as Entity["kind"], owners: "", ownership_pct: 100 });
  const create = useAction<any, Entity>("entities.create", { success: (e) => `${e.short_name} added` });
  const submit = () => create.mutate({ name: f.name, short_name: f.short_name || undefined, kind: f.kind, owners: parseOwners(f.owners), ownership_pct: f.ownership_pct }, { onSuccess: onClose });
  return (
    <Modal open onClose={onClose} title="Add a business" width={560}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn-primary" disabled={!f.name.trim() || create.isPending} onClick={submit} data-testid="create-business">Add</button></>}>
      <div className="grid grid-cols-2 gap-3">
        <Field label="Name"><input className="field" autoFocus value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} placeholder="Acme Consulting LLC" data-testid="business-name" /></Field>
        <Field label="Short name" hint="Shown on tabs and chips"><input className="field" value={f.short_name} onChange={(e) => setF({ ...f, short_name: e.target.value })} placeholder="Acme" /></Field>
        <div className="col-span-2">
          <Field label="How it files taxes" hint="Picks the equity accounts and tax-form lines. Ask your accountant if unsure.">
            <select className="field" value={f.kind} onChange={(e) => setF({ ...f, kind: e.target.value as Entity["kind"] })} data-testid="business-kind">
              {(["s_corp", "partnership", "sole_prop"] as const).map((k) => <option key={k} value={k}>{KIND_LABEL[k]}</option>)}
            </select>
          </Field>
        </div>
        <Field label="Owners" hint={f.kind === "partnership" ? "Each partner gets capital, draw and contribution accounts" : undefined}><input className="field" value={f.owners} onChange={(e) => setF({ ...f, owners: e.target.value })} placeholder="Alex Doe 50%, Pat Roe 50%" /></Field>
        <Field label="Your household's share (%)" hint="Used for net worth"><input className="field" type="number" min={0} max={100} value={f.ownership_pct} onChange={(e) => setF({ ...f, ownership_pct: Number(e.target.value) })} /></Field>
      </div>
    </Modal>
  );
}

function EntityCard({ e }: { e: Entity }) {
  const [v, setV] = useState(e);
  useEffect(() => setV(e), [e]);
  const [owners, setOwners] = useState(ownersText(e.owners));
  useEffect(() => setOwners(ownersText(e.owners)), [e]);
  const save = useAction("entities.update", { success: `${e.short_name} saved` });
  const remove = useAction("entities.delete", { success: `${e.short_name} removed` });
  const set = (p: Partial<Entity>) => setV({ ...v, ...p });
  const kindLabel = KIND_LABEL[e.kind];
  return (
    <div className="card p-5" data-testid={`entity-card-${e.slug}`}>
      <div className="mb-4 flex items-center justify-between"><EntityChip e={e} short={false} /><Badge>{kindLabel}</Badge></div>
      <div className="grid grid-cols-2 gap-3">
        <Field label="Name"><input className="field" value={v.name} onChange={(x) => set({ name: x.target.value })} /></Field>
        <Field label="Short name"><input className="field" value={v.short_name} onChange={(x) => set({ short_name: x.target.value })} /></Field>
        {e.kind !== "household" && (
          <>
            <Field label="Legal name (on invoices)"><input className="field" value={v.legal_name ?? ""} onChange={(x) => set({ legal_name: x.target.value })} /></Field>
            <Field label="EIN"><input className="field" value={v.ein ?? ""} onChange={(x) => set({ ein: x.target.value })} /></Field>
            <Field label="Email"><input className="field" value={v.email ?? ""} onChange={(x) => set({ email: x.target.value })} /></Field>
            <Field label="Phone"><input className="field" value={v.phone ?? ""} onChange={(x) => set({ phone: x.target.value })} /></Field>
            <div className="col-span-2"><Field label="Address"><textarea className="field" rows={2} value={v.address ?? ""} onChange={(x) => set({ address: x.target.value })} /></Field></div>
            <Field label="Invoice prefix"><input className="field" value={v.invoice_prefix} onChange={(x) => set({ invoice_prefix: x.target.value })} placeholder="e.g. ACME-" /></Field>
            <Field label="Next invoice number" hint="Continue from your previous software's last number"><input className="field" value={v.next_invoice_number} onChange={(x) => set({ next_invoice_number: Number(x.target.value) || 1 })} /></Field>
            <div className="col-span-2"><Field label="Payment instructions (ACH details printed on invoices)"><textarea className="field" rows={3} value={v.payment_instructions} onChange={(x) => set({ payment_instructions: x.target.value })} data-testid={`payment-${e.slug}`} /></Field></div>
            <Field label="Owners"><input className="field" value={owners} onChange={(x) => setOwners(x.target.value)} placeholder="Alex Doe 100%" /></Field>
            <Field label="Your household's share (%)" hint="Used for net worth"><input className="field" type="number" min={0} max={100} value={v.ownership_pct} onChange={(x) => set({ ownership_pct: Number(x.target.value) })} /></Field>
          </>
        )}
        <div className="col-span-2 flex items-center gap-3">
          <label className="block flex-1"><span className="label">Color</span><input type="color" value={v.color} onChange={(x) => set({ color: x.target.value })} className="h-8 w-16 cursor-pointer rounded border border-line" /></label>
          {e.kind !== "household" && <button className="btn self-end" onClick={() => confirm(`Remove ${e.name}? Only possible while it has no accounts, labeled transactions or invoices.`) && remove.mutate({ id: e.id })} data-testid={`remove-entity-${e.slug}`}><Trash2 size={13} /> Remove</button>}
          <button className="btn-primary self-end" onClick={() => save.mutate({ id: e.id, name: v.name, short_name: v.short_name, legal_name: v.legal_name, ein: v.ein, email: v.email, phone: v.phone, address: v.address, invoice_prefix: v.invoice_prefix, next_invoice_number: v.next_invoice_number, payment_instructions: v.payment_instructions, color: v.color, ...(e.kind !== "household" && { owners: parseOwners(owners), ownership_pct: v.ownership_pct }) })} data-testid={`save-entity-${e.slug}`}><Save size={13} /> Save</button>
        </div>
      </div>
    </div>
  );
}

function AppSettings() {
  const boot = useBootstrap();
  const s = boot.data?.settings ?? {};
  const set = useAction("settings.set", { success: "Saved" });
  const setKey = useAction("settings.set_anthropic_key", { success: "API key saved" });
  const backup = useAction<any, any>("export.backup", { success: "Backup created" });
  const models = useApi<any[]>("ai.models", {}, { enabled: !!s.has_anthropic });
  const [key, setKeyText] = useState("");
  const [userName, setUserName] = useState<string>(s.user_name ?? "");
  useEffect(() => setUserName(s.user_name ?? ""), [s.user_name]);
  const [auto, setAuto] = useState<boolean | null>(null);
  useEffect(() => { autostart().then(setAuto).catch(() => {}); }, []);
  return (
    <div className="grid max-w-5xl grid-cols-2 gap-5">
      <div className="card p-5">
        <div className="mb-3 text-[14px] font-semibold">Sync & notifications</div>
        <div className="flex flex-col gap-3">
          <Field label="Your first name" hint="For the greeting on Home">
            <input className="field" value={userName} onChange={(e) => setUserName(e.target.value)} onBlur={() => userName !== (s.user_name ?? "") && set.mutate({ key: "user_name", value: userName.trim() })} data-testid="user-name" />
          </Field>
          <Field label="Check Plaid every" hint="Banks send Plaid new transactions a few times a day, so more often doesn't help much.">
            <select className="field" value={String(s.sync_interval_minutes ?? 60)} onChange={(e) => set.mutate({ key: "sync_interval_minutes", value: Number(e.target.value) })}>
              {[15, 30, 60, 120, 240].map((m) => <option key={m} value={m}>{m < 60 ? `${m} minutes` : `${m / 60} hour${m > 60 ? "s" : ""}`}</option>)}
            </select>
          </Field>
          <label className="flex items-center gap-2 text-[13px]"><input type="checkbox" checked={s.notifications_enabled !== false} onChange={(e) => set.mutate({ key: "notifications_enabled", value: e.target.checked })} /> Notify me about new transactions and upcoming deadlines</label>
          {isTauri && auto !== null && <label className="flex items-center gap-2 text-[13px]"><input type="checkbox" checked={auto} onChange={async (e) => setAuto(await autostart(e.target.checked))} /> Open Ledger at login (runs quietly in the menu bar)</label>}
          <div className="text-[12px] text-slate-400">Closing the window keeps Ledger running in the menu bar so it can keep syncing. Quit from the menu bar icon.</div>
        </div>
      </div>
      <div className="card p-5">
        <div className="mb-3 text-[14px] font-semibold">AI assistant</div>
        <div className="flex flex-col gap-3">
          <Field label="Anthropic API key" hint={s.has_anthropic ? "A key is saved. Paste a new one to replace it." : "Stored only on this Mac."}>
            <div className="flex gap-2"><input className="field" type="password" value={key} onChange={(e) => setKeyText(e.target.value)} placeholder="sk-ant-…" /><button className="btn" onClick={() => setKey.mutate({ key }, { onSuccess: () => setKeyText("") })}>Save</button></div>
          </Field>
          <Field label="Model">
            <select className="field" value={s.ai_model ?? ""} onChange={(e) => set.mutate({ key: "ai_model", value: e.target.value })}>
              {(models.data ?? [{ id: s.ai_model, name: s.ai_model }]).map((m: any) => <option key={m.id} value={m.id}>{m.name ?? m.id}</option>)}
            </select>
          </Field>
        </div>
      </div>
      <div className="card col-span-2 p-5">
        <div className="mb-1 flex items-center gap-2 text-[14px] font-semibold"><Database size={15} /> Your data</div>
        <p className="mb-3 text-[12.5px] text-slate-500">Everything lives in one SQLite file on this Mac. Nothing goes to a cloud database.</p>
        <div className="selectable mb-3 rounded-lg bg-slate-50 px-3 py-2 font-mono text-[11.5px] text-slate-500">{boot.data?.data_dir}/ledger.sqlite</div>
        <div className="flex flex-wrap gap-2">
          <button className="btn-primary" onClick={() => backup.mutate({}, { onSuccess: (r) => api("files.reveal", { path: r.zip }) })} data-testid="backup"><Download size={13} /> Back up everything (.zip)</button>
          <button className="btn" onClick={() => api<any>("export.transactions_csv").then((r) => { toast(`Exported ${r.rows} transactions`, "success"); api("files.reveal", { path: r.path }); }).catch((e) => toast(e.message, "error"))}><Download size={13} /> Export transactions CSV</button>
          <button className="btn" onClick={() => api("files.reveal", { path: `${boot.data?.data_dir}/ledger.sqlite` })}><ExternalLink size={13} /> Show data folder</button>
        </div>
        <div className="mt-2 text-[12px] text-slate-400">Backups and exports go to {boot.data?.export_dir}. Backups include Plaid access tokens, so keep them private.</div>
      </div>
    </div>
  );
}
