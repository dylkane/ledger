import { useState } from "react";
import { Check, ChevronLeft, ChevronRight, Plus, Trash2 } from "lucide-react";
import { useAction, useApi, useEntities, useToday } from "../lib/hooks";
import { addMonths, date, money, money0, monthLabel, monthRange } from "../lib/format";
import { EntityChip, EntityDot, Field, Modal, PageHeader } from "../components/ui";

export default function Calendar() {
  const today = useToday();
  const entities = useEntities();
  const emap = Object.fromEntries(entities.map((e) => [e.id, e]));
  const [ym, setYm] = useState(today.slice(0, 7));
  const [first, last] = monthRange(ym);
  const occ = useApi<any[]>("calendar.occurrences", { start: first, end: last });
  const upcoming = useApi<any[]>("calendar.upcoming", { days: 120 });
  const done = useAction("calendar.done");
  const [edit, setEdit] = useState<any | null>(null);
  const events = useApi<any[]>("calendar.events");

  const startDow = new Date(`${first}T00:00`).getDay();
  const days = Number(last.slice(8));
  const cells = Array.from({ length: Math.ceil((startDow + days) / 7) * 7 }, (_, i) => i - startDow + 1);
  const byDay: Record<number, any[]> = {};
  for (const o of occ.data ?? []) (byDay[Number(o.date.slice(8))] ??= []).push(o);

  return (
    <div className="pb-10">
      <PageHeader title="Calendar" subtitle="Tax deadlines, reminders, and recurring bills (upcoming in gray, paid in green). Deadlines send a Mac notification as they approach.">
        <button className="btn-primary" onClick={() => setEdit({ title: "", rule: "once", date: today, remind_days: 7, dates: [] })} data-testid="add-event"><Plus size={14} /> Add reminder</button>
      </PageHeader>
      <div className="grid grid-cols-12 gap-5 px-8">
        <div className="card col-span-8 p-5">
          <div className="mb-3 flex items-center gap-2">
            <button className="btn-ghost p-1.5" onClick={() => setYm(addMonths(ym, -1))} aria-label="Previous month"><ChevronLeft size={16} /></button>
            <div className="w-40 text-center text-[15px] font-semibold">{monthLabel(ym, true)}</div>
            <button className="btn-ghost p-1.5" onClick={() => setYm(addMonths(ym, 1))} aria-label="Next month"><ChevronRight size={16} /></button>
          </div>
          <div className="grid grid-cols-7 gap-px overflow-hidden rounded-xl border border-line bg-line">
            {["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].map((d) => <div key={d} className="bg-slate-50 py-1.5 text-center text-[11px] font-semibold text-slate-500">{d}</div>)}
            {cells.map((d, i) => {
              const iso = d >= 1 && d <= days ? `${ym}-${String(d).padStart(2, "0")}` : null;
              return (
                <div key={i} className={`min-h-[86px] bg-white p-1.5 ${!iso ? "bg-slate-50/60" : ""}`}>
                  {iso && <div className={`mb-1 text-[11.5px] font-semibold ${iso === today ? "flex h-5 w-5 items-center justify-center rounded-full bg-indigo-600 text-white" : "text-slate-400"}`}>{d}</div>}
                  {(byDay[d] ?? []).map((o, j) => (
                    <div key={j} title={o.note ?? (o.amount != null ? `${o.title} · ${money(o.amount)}` : "")} data-testid={`cal-${o.kind ?? "event"}`}
                      className={`mb-0.5 truncate rounded px-1 py-0.5 text-[10.5px] font-medium ${
                        o.kind === "paid" ? "bg-emerald-50 text-emerald-700" : o.kind === "bill" ? "bg-slate-100 text-slate-700" : o.done ? "bg-slate-100 text-slate-400 line-through" : o.overdue ? "bg-red-50 text-red-700" : "bg-indigo-50 text-indigo-800"}`}>
                      {o.kind === "paid" ? "✓ " : ""}{o.amount != null ? `${money0(o.amount)} ` : ""}{o.title}
                    </div>
                  ))}
                </div>
              );
            })}
          </div>
        </div>
        <div className="col-span-4 flex flex-col gap-5">
          <div className="card p-5">
            <div className="mb-3 text-[13px] font-semibold text-slate-500">Up next</div>
            {(upcoming.data ?? []).slice(0, 12).map((o, i) => (
              <div key={`${o.event_id ?? `r${o.recurring_id}`}-${o.date}-${i}`} className="flex items-start gap-3 border-b border-slate-100 py-2 last:border-0" data-testid="upcoming-item">
                {o.event_id != null ? (
                  <button onClick={() => done.mutate({ event_id: o.event_id, occurrence: o.date, done: true })} className="mt-0.5 flex h-4.5 w-4.5 shrink-0 items-center justify-center rounded-md border border-slate-300 hover:border-emerald-500 hover:bg-emerald-50" aria-label="Mark done" data-testid="mark-done"><Check size={11} className="text-transparent hover:text-emerald-600" /></button>
                ) : (
                  <span className="mt-0.5 flex h-4.5 w-4.5 shrink-0 items-center justify-center rounded-md bg-slate-100 text-[10px] font-bold text-slate-500" title="Recurring bill">$</span>
                )}
                <div className="min-w-0 flex-1">
                  <div className="text-[13px] font-medium">{o.title}{o.amount != null && <span className="tabular ml-1.5 text-slate-500">{money(o.amount)}</span>}</div>
                  <div className={`text-[11.5px] ${o.overdue ? "text-red-600" : "text-slate-400"}`}>{date(o.date, { year: true })} · {o.overdue ? "overdue" : o.days_away === 0 ? "today" : `in ${o.days_away} days`}</div>
                </div>
                {o.entity_id && <EntityChip e={emap[o.entity_id]} />}
              </div>
            ))}
          </div>
          <div className="card p-5">
            <div className="mb-2 text-[13px] font-semibold text-slate-500">All reminders</div>
            {(events.data ?? []).map((e) => (
              <button key={e.id} onClick={() => setEdit(e)} className="flex w-full items-center gap-2 rounded-lg px-1 py-1.5 text-left text-[12.5px] hover:bg-slate-50">
                <EntityDot color={e.entity_id ? emap[e.entity_id]?.color : "#cbd5e1"} />
                <span className="flex-1 truncate">{e.title}</span>
                <span className="text-[11px] text-slate-400">{e.rule === "monthly" ? `Monthly · ${e.day}th` : e.rule === "once" ? date(e.date) : (e.dates ?? []).map((d: string) => date(`2000-${d}`)).join(", ")}</span>
              </button>
            ))}
          </div>
        </div>
      </div>
      {edit && <EventModal ev={edit} onClose={() => setEdit(null)} />}
    </div>
  );
}

function EventModal({ ev, onClose }: { ev: any; onClose: () => void }) {
  const entities = useEntities();
  const [v, setV] = useState({ ...ev, datesText: (ev.dates ?? []).join(", ") });
  const save = useAction("calendar.save", { success: "Saved" });
  const del = useAction("calendar.delete", { success: "Removed" });
  return (
    <Modal open onClose={onClose} title={ev.id ? "Edit reminder" : "Add reminder"}
      footer={<>
        {ev.id && <button className="btn-danger mr-auto" onClick={() => del.mutate({ id: ev.id }, { onSuccess: onClose })}><Trash2 size={13} /> Delete</button>}
        <button className="btn" onClick={onClose}>Cancel</button>
        <button className="btn-primary" data-testid="event-save" onClick={() => save.mutate({ ...v, dates: v.rule === "yearly" ? v.datesText.split(",").map((s: string) => s.trim()).filter(Boolean) : undefined }, { onSuccess: onClose })}>Save</button>
      </>}>
      <div className="grid grid-cols-2 gap-3">
        <div className="col-span-2"><Field label="Title"><input className="field" autoFocus value={v.title} onChange={(e) => setV({ ...v, title: e.target.value })} data-testid="event-title" /></Field></div>
        <Field label="Repeats">
          <select className="field" value={v.rule} onChange={(e) => setV({ ...v, rule: e.target.value })}>
            <option value="once">Once</option><option value="monthly">Monthly</option><option value="yearly">Yearly</option>
          </select>
        </Field>
        {v.rule === "once" && <Field label="Date"><input type="date" className="field" value={v.date ?? ""} onChange={(e) => setV({ ...v, date: e.target.value })} data-testid="event-date" /></Field>}
        {v.rule === "monthly" && <Field label="Day of month"><input className="field" value={v.day ?? ""} onChange={(e) => setV({ ...v, day: Number(e.target.value) || null })} /></Field>}
        {v.rule === "yearly" && <Field label="Dates (MM-DD, comma separated)"><input className="field" value={v.datesText} onChange={(e) => setV({ ...v, datesText: e.target.value })} placeholder="04-15, 06-15" /></Field>}
        <Field label="For">
          <select className="field" value={v.entity_id ?? ""} onChange={(e) => setV({ ...v, entity_id: e.target.value ? Number(e.target.value) : null })}>
            <option value="">Everyone</option>
            {entities.map((e) => <option key={e.id} value={e.id}>{e.short_name}</option>)}
          </select>
        </Field>
        <Field label="Notify days before"><input className="field" value={v.remind_days} onChange={(e) => setV({ ...v, remind_days: Number(e.target.value) || 0 })} /></Field>
        <div className="col-span-2"><Field label="Note"><textarea className="field" rows={2} value={v.note ?? ""} onChange={(e) => setV({ ...v, note: e.target.value })} /></Field></div>
      </div>
    </Modal>
  );
}
