import { Link } from "react-router-dom";
import { AlertTriangle, ArrowRight, CalendarDays, Flame, Inbox, Repeat, FileText, TrendingDown, TrendingUp } from "lucide-react";
import { useApi, useBootstrap, useEntityMap } from "../lib/hooks";
import { compact, date, money, money0 } from "../lib/format";
import { Donut, LineChart, TrendBars, shade } from "../components/charts";
import { Badge, EntityChip, Loading } from "../components/ui";
import { AssignAccount } from "../components/LabelPanel";

const accountLabel = (a: any) => `${a.institution} ${a.nickname || a.name}${a.mask ? ` ••${a.mask}` : ""} (${a.subtype ?? a.type})`;

export default function Dashboard() {
  const dash = useApi<any>("dashboard");
  const entities = useEntityMap();
  const name = ((useBootstrap().data?.settings?.user_name as string | undefined) ?? "").trim();
  if (!dash.data) return <Loading />;
  const d = dash.data;
  const hour = new Date().getHours();
  const greeting = hour < 12 ? "Good morning" : hour < 18 ? "Good afternoon" : "Good evening";
  const groups = (d.this_month.groups as any[]).slice(0, 8);
  const byEntityIdx: Record<number, number> = {};
  const slices = groups.map((g) => {
    const i = (byEntityIdx[g.entity_id] = (byEntityIdx[g.entity_id] ?? -1) + 1);
    return { key: `${g.entity_id}-${g.group}`, label: `${g.group}`, sub: g.entity_short, value: g.amount, color: shade(g.entity_color, i) };
  });
  const delta = d.this_month.total - d.last_month.total;

  return (
    <div className="px-8 pt-8 pb-10">
      <div className="mb-6 flex items-end justify-between">
        <div>
          <div className="text-[13px] font-medium text-slate-500">{new Date().toLocaleDateString("en-US", { weekday: "long", month: "long", day: "numeric" })}</div>
          <h1 className="text-[26px] font-bold tracking-tight">{name ? `${greeting}, ${name}` : greeting}</h1>
        </div>
      </div>

      {(d.unassigned_accounts ?? []).length > 0 && (
        <div className="mb-5 rounded-xl border border-amber-200 bg-amber-50/60 p-3" data-testid="unassigned-accounts">
          <div className="mb-2 px-1 text-[13px] font-semibold text-amber-900">New accounts from Plaid: which books do they belong to?</div>
          <div className="flex flex-col gap-1.5">
            {d.unassigned_accounts.map((a: any) => <AssignAccount key={a.id} compact bankAccountId={a.id} name={accountLabel(a)} />)}
          </div>
        </div>
      )}
      {(d.connection_errors.length > 0 || d.bank_mismatches.length > 0 || d.retirement_alerts?.length > 0) && (
        <div className="mb-5 flex flex-col gap-2">
          {(d.retirement_alerts ?? []).map((r: any) => (
            <Link key={r.bank_account_id} to="/reports" className="flex items-center gap-3 rounded-xl border border-red-200 bg-red-50 px-4 py-2.5 text-[13px] text-red-800" data-testid="ira-alert">
              <AlertTriangle size={16} />
              <span className="flex-1"><b>{r.name}</b>{r.owner ? ` (${r.owner})` : ""}: {money0(r.total)} contributed this year, on pace for <b>{money0(r.projected)}</b>, above the {money0(r.limit)} IRA limit. Lower or pause the recurring deposit before year-end.</span>
            </Link>
          ))}
          {d.connection_errors.map((c: any) => (
            <Link key={c.item_id} to="/settings" className="flex items-center gap-3 rounded-xl border border-amber-200 bg-amber-50 px-4 py-2.5 text-[13px] text-amber-900">
              <AlertTriangle size={16} />
              <span className="flex-1"><b>{c.institution}</b> connection needs attention: {c.error_message}</span>
              <span className="font-semibold">Fix <ArrowRight size={13} className="inline" /></span>
            </Link>
          ))}
          {d.bank_mismatches.map((m: any) => (
            <Link key={m.bank_account_id} to="/reconcile" className="flex items-center gap-3 rounded-xl border border-red-200 bg-red-50 px-4 py-2.5 text-[13px] text-red-800">
              <AlertTriangle size={16} />
              <span className="flex-1"><b>{m.name}</b>: Plaid's balance and your transactions differ by {money(m.difference)}, more than recent activity explains. Reconcile against the statement to find what's missing.</span>
            </Link>
          ))}
        </div>
      )}

      <div className="grid grid-cols-12 gap-5">
        <Link to="/inbox" className="card col-span-4 flex flex-col justify-between p-5 transition hover:shadow-md" data-testid="home-inbox">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-[13px] font-semibold text-slate-500"><Inbox size={15} /> To label</div>
            {d.streak.streak > 0 && (
              <span className="flex items-center gap-1 rounded-full bg-orange-50 px-2 py-0.5 text-[12px] font-semibold text-orange-600"><Flame size={13} /> {d.streak.streak}-day streak</span>
            )}
          </div>
          <div className="mt-3 flex items-end justify-between">
            <div className="tabular text-[40px] leading-none font-bold tracking-tight">{d.inbox.total}</div>
            <div className="text-right text-[12px] text-slate-500">{d.streak.labeled_week} labeled this week<br />{d.streak.inbox_zero_days} inbox-zero days</div>
          </div>
          <div className="mt-4 flex h-2 overflow-hidden rounded-full bg-slate-100">
            {Object.entries(d.inbox.by_entity as Record<string, number>).map(([eid, n]) => (
              <div key={eid} style={{ width: `${(n / Math.max(1, d.inbox.total)) * 100}%`, background: entities[Number(eid)]?.color ?? "#94a3b8" }} />
            ))}
          </div>
        </Link>

        <Link to="/spending" className="card col-span-5 flex gap-5 p-5 transition hover:shadow-md">
          <Donut slices={slices} size={150} thickness={20} center={<><div className="text-[11px] font-medium text-slate-400">This month</div><div className="tabular text-[17px] font-bold">{compact(d.this_month.total)}</div></>} />
          <div className="min-w-0 flex-1">
            <div className="text-[13px] font-semibold text-slate-500">Spending this month</div>
            <div className={`mt-1 flex items-center gap-1 text-[12px] font-medium ${delta > 0 ? "text-red-600" : "text-emerald-600"}`}>
              {delta > 0 ? <TrendingUp size={13} /> : <TrendingDown size={13} />} {money0(Math.abs(delta))} {delta > 0 ? "more" : "less"} than all of last month
            </div>
            <div className="mt-3 flex flex-col gap-1.5">
              {slices.slice(0, 5).map((s) => (
                <div key={s.key} className="flex items-center gap-2 text-[12.5px]">
                  <span className="h-2 w-2 rounded-sm" style={{ background: s.color }} />
                  <span className="flex-1 truncate text-slate-600">{s.label} <span className="text-slate-400">· {s.sub}</span></span>
                  <span className="tabular font-semibold">{money0(s.value)}</span>
                </div>
              ))}
            </div>
          </div>
        </Link>

        <Link to="/net-worth" className="card col-span-3 flex flex-col p-5 transition hover:shadow-md">
          <div className="text-[13px] font-semibold text-slate-500">Net worth</div>
          <div className="tabular mt-1 text-[28px] font-bold tracking-tight" data-testid="home-networth">{money0(d.net_worth)}</div>
          <div className="mt-auto pt-2"><LineChart points={d.net_worth_history} height={70} color="#0d9488" /></div>
        </Link>

        <div className="card col-span-7 p-5">
          <div className="mb-4 flex items-center justify-between">
            <div className="text-[13px] font-semibold text-slate-500">Income vs spending · last 6 months (labeled)</div>
            <div className="flex gap-3 text-[11.5px] text-slate-500">
              <span className="flex items-center gap-1"><span className="h-2 w-2 rounded-sm bg-emerald-400" /> In</span>
              <span className="flex items-center gap-1"><span className="h-2 w-2 rounded-sm bg-indigo-400" /> Out</span>
            </div>
          </div>
          <TrendBars data={d.trend} />
        </div>

        <div className="card col-span-5 p-5">
          <Link to="/calendar" className="mb-3 flex items-center gap-2 text-[13px] font-semibold text-slate-500"><CalendarDays size={15} /> Coming up</Link>
          <div className="flex flex-col gap-1">
            {(d.upcoming as any[]).slice(0, 5).map((u, i) => (
              <div key={`${u.event_id ?? u.recurring_id}-${u.date}-${i}`} className="flex items-center gap-3 rounded-lg px-1 py-1.5">
                <div className={`w-12 shrink-0 rounded-lg py-1 text-center ${u.overdue ? "bg-red-50 text-red-600" : u.days_away <= 7 ? "bg-amber-50 text-amber-700" : "bg-slate-50 text-slate-600"}`}>
                  <div className="text-[10px] font-semibold uppercase">{date(u.date).split(" ")[0]}</div>
                  <div className="text-[15px] leading-tight font-bold">{date(u.date).split(" ")[1]}</div>
                </div>
                <div className="min-w-0 flex-1">
                  <div className="truncate text-[13px] font-medium">{u.title}{u.amount != null && <span className="tabular ml-1.5 font-normal text-slate-500">{money(u.amount)}</span>}</div>
                  <div className="text-[11.5px] text-slate-400">{u.overdue ? "Overdue" : u.days_away === 0 ? "Today" : `In ${u.days_away} days`}</div>
                </div>
                {u.entity_id && <EntityChip e={entities[u.entity_id]} />}
              </div>
            ))}
            {d.upcoming.length === 0 && <div className="py-4 text-center text-[12.5px] text-slate-400">Nothing due in the next 30 days.</div>}
          </div>
        </div>

        <Link to="/recurring" className="card col-span-6 p-5 transition hover:shadow-md">
          <div className="mb-3 flex items-center gap-2 text-[13px] font-semibold text-slate-500"><Repeat size={15} /> Recurring due soon</div>
          {(d.recurring_due as any[]).length === 0 ? <div className="py-3 text-[12.5px] text-slate-400">Nothing due this week. Mark charges as recurring while labeling and they show up here.</div> : (
            <div className="flex flex-col gap-1.5">
              {(d.recurring_due as any[]).slice(0, 5).map((r) => (
                <div key={r.id} className="flex items-center gap-2 text-[13px]">
                  <span className="flex-1 truncate font-medium">{r.name}</span>
                  {r.status === "late" ? <Badge tone="red">Late</Badge> : <Badge tone="amber">{date(r.next_due)}</Badge>}
                  <span className="tabular w-20 text-right font-semibold">{money(r.amount)}</span>
                </div>
              ))}
            </div>
          )}
        </Link>

        <Link to="/invoices" className="card col-span-6 grid grid-cols-2 gap-4 p-5 transition hover:shadow-md">
          <div>
            <div className="flex items-center gap-2 text-[13px] font-semibold text-slate-500"><FileText size={15} /> Open invoices</div>
            <div className="tabular mt-2 text-[24px] font-bold">{money0(d.open_invoices.total)}</div>
            <div className="text-[12px] text-slate-500">{d.open_invoices.count} awaiting payment</div>
          </div>
          <div>
            <div className="text-[13px] font-semibold text-slate-500">Unbilled pass-through costs</div>
            <div className="tabular mt-2 text-[24px] font-bold">{money0(d.unbilled_total)}</div>
            <div className="text-[12px] text-slate-500">Ready to add to invoices</div>
          </div>
        </Link>
      </div>
    </div>
  );
}
