import { useEffect, useState } from "react";
import { CheckCircle2, AlertTriangle, Info } from "lucide-react";

type Kind = "success" | "error" | "info";
interface Item {
  id: number;
  text: string;
  kind: Kind;
}

let push: (t: Item) => void = () => {};
let seq = 0;

export function toast(text: string, kind: Kind = "info") {
  push({ id: ++seq, text, kind });
}

export function Toaster() {
  const [items, setItems] = useState<Item[]>([]);
  useEffect(() => {
    push = (t) => {
      setItems((xs) => [...xs, t]);
      setTimeout(() => setItems((xs) => xs.filter((x) => x.id !== t.id)), t.kind === "error" ? 7000 : 3200);
    };
  }, []);
  return (
    <div className="pointer-events-none fixed right-5 bottom-5 z-[100] flex w-[380px] flex-col gap-2">
      {items.map((t) => (
        <div
          key={t.id}
          role={t.kind === "error" ? "alert" : "status"}
          data-testid={`toast-${t.kind}`}
          className={`pop-in pointer-events-auto flex items-start gap-2.5 rounded-xl border px-3.5 py-2.5 text-[13px] shadow-lg ${
            t.kind === "error" ? "border-red-200 bg-red-50 text-red-800" : t.kind === "success" ? "border-emerald-200 bg-white text-slate-800" : "border-line bg-white text-slate-800"
          }`}
        >
          {t.kind === "error" ? <AlertTriangle size={16} className="mt-0.5 shrink-0" /> : t.kind === "success" ? <CheckCircle2 size={16} className="mt-0.5 shrink-0 text-emerald-600" /> : <Info size={16} className="mt-0.5 shrink-0 text-indigo-500" />}
          <span className="selectable">{t.text}</span>
        </div>
      ))}
    </div>
  );
}
