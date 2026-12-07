import { useEffect, useMemo, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { ArrowLeftRight, Check, CornerDownLeft, EyeOff, Lightbulb, Link2, Paperclip, Plus, Repeat, RotateCcw, Tag, Trash2, Undo2, X, FileText } from "lucide-react";
import { api, fileToBase64 } from "../lib/api";
import { useAccounts, useAction, useApi, useEntities, useEntityMap } from "../lib/hooks";
import { date, flow, money, parseMoney, centsToInput, FREQ_LABEL, KIND_LABEL, titleCase } from "../lib/format";
import type { Client, LedgerAccount, TxnDetail } from "../lib/types";
import { CategoryPicker } from "./CategoryPicker";
import { Badge, EntityChip, EntityDot, Kbd, Loading, Modal, Field } from "./ui";
import { toast } from "./Toast";
import { offerSimilar } from "./SimilarOffer";

interface Row {
  account_id: number | null;
  amount: string;
  client_id: number | null;
  billable: boolean;
  memo: string;
}

const TYPES_BY_KIND: Record<string, string[]> = {
  household: ["expense", "income", "transfer", "owner", "asset"],
  s_corp: ["expense", "income", "transfer", "owner", "payroll", "invoice_payment", "asset"],
  partnership: ["expense", "income", "transfer", "owner", "invoice_payment", "asset"],
  sole_prop: ["expense", "income", "transfer", "owner", "invoice_payment", "asset"],
};

const TYPE_LABEL: Record<string, string> = { ...KIND_LABEL, asset: "Asset", invoice_payment: "Invoice paid" };

function accountsFor(kind: string, all: LedgerAccount[]) {
  switch (kind) {
    case "expense":
      return all.filter((a) => a.type === "expense");
    case "income":
      return all.filter((a) => a.type === "income");
    case "owner":
      return all.filter((a) => a.type === "equity" && ["distributions", "contributions", "capital"].includes(a.role ?? ""));
    case "asset":
      return all.filter((a) => a.type === "asset" && ["fixed_asset", "investment"].includes(a.role ?? ""));
    default:
      return [];
  }
}

export function LabelPanel({ txnId, onDone, autoFocus = true }: { txnId: number; onDone?: (labeled: boolean) => void; autoFocus?: boolean }) {
  const detail = useApi<TxnDetail>("txns.detail", { id: txnId });
  if (detail.isLoading || !detail.data) return <Loading />;
  return <PanelBody key={`${txnId}-${detail.data.status}-${detail.data.entry_id ?? 0}`} d={detail.data} onDone={onDone} autoFocus={autoFocus} />;
}

function PanelBody({ d, onDone, autoFocus }: { d: TxnDetail; onDone?: (labeled: boolean) => void; autoFocus: boolean }) {
  const entities = useEntityMap();
  const ent = d.entity_id ? entities[d.entity_id] : undefined;
  const allAccounts = useAccounts(d.entity_id);
  const clients = useApi<Client[]>("clients.list", { entity_id: d.entity_id }, { enabled: !!d.entity_id && ent?.kind !== "household" });
  const recurring = useApi<any[]>("recurring.list");
  const vendors = useApi<any[]>("vendors.list", {}, { enabled: !!ent && ent.kind !== "household" });
  const sign = d.amount < 0 ? -1 : 1;
  const abs = Math.abs(d.amount);
  const labeled = d.status === "labeled";
  const suggestion = !labeled ? d.suggestion : null;

  const initial = useMemo(() => {
    const entry = d.entry;
    if (entry) {
      const lines = entry.lines.filter((l) => !l.is_bank_line);
      return {
        kind: entry.kind,
        rows: lines.map<Row>((l) => ({ account_id: l.account_id, amount: centsToInput(l.amount * sign), client_id: l.client_id, billable: l.billable, memo: l.memo ?? "" })),
        vendor: entry.vendor_name ?? "",
        note: entry.note ?? "",
        recurring: entry.recurring_id ? String(entry.recurring_id) : "none",
        match: d.matched_with[0]?.id ?? null,
        invoice: entry.invoice_id,
        fromSuggestion: false,
      };
    }
    const exact = d.open_invoices.find((i) => i.exact);
    if (suggestion && suggestion.kind && !exact) {
      return {
        kind: suggestion.kind,
        rows: suggestion.splits.map<Row>((s) => ({ account_id: s.account_id, amount: centsToInput(s.amount * sign), client_id: s.client_id ?? null, billable: !!s.billable, memo: "" })),
        vendor: suggestion.vendor ?? "",
        note: suggestion.note ?? "",
        recurring: suggestion.recurring_id ? String(suggestion.recurring_id) : "none",
        match: suggestion.match_txn_id ?? d.matched_with[0]?.id ?? null,
        invoice: null as number | null,
        fromSuggestion: true,
      };
    }
    return {
      kind: exact ? "invoice_payment" : d.amount < 0 ? "income" : "expense",
      rows: [] as Row[],
      vendor: "",
      note: "",
      recurring: d.suggestion?.recurring_id ? String(d.suggestion.recurring_id) : "none",
      match: d.matched_with[0]?.id ?? null,
      invoice: exact?.id ?? null,
      fromSuggestion: false,
    };
  }, [d, suggestion, sign]);

  const [kind, setKind] = useState(initial.kind);
  const [rows, setRows] = useState<Row[]>(initial.rows.length ? initial.rows : [{ account_id: null, amount: centsToInput(abs), client_id: null, billable: false, memo: "" }]);
  const [vendor, setVendor] = useState(initial.vendor);
  const [note, setNote] = useState(initial.note);
  const [recurringSel, setRecurringSel] = useState(initial.recurring);
  const [newFreq, setNewFreq] = useState("monthly");
  const [newName, setNewName] = useState(d.merchant_name ?? titleCase(d.name));
  const [matchId, setMatchId] = useState<number | null>(initial.match);
  const [invoiceId, setInvoiceId] = useState<number | null>(initial.invoice);
  const [tags, setTags] = useState<string[]>(d.tag_list?.length ? d.tag_list : labeled ? [] : (suggestion?.tags ?? []));
  const [touched, setTouched] = useState(false);
  const [clientModal, setClientModal] = useState(false);
  const [ignoreNote, setIgnoreNote] = useState("");
  const rootRef = useRef<HTMLDivElement>(null);
  const qc = useQueryClient();

  const types = ent ? TYPES_BY_KIND[ent.kind] : [];
  const isHousehold = ent?.kind === "household";
  // Business → personal is a draw; personal → business is a contribution.
  const ownerLabel = (d.amount > 0) !== isHousehold ? "Owner draw" : "Owner contribution";
  const typeLabel = (t: string) => (t === "owner" ? ownerLabel : TYPE_LABEL[t]);
  const categoryAccounts = accountsFor(kind, allAccounts);
  const isSplit = rows.length > 1;
  const entered = rows.reduce((s, r) => s + (parseMoney(r.amount) ?? 0), 0);
  const remaining = abs - entered;
  const isBusiness = ent && ent.kind !== "household";
  const entityRecurring = (recurring.data ?? []).filter((r) => r.entity_id === d.entity_id && r.active);

  const label = useAction("txns.label", { silent: true });
  const unlabel = useAction("txns.unlabel");
  const ignore = useAction("txns.ignore");

  const set = (i: number, patch: Partial<Row>) => {
    setTouched(true);
    setRows((rs) => rs.map((r, j) => (j === i ? { ...r, ...patch } : r)));
  };

  // Owner moves post to the entity's draw/contribution account automatically,
  // except partnerships, where you pick which partner.
  const needsCategory = ["expense", "income", "asset"].includes(kind) || (kind === "owner" && ent?.kind === "partnership");
  const ready =
    !!ent &&
    !d.before_start &&
    (!needsCategory && kind !== "invoice_payment" ? true : kind === "invoice_payment" ? !!invoiceId : rows.every((r) => r.account_id) && (!isSplit || remaining === 0));

  const save = async () => {
    if (!ready) {
      toast(kind === "invoice_payment" ? "Pick the invoice this deposit pays" : needsCategory ? (isSplit && remaining !== 0 ? `Splits are off by ${money(Math.abs(remaining))}` : "Pick a category") : "Can't save yet", "error");
      return;
    }
    const args: Record<string, unknown> = { txn_id: d.id, kind, note: note || null, tags };
    if (needsCategory) {
      args.splits = rows.map((r) => ({
        account_id: r.account_id,
        amount: (isSplit ? (parseMoney(r.amount) ?? 0) : abs) * sign,
        client_id: r.client_id,
        billable: r.billable,
        memo: r.memo || null,
      }));
    }
    if (kind === "invoice_payment") args.invoice_id = invoiceId;
    if (isBusiness && vendor.trim()) args.vendor = vendor.trim();
    if (recurringSel === "new") args.new_recurring = { name: newName || d.name, frequency: newFreq };
    else if (recurringSel !== "none") args.recurring_id = Number(recurringSel);
    if (matchId && !d.matched_with.some((m) => m.id === matchId)) args.match_txn_id = matchId;
    try {
      await label.mutateAsync(args);
      onDone?.(true);
      offerSimilar(d.id);
    } catch (e: any) {
      toast(e.message, "error");
    }
  };

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement)?.tagName;
      const typing = tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
      if (document.querySelector('[role="dialog"]')) return;
      if (e.key === "Enter" && (e.metaKey || (!typing && !e.shiftKey))) {
        e.preventDefault();
        save();
      } else if (!typing && !e.metaKey && /^[1-9]$/.test(e.key) && types[Number(e.key) - 1]) {
        e.preventDefault();
        const t = types[Number(e.key) - 1];
        setTouched(true);
        if (t !== kind) setRows([{ account_id: null, amount: centsToInput(abs), client_id: null, billable: false, memo: "" }]);
        setKind(t);
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  });

  const addAttachment = async (files: FileList | null) => {
    if (!files) return;
    for (const f of Array.from(files)) {
      try {
        await api("attachments.add", { txn_id: d.id, filename: f.name, mime: f.type, data_base64: await fileToBase64(f) });
        toast(`Attached ${f.name}`, "success");
      } catch (e: any) {
        toast(e.message, "error");
      }
    }
    qc.invalidateQueries({ queryKey: ["txns.detail"] });
  };

  if (!ent) {
    return (
      <div className="p-6">
        <Header d={d} />
        <AssignAccount bankAccountId={d.bank_account_id} name={d.account_name} />
      </div>
    );
  }

  return (
    <div ref={rootRef} className="flex flex-col gap-4 p-6" data-testid="label-panel"
      onDragOver={(e) => e.preventDefault()}
      onDrop={(e) => {
        e.preventDefault();
        addAttachment(e.dataTransfer.files);
      }}>
      <Header d={d} />

      {d.before_start && (
        <div className="rounded-xl bg-slate-100 px-3.5 py-2.5 text-[12.5px] text-slate-600">
          This is before {ent.short_name}'s books start ({date(ent.books_start, { year: true })}). Move the start date in Settings to label it.
        </div>
      )}
      {d.flag === "amount_changed" && <div className="rounded-xl bg-amber-50 px-3.5 py-2.5 text-[12.5px] text-amber-800">The bank changed this amount after you labeled it. Check the split and save to confirm.</div>}
      {d.flag === "missing_after_relink" && <div className="rounded-xl bg-amber-50 px-3.5 py-2.5 text-[12.5px] text-amber-800">When this bank was re-linked for full history, Plaid didn't send this transaction back. It may be a duplicate of a nearby charge with a slightly different description. If so, ignore this one (move its label first); otherwise keep it.</div>}
      {d.flag === "removed_by_bank" && <div className="rounded-xl bg-red-50 px-3.5 py-2.5 text-[12.5px] text-red-700">The bank removed this transaction, but it's on an invoice or reconciliation. Review and unlabel it.</div>}

      {suggestion && !touched && suggestion.kind && initial.fromSuggestion && (
        <div className="flex items-center gap-2.5 rounded-xl border border-indigo-100 bg-indigo-50/70 px-3.5 py-2.5" data-testid="suggestion">
          <Lightbulb size={16} className="shrink-0 text-indigo-500" />
          <div className="min-w-0 flex-1 text-[12.5px] text-indigo-900">
            <span className="font-semibold">Suggested: {suggestion.label}</span>
            <span className="text-indigo-700/80">
              {" "}
              · {suggestion.source === "history" ? `like ${suggestion.count} past ${suggestion.count === 1 ? "charge" : "charges"}` : suggestion.source === "match" ? "matching amount on another account" : `from your ${suggestion.source}`}
            </span>
          </div>
          <button className="btn-primary !py-1" onClick={save} data-testid="accept-suggestion">
            Accept <Kbd>⏎</Kbd>
          </button>
        </div>
      )}

      <div>
        <div className="flex flex-wrap gap-1.5" role="radiogroup" aria-label="Type">
          {types.map((t, i) => (
            <button
              key={t}
              role="radio"
              aria-checked={kind === t}
              data-testid={`type-${t}`}
              onClick={() => {
                setTouched(true);
                setKind(t);
                if (t !== kind) setRows([{ account_id: null, amount: centsToInput(abs), client_id: null, billable: false, memo: "" }]);
              }}
              className={`rounded-lg border px-2.5 py-1 text-[12.5px] font-medium transition ${kind === t ? "border-indigo-500 bg-indigo-50 text-indigo-700" : "border-line bg-white text-slate-600 hover:bg-slate-50"}`}
              title={`Shortcut: ${i + 1}`}
            >
              {typeLabel(t)}
            </button>
          ))}
        </div>
      </div>

      {needsCategory && (
        <div className="flex flex-col gap-2.5">
          {rows.map((r, i) => (
            <div key={i} className={isSplit ? "rounded-xl border border-line bg-slate-50/60 p-2.5" : ""}>
              <div className="flex gap-2">
                <div className="flex-1">
                  {!isSplit && <span className="label">Category</span>}
                  <CategoryPicker accounts={categoryAccounts} value={r.account_id} onChange={(id) => set(i, { account_id: id })} typeahead={autoFocus && i === 0} testId={`category-${i}`} />
                </div>
                {isSplit && (
                  <>
                    <input className="field !w-28 text-right tabular" value={r.amount} onChange={(e) => set(i, { amount: e.target.value })} aria-label="Split amount" data-testid={`split-amount-${i}`} />
                    <button className="btn-ghost" onClick={() => setRows((rs) => rs.filter((_, j) => j !== i))} aria-label="Remove split">
                      <X size={14} />
                    </button>
                  </>
                )}
              </div>
              {isBusiness && kind === "expense" && (
                <div className="mt-2 flex items-center gap-2">
                  <select className="field !w-auto flex-1" value={r.client_id ?? ""} onChange={(e) => set(i, { client_id: e.target.value ? Number(e.target.value) : null, billable: e.target.value ? r.billable || true : false })} data-testid={`client-${i}`}>
                    <option value="">No client</option>
                    {(clients.data ?? []).filter((c) => c.active).map((c) => (
                      <option key={c.id} value={c.id}>{c.name}</option>
                    ))}
                  </select>
                  <button className="btn-ghost text-[12px]" onClick={() => setClientModal(true)}>
                    <Plus size={13} /> Client
                  </button>
                  <label className={`flex items-center gap-1.5 rounded-lg px-2 py-1 text-[12.5px] font-medium ${r.client_id ? "text-slate-700" : "text-slate-300"}`}>
                    <input type="checkbox" disabled={!r.client_id} checked={r.billable} onChange={(e) => set(i, { billable: e.target.checked })} data-testid={`billable-${i}`} />
                    Bill as pass-through
                  </label>
                </div>
              )}
              {isSplit && <input className="field mt-2" placeholder="Memo (optional)" value={r.memo} onChange={(e) => set(i, { memo: e.target.value })} />}
            </div>
          ))}
          <div className="flex items-center justify-between">
            <button
              className="btn-ghost text-[12.5px]"
              data-testid="add-split"
              onClick={() => {
                setTouched(true);
                setRows((rs) => {
                  if (rs.length === 1) {
                    return [{ ...rs[0], amount: centsToInput(abs) }, { account_id: null, amount: "0.00", client_id: null, billable: false, memo: "" }];
                  }
                  return [...rs, { account_id: null, amount: centsToInput(Math.max(0, remaining)), client_id: null, billable: false, memo: "" }];
                });
              }}
            >
              <Plus size={14} /> {isSplit ? "Add split" : "Split"}
            </button>
            {isSplit && (
              <span className={`tabular text-[12px] font-medium ${remaining === 0 ? "text-emerald-600" : "text-amber-600"}`} data-testid="split-remaining">
                {remaining === 0 ? "Splits add up" : `${money(Math.abs(remaining))} ${remaining > 0 ? "left to assign" : "over"}`}
              </span>
            )}
          </div>
        </div>
      )}

      {kind === "transfer" && <div className="rounded-xl bg-slate-50 px-3.5 py-2.5 text-[12.5px] text-slate-600">Money moving between your own accounts (card payments, savings, Roth deposits through checking). Not income or spending. Match it to the other side below.</div>}
      {kind === "owner" && (
        <div className="rounded-xl bg-slate-50 px-3.5 py-2.5 text-[12.5px] text-slate-600" data-testid="owner-explainer">
          {isHousehold
            ? ownerLabel === "Owner draw"
              ? "Money you took out of one of your businesses. Counted as income to the household, not spending."
              : "Money you put into one of your businesses. Not spending; it's your investment in the business."
            : ownerLabel === "Owner draw"
              ? `Money you took out of ${ent.short_name} for personal use. Booked as a distribution (not a business expense).`
              : `Money you put into ${ent.short_name} from personal funds. Booked as a capital contribution (not income).`}{" "}
          Match it to the other side below and both books are labeled at once.
        </div>
      )}
      {kind === "payroll" && <div className="rounded-xl bg-slate-50 px-3.5 py-2.5 text-[12.5px] text-slate-600">A Gusto debit. It clears against the pay run you record in <b>Books → Payroll</b>, so wages and taxes are counted once.</div>}

      {kind === "invoice_payment" && (
        <div>
          <span className="label">Which invoice did this pay?</span>
          {d.open_invoices.length === 0 ? (
            <div className="rounded-xl bg-slate-50 px-3.5 py-2.5 text-[12.5px] text-slate-500">No open invoices for {ent.short_name}. Label it as Income instead.</div>
          ) : (
            <div className="flex flex-col gap-1.5">
              {d.open_invoices.map((inv) => (
                <label key={inv.id} className={`flex cursor-pointer items-center gap-3 rounded-xl border px-3 py-2 ${invoiceId === inv.id ? "border-indigo-400 bg-indigo-50/60" : "border-line"}`}>
                  <input type="radio" checked={invoiceId === inv.id} onChange={() => { setTouched(true); setInvoiceId(inv.id); }} data-testid={`invoice-option-${inv.number}`} />
                  <FileText size={14} className="text-slate-400" />
                  <span className="flex-1 text-[13px] font-medium">#{inv.number} · {inv.client_name}</span>
                  {inv.exact && <Badge tone="green">Exact amount</Badge>}
                  <span className="tabular text-[13px] font-semibold">{money(inv.total)}</span>
                </label>
              ))}
            </div>
          )}
        </div>
      )}

      {(kind === "transfer" || kind === "owner" || d.match_candidates.length > 0 || d.matched_with.length > 0) && (
        <div>
          <span className="label flex items-center gap-1.5"><ArrowLeftRight size={12} /> Other side of this money movement</span>
          {d.matched_with.length > 0 ? (
            <div className="flex items-center gap-2 rounded-xl border border-emerald-200 bg-emerald-50/60 px-3 py-2 text-[12.5px]">
              <Link2 size={14} className="text-emerald-600" />
              <span className="flex-1">
                Matched with <b>{d.matched_with[0].account_name}</b> · {date(d.matched_with[0].date)} · {flow(d.matched_with[0].amount)}
              </span>
              <UnmatchButton id={d.id} />
            </div>
          ) : d.match_candidates.length === 0 ? (
            <div className="text-[12.5px] text-slate-400">No matching amount on your other accounts within a week yet. You can match it later when it shows up.</div>
          ) : (
            <div className="flex flex-col gap-1">
              {d.match_candidates.slice(0, 4).map((c) => (
                <label key={c.id} className={`flex cursor-pointer items-center gap-2.5 rounded-xl border px-3 py-1.5 text-[12.5px] ${matchId === c.id ? "border-indigo-400 bg-indigo-50/60" : "border-line"}`}>
                  <input type="radio" name={`match-${d.id}`} checked={matchId === c.id} onChange={() => { setTouched(true); setMatchId(c.id); }} data-testid={`match-${c.id}`} />
                  <EntityChip e={c.entity_short ? { color: c.entity_color!, short_name: c.entity_short, name: c.entity_short } : null} />
                  <span className="flex-1 truncate">{c.account_name} · {c.merchant_name ?? c.name}</span>
                  <span className="text-slate-400">{date(c.date)}</span>
                  <span className="tabular font-semibold">{flow(c.amount)}</span>
                </label>
              ))}
              {matchId && (
                <button className="btn-ghost self-start text-[12px]" onClick={() => setMatchId(null)}>
                  Don't match
                </button>
              )}
            </div>
          )}
        </div>
      )}

      <div className="grid grid-cols-2 gap-3">
        <div>
          <span className="label flex items-center gap-1.5"><Repeat size={12} /> Recurring</span>
          <select className="field" value={recurringSel} data-testid="recurring-select" onChange={(e) => {
            setTouched(true);
            setRecurringSel(e.target.value);
            // A recurring item knows its type and category; fill them in unless already chosen.
            const r = entityRecurring.find((x) => String(x.id) === e.target.value);
            if (r && types.includes(r.kind)) {
              const blank = rows.every((x) => !x.account_id);
              if (r.kind !== kind || blank) {
                setKind(r.kind);
                if (r.account_id) setRows([{ account_id: r.account_id, amount: centsToInput(abs), client_id: null, billable: false, memo: "" }]);
                else if (r.kind !== kind) setRows([{ account_id: null, amount: centsToInput(abs), client_id: null, billable: false, memo: "" }]);
              }
            }
          }}>
            <option value="none">Not recurring</option>
            {entityRecurring.map((r) => (
              <option key={r.id} value={r.id}>{r.name} · {FREQ_LABEL[r.frequency]}</option>
            ))}
            <option value="new">New recurring…</option>
          </select>
        </div>
        {isBusiness ? (
          <Field label="Vendor (for 1099s)">
            <input className="field" list="vendors" value={vendor} onChange={(e) => { setTouched(true); setVendor(e.target.value); }} placeholder={d.merchant_name ?? ""} />
            <datalist id="vendors">{(vendors.data ?? []).map((v) => <option key={v.id} value={v.name} />)}</datalist>
          </Field>
        ) : <div />}
      </div>
      {recurringSel === "new" && (
        <div className="pop-in grid grid-cols-2 gap-3 rounded-xl bg-slate-50 p-3">
          <Field label="Name"><input className="field" value={newName} onChange={(e) => setNewName(e.target.value)} data-testid="recurring-name" /></Field>
          <Field label="How often">
            <select className="field" value={newFreq} onChange={(e) => setNewFreq(e.target.value)} data-testid="recurring-frequency">
              {Object.entries(FREQ_LABEL).map(([k, v]) => <option key={k} value={k}>{v}</option>)}
            </select>
          </Field>
        </div>
      )}

      <TagInput value={tags} onChange={(t) => { setTouched(true); setTags(t); }} />

      <Field label="Note">
        <textarea className="field min-h-[38px] resize-y" rows={1} value={note} onChange={(e) => { setTouched(true); setNote(e.target.value); }} placeholder="Anything future-you should know" data-testid="note" />
      </Field>

      <div>
        <div className="flex flex-wrap items-center gap-2">
          {d.attachment_list.map((a) => (
            <AttachmentChip key={a.id} a={a} />
          ))}
          <label className="btn-ghost cursor-pointer text-[12.5px]">
            <Paperclip size={13} /> Attach receipt
            <input type="file" className="hidden" multiple accept="image/*,application/pdf" onChange={(e) => addAttachment(e.target.files)} data-testid="attach-input" />
          </label>
        </div>
      </div>

      <div className="sticky bottom-0 -mx-6 mt-1 flex items-center gap-2 border-t border-line bg-white/95 px-6 py-3 backdrop-blur">
        <button className="btn-primary" onClick={save} disabled={label.isPending || d.before_start} data-testid="save-label">
          <Check size={14} /> {labeled ? "Save changes" : "Save label"} <Kbd>⏎</Kbd>
        </button>
        {labeled || d.status === "ignored" ? (
          <button className="btn" onClick={() => unlabel.mutate({ id: d.id })} data-testid="unlabel">
            <Undo2 size={14} /> Back to inbox
          </button>
        ) : (
          <div className="flex items-center gap-1">
            <input className="field !w-36 !py-1 text-[12px]" placeholder="Why ignore? (optional)" value={ignoreNote} onChange={(e) => setIgnoreNote(e.target.value)} />
            <button className="btn" onClick={() => ignore.mutate({ id: d.id, note: ignoreNote || null }, { onSuccess: () => onDone?.(true) })} data-testid="ignore" title="Duplicates, verification deposits, noise">
              <EyeOff size={14} /> Ignore
            </button>
          </div>
        )}
        <span className="ml-auto text-[11px] text-slate-400">
          <CornerDownLeft size={11} className="inline" /> saves · ↑↓ moves
        </span>
      </div>

      <NewClientModal open={clientModal} onClose={() => setClientModal(false)} entityId={ent.id} onCreated={(c) => { const i = rows.findIndex((r) => !r.client_id); set(i < 0 ? 0 : i, { client_id: c.id, billable: true }); }} />
    </div>
  );
}

function Header({ d }: { d: TxnDetail }) {
  const entities = useEntityMap();
  const ent = d.entity_id ? entities[d.entity_id] : null;
  return (
    <div>
      <div className="flex items-start gap-3">
        {d.logo_url ? <img src={d.logo_url} alt="" className="h-10 w-10 rounded-xl border border-line object-cover" /> : (
          <div className="flex h-10 w-10 items-center justify-center rounded-xl bg-slate-100 text-[15px] font-bold text-slate-400">{(d.merchant_name ?? d.name).charAt(0)}</div>
        )}
        <div className="min-w-0 flex-1">
          <div className="truncate text-[17px] font-semibold" data-testid="txn-title">{d.merchant_name ?? titleCase(d.name)}</div>
          <div className="selectable truncate text-[12px] text-slate-400">{d.name}</div>
        </div>
        <div className={`tabular text-[22px] font-bold ${d.amount < 0 ? "text-emerald-600" : ""}`} data-testid="txn-amount">{flow(d.amount)}</div>
      </div>
      <div className="mt-2.5 flex flex-wrap items-center gap-2 text-[12px] text-slate-500">
        <EntityChip e={ent} />
        <span>{d.account_name}</span>
        <span>·</span>
        <span>{date(d.date, { year: true })}</span>
        {d.pending && <Badge tone="amber">Pending</Badge>}
        {d.status === "labeled" && <Badge tone="green"><Check size={11} /> Labeled</Badge>}
        {d.status === "ignored" && <Badge>Ignored{d.ignored_note ? ` · ${d.ignored_note}` : ""}</Badge>}
        {d.plaid_detailed && <span className="text-slate-300" title="Plaid's guess (never applied automatically)">{titleCase(d.plaid_detailed.replace(`${d.plaid_category}_`, ""))}</span>}
      </div>
    </div>
  );
}

/** Inline "this account belongs to…" for accounts added through Plaid that haven't been assigned yet. */
export function AssignAccount({ bankAccountId, name, compact }: { bankAccountId: number; name: string; compact?: boolean }) {
  const entities = useEntities();
  const update = useAction("bank_accounts.update", { success: `${name} assigned` });
  return (
    <div className={`flex flex-wrap items-center gap-2 rounded-xl bg-amber-50 text-[13px] text-amber-900 ${compact ? "px-3 py-2" : "mt-6 p-4"}`} data-testid="assign-account">
      <span className="flex-1">{compact ? <b>{name}</b> : <>New account <b>{name}</b> isn't assigned yet. It belongs to:</>}</span>
      {entities.map((e) => (
        <button key={e.id} className="btn !py-1 text-[12px]" onClick={() => update.mutate({ id: bankAccountId, entity_id: e.id })} data-testid={`assign-${e.slug}`}>
          <EntityDot color={e.color} /> {e.short_name}
        </button>
      ))}
    </div>
  );
}

function TagInput({ value, onChange }: { value: string[]; onChange: (v: string[]) => void }) {
  const all = useApi<any[]>("tags.list");
  const [text, setText] = useState("");
  const add = (t: string) => {
    const n = t.trim();
    if (!n || value.some((v) => v.toLowerCase() === n.toLowerCase())) return setText("");
    onChange([...value, n]);
    setText("");
  };
  const color = (n: string) => (all.data ?? []).find((t) => t.name.toLowerCase() === n.toLowerCase())?.color ?? "#6366f1";
  return (
    <div>
      <span className="label flex items-center gap-1.5"><Tag size={12} /> Tags <span className="font-normal tracking-normal text-slate-400 normal-case">for your own tracking, e.g. a project or trip</span></span>
      <div className="field flex flex-wrap items-center gap-1.5 !py-1">
        {value.map((t) => (
          <span key={t} className="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[12px] font-medium" style={{ background: `${color(t)}18`, color: color(t) }}>
            {t}
            <button onClick={() => onChange(value.filter((x) => x !== t))} aria-label={`Remove ${t}`}><X size={11} /></button>
          </span>
        ))}
        <input className="min-w-[120px] flex-1 bg-transparent py-0.5 outline-none" list="tag-options" value={text} placeholder={value.length ? "" : "Add a tag…"} data-testid="tag-input"
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === ",") {
              if (text.trim()) {
                e.preventDefault();
                e.stopPropagation();
                add(text);
              }
            } else if (e.key === "Backspace" && !text && value.length) onChange(value.slice(0, -1));
          }}
          onBlur={() => text.trim() && add(text)} />
        <datalist id="tag-options">{(all.data ?? []).map((t) => <option key={t.id} value={t.name} />)}</datalist>
      </div>
    </div>
  );
}

function UnmatchButton({ id }: { id: number }) {
  const unmatch = useAction("txns.unmatch");
  return (
    <button className="btn-ghost text-[12px]" onClick={() => unmatch.mutate({ id })}>
      <RotateCcw size={12} /> Unmatch
    </button>
  );
}

function AttachmentChip({ a }: { a: { id: number; filename: string; path: string } }) {
  const del = useAction("attachments.delete");
  return (
    <span className="inline-flex items-center gap-1.5 rounded-lg border border-line bg-slate-50 px-2 py-1 text-[12px]">
      <Paperclip size={12} className="text-slate-400" />
      <button className="max-w-[160px] truncate hover:underline" onClick={() => api("files.open", { path: a.path }).catch((e) => toast(e.message, "error"))}>{a.filename}</button>
      <button className="text-slate-400 hover:text-red-500" onClick={() => del.mutate({ id: a.id })} aria-label="Remove attachment"><Trash2 size={12} /></button>
    </span>
  );
}

export function NewClientModal({ open, onClose, entityId, onCreated }: { open: boolean; onClose: () => void; entityId: number; onCreated?: (c: Client) => void }) {
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [address, setAddress] = useState("");
  const [terms, setTerms] = useState("15");
  const save = useAction<any, Client>("clients.save", { success: "Client added" });
  return (
    <Modal open={open} onClose={onClose} title="New client" width={460}
      footer={<>
        <button className="btn" onClick={onClose}>Cancel</button>
        <button className="btn-primary" data-testid="client-save" onClick={() => save.mutate({ entity_id: entityId, name, email, address, terms_days: Number(terms) || 15 }, { onSuccess: (c) => { onCreated?.(c); setName(""); setEmail(""); setAddress(""); onClose(); } })}>Add client</button>
      </>}>
      <div className="flex flex-col gap-3">
        <Field label="Name"><input className="field" autoFocus value={name} onChange={(e) => setName(e.target.value)} data-testid="client-name" /></Field>
        <Field label="Billing email"><input className="field" value={email} onChange={(e) => setEmail(e.target.value)} data-testid="client-email" /></Field>
        <Field label="Address"><textarea className="field" rows={2} value={address} onChange={(e) => setAddress(e.target.value)} /></Field>
        <Field label="Payment terms (days)"><input className="field !w-24" value={terms} onChange={(e) => setTerms(e.target.value)} /></Field>
      </div>
    </Modal>
  );
}
