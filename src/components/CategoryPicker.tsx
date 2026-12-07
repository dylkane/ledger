import { useEffect, useMemo, useRef, useState } from "react";
import { ChevronDown, Search } from "lucide-react";
import type { LedgerAccount } from "../lib/types";

/** Searchable category dropdown grouped by the chart's group names. Type to filter, ↑↓ + Enter to pick. */
export function CategoryPicker({ accounts, value, onChange, placeholder = "Pick a category", autoFocus, typeahead, testId }: {
  accounts: LedgerAccount[];
  value: number | null;
  onChange: (id: number) => void;
  placeholder?: string;
  autoFocus?: boolean;
  /** Typing a letter anywhere on the page opens this picker with that letter. */
  typeahead?: boolean;
  testId?: string;
}) {
  const [open, setOpen] = useState(false);
  const [listVisible, setListVisible] = useState(false);
  const [q, setQ] = useState("");
  const [hi, setHi] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const boxRef = useRef<HTMLDivElement>(null);
  const selected = accounts.find((a) => a.id === value);

  const filtered = useMemo(() => {
    const s = q.trim().toLowerCase();
    return accounts.filter((a) => a.active && (!s || a.name.toLowerCase().includes(s) || (a.group_name ?? "").toLowerCase().includes(s) || a.number.startsWith(s)));
  }, [accounts, q]);

  const groups = useMemo(() => {
    const m = new Map<string, LedgerAccount[]>();
    for (const a of filtered) {
      const g = a.group_name ?? "Other";
      m.set(g, [...(m.get(g) ?? []), a]);
    }
    return [...m.entries()];
  }, [filtered]);
  const flat = groups.flatMap(([, xs]) => xs);

  useEffect(() => setHi(0), [q]);
  useEffect(() => {
    if (autoFocus) {
      setOpen(true);
      setListVisible(false);
      setTimeout(() => inputRef.current?.focus(), 0);
    }
  }, [autoFocus]);
  useEffect(() => {
    if (!typeahead || open) return;
    const h = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || e.metaKey || e.ctrlKey || e.altKey) return;
      if (document.querySelector('[role="dialog"]')) return;
      if (e.key.length === 1 && /[a-z]/i.test(e.key)) {
        e.preventDefault();
        setOpen(true);
        setListVisible(true);
        setQ(e.key);
        setTimeout(() => inputRef.current?.focus(), 0);
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [typeahead, open]);
  useEffect(() => {
    if (!open) return;
    const h = (e: MouseEvent) => {
      if (!boxRef.current?.contains(e.target as Node)) setOpen(false);
    };
    window.addEventListener("mousedown", h);
    return () => window.removeEventListener("mousedown", h);
  }, [open]);
  useEffect(() => {
    if (open) boxRef.current?.querySelector(`[data-idx="${hi}"]`)?.scrollIntoView({ block: "nearest" });
  }, [hi, open]);

  const pick = (a: LedgerAccount) => {
    onChange(a.id);
    setOpen(false);
    setListVisible(false);
    setQ("");
  };

  return (
    <div className="relative" ref={boxRef}>
      {!open ? (
        <button
          type="button"
          data-testid={testId}
          className="field flex items-center justify-between text-left"
          onClick={() => {
            setOpen(true);
            setListVisible(true);
            setTimeout(() => inputRef.current?.focus(), 0);
          }}
        >
          <span className={selected ? "font-medium text-slate-800" : "text-slate-400"}>{selected ? selected.name : placeholder}</span>
          <ChevronDown size={14} className="text-slate-400" />
        </button>
      ) : (
        <div className="field flex items-center gap-2 !py-1">
          <Search size={14} className="text-slate-400" />
          <input
            ref={inputRef}
            data-testid={testId ? `${testId}-search` : undefined}
            className="w-full bg-transparent py-0.5 outline-none"
            placeholder="Search categories…"
            value={q}
            onChange={(e) => {
              setQ(e.target.value);
              setListVisible(true);
            }}
            onMouseDown={() => setListVisible(true)}
            onKeyDown={(e) => {
              if (e.key === "ArrowDown") {
                e.preventDefault();
                if (!listVisible) {
                  setListVisible(true);
                  return;
                }
                setHi((h) => Math.min(flat.length - 1, h + 1));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setHi((h) => Math.max(0, h - 1));
              } else if (e.key === "Enter") {
                if (!listVisible) return;
                e.preventDefault();
                e.stopPropagation();
                if (flat[hi]) pick(flat[hi]);
              } else if (e.key === "Escape") {
                e.stopPropagation();
                setOpen(false);
                setListVisible(false);
              }
              e.stopPropagation();
            }}
          />
        </div>
      )}
      {open && listVisible && (
        <div className="pop-in absolute z-40 mt-1 max-h-80 w-full overflow-y-auto rounded-xl border border-line bg-white p-1 shadow-xl" role="listbox">
          {flat.length === 0 && <div className="px-3 py-4 text-center text-[12.5px] text-slate-400">No matching category</div>}
          {groups.map(([g, xs]) => (
            <div key={g}>
              <div className="px-2.5 pt-2 pb-1 text-[10.5px] font-semibold tracking-wider text-slate-400 uppercase">{g}</div>
              {xs.map((a) => {
                const idx = flat.indexOf(a);
                return (
                  <div
                    key={a.id}
                    role="option"
                    aria-selected={a.id === value}
                    data-idx={idx}
                    onMouseEnter={() => setHi(idx)}
                    onMouseDown={(e) => {
                      e.preventDefault();
                      pick(a);
                    }}
                    className={`flex cursor-pointer items-center justify-between rounded-lg px-2.5 py-1.5 text-[13px] ${idx === hi ? "bg-indigo-50 text-indigo-900" : "text-slate-700"}`}
                  >
                    <span>{a.name}</span>
                    {a.tax_line && <span className="ml-3 truncate text-[10.5px] text-slate-400">{a.tax_line.replace(/^.*?: /, "")}</span>}
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
