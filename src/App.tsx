import { useEffect, useState } from "react";
import { NavLink, Route, Routes, useNavigate } from "react-router-dom";
import { useQueryClient } from "@tanstack/react-query";
import {
  Home, Inbox as InboxIcon, List, PieChart, Landmark, Repeat, FileText, BarChart3, CheckSquare, CalendarDays, Sparkles, Settings as SettingsIcon, RefreshCw, BookOpen, AlertTriangle,
} from "lucide-react";
import { Toaster, toast } from "./components/Toast";
import { Confetti } from "./components/Confetti";
import { useApi, useBootstrap } from "./lib/hooks";
import { isTauri, onBackendEvent, syncNow } from "./lib/api";
import { ago } from "./lib/format";
import Dashboard from "./pages/Dashboard";
import Inbox from "./pages/Inbox";
import Transactions from "./pages/Transactions";
import Spending from "./pages/Spending";
import NetWorth from "./pages/NetWorth";
import Recurring from "./pages/Recurring";
import Invoices from "./pages/Invoices";
import Reports from "./pages/Reports";
import Books from "./pages/Books";
import Reconcile from "./pages/Reconcile";
import Calendar from "./pages/Calendar";
import Assistant from "./pages/Assistant";
import Settings from "./pages/Settings";

const NAV = [
  { to: "/", label: "Home", icon: Home, key: "1" },
  { to: "/inbox", label: "Inbox", icon: InboxIcon, key: "2" },
  { to: "/transactions", label: "Transactions", icon: List, key: "3" },
  { to: "/spending", label: "Spending", icon: PieChart, key: "4" },
  { to: "/net-worth", label: "Net worth", icon: Landmark, key: "5" },
  { to: "/recurring", label: "Recurring", icon: Repeat, key: "6" },
  { to: "/invoices", label: "Invoices", icon: FileText, key: "7" },
  { to: "/reports", label: "Reports", icon: BarChart3, key: "8" },
  { to: "/books", label: "Books", icon: BookOpen, key: "9" },
  { to: "/reconcile", label: "Reconcile", icon: CheckSquare },
  { to: "/calendar", label: "Calendar", icon: CalendarDays },
  { to: "/assistant", label: "Assistant", icon: Sparkles },
];

function SyncButton() {
  const qc = useQueryClient();
  const boot = useBootstrap();
  const [busy, setBusy] = useState(false);
  const items = useApi<any[]>("plaid.items");
  const errors = (items.data ?? []).filter((i) => i.error_code);
  const last = boot.data?.settings?.last_sync as string | undefined;
  const [, tick] = useState(0);
  useEffect(() => {
    const t = setInterval(() => tick((x) => x + 1), 30_000);
    return () => clearInterval(t);
  }, []);
  useEffect(() => {
    let off1 = () => {};
    let off2 = () => {};
    onBackendEvent("sync-started", () => setBusy(true)).then((f) => (off1 = f));
    onBackendEvent("synced", () => {
      setBusy(false);
      qc.invalidateQueries();
    }).then((f) => (off2 = f));
    return () => {
      off1();
      off2();
    };
  }, [qc]);
  const run = async () => {
    setBusy(true);
    try {
      const r = await syncNow();
      const added = (r.items ?? []).reduce((s: number, i: any) => s + (i.added ?? 0), 0);
      const failed = (r.items ?? []).filter((i: any) => i.ok === false && i.error);
      toast(`Synced · ${added} new transaction${added === 1 ? "" : "s"}${failed.length ? ` · ${failed.length} connection needs attention` : ""}`, failed.length ? "info" : "success");
    } catch (e: any) {
      toast(e.message, "error");
    } finally {
      setBusy(false);
      qc.invalidateQueries();
    }
  };
  return (
    <div className="px-3 pb-3">
      {errors.length > 0 && (
        <NavLink to="/settings" className="mb-2 flex items-center gap-2 rounded-lg bg-amber-50 px-2.5 py-1.5 text-[12px] font-medium text-amber-800">
          <AlertTriangle size={13} /> {errors.length} connection{errors.length > 1 ? "s need" : " needs"} attention
        </NavLink>
      )}
      <button onClick={run} disabled={busy} data-testid="sync-now" className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-[12px] text-slate-500 transition hover:bg-black/5">
        <RefreshCw size={13} className={busy ? "animate-spin" : ""} />
        <span>{busy ? "Syncing…" : `Synced ${ago(last)}`}</span>
      </button>
    </div>
  );
}

export default function App() {
  const boot = useBootstrap();
  const nav = useNavigate();
  const inbox = boot.data?.inbox.total ?? 0;

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (!e.metaKey || e.shiftKey || e.altKey) return;
      const item = NAV.find((n) => n.key === e.key);
      if (item) {
        e.preventDefault();
        nav(item.to);
      } else if (e.key === ",") {
        e.preventDefault();
        nav("/settings");
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [nav]);

  return (
    <div className="flex h-full">
      <aside className="flex w-[218px] shrink-0 flex-col border-r border-line bg-[#eef0f4]/80 backdrop-blur">
        <div data-tauri-drag-region className={`flex items-center gap-2 px-5 ${isTauri ? "pt-11" : "pt-5"} pb-4`}>
          <img src="/logo.png" alt="" className="h-6 w-6" draggable={false} />
          <span data-tauri-drag-region className="text-[15px] font-bold tracking-tight">Ledger</span>
        </div>
        <nav className="flex flex-1 flex-col gap-0.5 overflow-y-auto px-3">
          {NAV.map((n) => (
            <NavLink
              key={n.to}
              to={n.to}
              end={n.to === "/"}
              className={({ isActive }) =>
                `group flex items-center gap-2.5 rounded-lg px-2.5 py-[7px] text-[13px] font-medium transition ${isActive ? "bg-white text-slate-900 shadow-sm" : "text-slate-600 hover:bg-black/5"}`
              }
            >
              <n.icon size={16} strokeWidth={2} className="text-slate-500" />
              <span className="flex-1">{n.label}</span>
              {n.to === "/inbox" && inbox > 0 && (
                <span data-testid="inbox-badge" className="tabular rounded-full bg-indigo-600 px-1.5 py-px text-[11px] font-semibold text-white">
                  {inbox}
                </span>
              )}
            </NavLink>
          ))}
          <div className="my-2 border-t border-black/5" />
          <NavLink to="/settings" className={({ isActive }) => `flex items-center gap-2.5 rounded-lg px-2.5 py-[7px] text-[13px] font-medium transition ${isActive ? "bg-white text-slate-900 shadow-sm" : "text-slate-600 hover:bg-black/5"}`}>
            <SettingsIcon size={16} className="text-slate-500" />
            Settings
          </NavLink>
        </nav>
        <SyncButton />
      </aside>
      <main className="relative min-w-0 flex-1 overflow-y-auto">
        {isTauri && <div data-tauri-drag-region className="absolute inset-x-0 top-0 z-10 h-7" />}
        <Routes>
          <Route path="/" element={<Dashboard />} />
          <Route path="/inbox" element={<Inbox />} />
          <Route path="/transactions" element={<Transactions />} />
          <Route path="/spending" element={<Spending />} />
          <Route path="/net-worth" element={<NetWorth />} />
          <Route path="/recurring" element={<Recurring />} />
          <Route path="/invoices" element={<Invoices />} />
          <Route path="/reports" element={<Reports />} />
          <Route path="/books" element={<Books />} />
          <Route path="/reconcile" element={<Reconcile />} />
          <Route path="/calendar" element={<Calendar />} />
          <Route path="/assistant" element={<Assistant />} />
          <Route path="/settings" element={<Settings />} />
        </Routes>
      </main>
      <Toaster />
      <Confetti />
    </div>
  );
}
