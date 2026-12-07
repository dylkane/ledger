import { useEffect, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { ArrowUp, FileText, MessageSquarePlus, Pencil, Sparkles, Trash2, Upload, Wrench } from "lucide-react";
import { api, fileToBase64 } from "../lib/api";
import { useAction, useApi, useBootstrap } from "../lib/hooks";
import { Field, Modal, Spinner } from "../components/ui";
import { toast } from "../components/Toast";

const STARTERS = [
  "How much did we spend on food (groceries + restaurants) per month this year?",
  "For my business: what's net income so far this year, and how much have I taken as distributions vs salary?",
  "What tax credits or deductions should we make sure we're getting?",
  "Looking at our monthly cash flow, how much could we save or invest each month?",
];

export default function Assistant() {
  const boot = useBootstrap();
  const threads = useApi<any[]>("ai.threads");
  const docs = useApi<any[]>("docs.list");
  const [threadId, setThreadId] = useState<number | null>(null);
  const thread = useApi<any>("ai.thread", { id: threadId }, { enabled: threadId != null });
  const [msg, setMsg] = useState("");
  const [pending, setPending] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [profileOpen, setProfileOpen] = useState(false);
  const scroller = useRef<HTMLDivElement>(null);
  const delThread = useAction("ai.delete_thread");
  const hasKey = boot.data?.settings?.has_anthropic;

  useEffect(() => {
    scroller.current?.scrollTo({ top: scroller.current.scrollHeight, behavior: "smooth" });
  }, [thread.data, pending]);

  const send = async (text = msg) => {
    if (!text.trim() || busy) return;
    setBusy(true);
    setPending(text);
    setMsg("");
    try {
      const r = await api<any>("ai.ask", { thread_id: threadId, message: text });
      setThreadId(r.id);
      thread.refetch();
      threads.refetch();
    } catch (e: any) {
      toast(e.message, "error");
      setMsg(text);
    } finally {
      setBusy(false);
      setPending(null);
    }
  };

  const upload = async (files: FileList | null) => {
    if (!files) return;
    for (const f of Array.from(files)) {
      try {
        const r = await api<any>("docs.add", { filename: f.name, mime: f.type, data_base64: await fileToBase64(f) });
        toast(r.text_chars > 0 ? `Added ${f.name} (${Math.round(r.text_chars / 1000)}k characters of text)` : `Added ${f.name}, but no text could be read (scanned image?)`, r.text_chars > 0 ? "success" : "info");
      } catch (e: any) {
        toast(e.message, "error");
      }
    }
    docs.refetch();
  };

  const messages = thread.data?.messages ?? [];
  return (
    <div className="flex h-full">
      <div className="flex w-[280px] shrink-0 flex-col border-r border-line bg-white">
        <div className="px-4 pt-6 pb-3">
          <button className="btn w-full" onClick={() => setThreadId(null)} data-testid="new-chat"><MessageSquarePlus size={14} /> New conversation</button>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto px-2">
          {(threads.data ?? []).map((t) => (
            <div key={t.id} className={`group flex items-center rounded-lg ${threadId === t.id ? "bg-slate-100" : "hover:bg-slate-50"}`}>
              <button className="min-w-0 flex-1 truncate px-2.5 py-1.5 text-left text-[12.5px]" onClick={() => setThreadId(t.id)}>{t.title}</button>
              <button className="btn-ghost mr-1 p-1 opacity-0 group-hover:opacity-100" onClick={() => delThread.mutate({ id: t.id }, { onSuccess: () => threadId === t.id && setThreadId(null) })} aria-label="Delete conversation"><Trash2 size={12} /></button>
            </div>
          ))}
        </div>
        <div className="border-t border-line p-4">
          <div className="mb-2 flex items-center justify-between">
            <span className="label !mb-0">Context</span>
            <button className="btn-ghost text-[12px]" onClick={() => setProfileOpen(true)} data-testid="edit-profile"><Pencil size={12} /> Profile</button>
          </div>
          <div className="mb-2 max-h-48 overflow-y-auto">
            {(docs.data ?? []).map((d) => <DocRow key={d.id} d={d} />)}
            {(docs.data ?? []).length === 0 && <div className="text-[12px] text-slate-400">Drop tax returns, 1099s, K-1s here. Their text is sent with each question.</div>}
          </div>
          <label className="btn w-full cursor-pointer" onDragOver={(e) => e.preventDefault()} onDrop={(e) => { e.preventDefault(); upload(e.dataTransfer.files); }}>
            <Upload size={13} /> Add documents
            <input type="file" multiple className="hidden" accept=".pdf,.txt,.csv,.md" onChange={(e) => upload(e.target.files)} data-testid="doc-input" />
          </label>
        </div>
      </div>

      <div className="flex min-w-0 flex-1 flex-col">
        <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto px-10 pt-8 pb-4">
          {!hasKey && <div className="mx-auto mb-4 max-w-2xl rounded-xl bg-amber-50 px-4 py-3 text-[13px] text-amber-800">Add your Anthropic API key in Settings to use the assistant.</div>}
          {messages.length === 0 && !pending ? (
            <div className="mx-auto mt-10 max-w-2xl text-center">
              <Sparkles size={34} className="mx-auto text-indigo-400" />
              <h2 className="mt-3 text-[20px] font-bold">Ask about your money</h2>
              <p className="mt-1 text-[13px] text-slate-500">It knows your family profile and documents, and can look up live numbers from your books. Your data is sent to Anthropic with each question.</p>
              <div className="mt-6 grid grid-cols-2 gap-2 text-left">
                {STARTERS.map((s) => <button key={s} className="card p-3 text-[12.5px] text-slate-700 transition hover:border-indigo-200 hover:bg-indigo-50/40" onClick={() => send(s)}>{s}</button>)}
              </div>
            </div>
          ) : (
            <div className="mx-auto flex max-w-3xl flex-col gap-5">
              {messages.map((m: any, i: number) => m.role === "user" ? (
                m.text && <div key={i} className="ml-auto max-w-[80%] rounded-2xl rounded-br-md bg-indigo-600 px-4 py-2.5 text-[13.5px] whitespace-pre-wrap text-white selectable">{m.text}</div>
              ) : (
                <div key={i} data-testid="assistant-message">
                  {m.tools.length > 0 && <div className="mb-1.5 flex flex-wrap gap-1">{m.tools.map((t: string, j: number) => <span key={j} className="inline-flex items-center gap-1 rounded-md bg-slate-100 px-1.5 py-0.5 text-[11px] text-slate-500"><Wrench size={10} /> {t.replace(/_/g, " ")}</span>)}</div>}
                  {m.text && <div className="prose-ledger selectable text-[13.5px] leading-relaxed"><ReactMarkdown remarkPlugins={[remarkGfm]}>{m.text}</ReactMarkdown></div>}
                </div>
              ))}
              {pending && (
                <>
                  <div className="ml-auto max-w-[80%] rounded-2xl rounded-br-md bg-indigo-600 px-4 py-2.5 text-[13.5px] whitespace-pre-wrap text-white">{pending}</div>
                  <div className="flex items-center gap-2 text-[13px] text-slate-500"><Spinner /> Looking at your books…</div>
                </>
              )}
            </div>
          )}
        </div>
        <div className="border-t border-line bg-white px-10 py-4">
          <div className="mx-auto flex max-w-3xl items-end gap-2 rounded-2xl border border-line bg-white p-2 shadow-sm focus-within:border-indigo-300">
            <textarea className="max-h-40 min-h-[40px] flex-1 resize-none bg-transparent px-2 py-2 text-[13.5px] outline-none" rows={1} placeholder="Ask anything: taxes, cash flow, what-ifs…" value={msg} onChange={(e) => setMsg(e.target.value)} data-testid="ai-input"
              onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); send(); } }} />
            <button className="btn-primary h-9 w-9 !p-0" onClick={() => send()} disabled={busy || !msg.trim()} aria-label="Send" data-testid="ai-send"><ArrowUp size={16} /></button>
          </div>
        </div>
      </div>
      {profileOpen && <ProfileModal onClose={() => setProfileOpen(false)} />}
    </div>
  );
}

function DocRow({ d }: { d: any }) {
  const update = useAction("docs.update");
  const del = useAction("docs.delete");
  return (
    <div className="group flex items-center gap-1.5 py-1 text-[12px]">
      <input type="checkbox" checked={d.include} onChange={(e) => update.mutate({ id: d.id, include: e.target.checked })} title="Include with questions" />
      <FileText size={12} className="shrink-0 text-slate-400" />
      <span className="min-w-0 flex-1 truncate" title={`${d.filename} · ${d.text_chars} chars`}>{d.title}</span>
      {d.year && <span className="text-slate-400">{d.year}</span>}
      <button className="opacity-0 group-hover:opacity-100" onClick={() => del.mutate({ id: d.id })} aria-label="Remove document"><Trash2 size={11} className="text-slate-400" /></button>
    </div>
  );
}

function ProfileModal({ onClose }: { onClose: () => void }) {
  const boot = useBootstrap();
  const [text, setText] = useState<string>(boot.data?.settings?.profile ?? "");
  const save = useAction("settings.set", { success: "Profile saved" });
  return (
    <Modal open onClose={onClose} title="Family profile (sent with every question)" width={820}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn-primary" onClick={() => save.mutate({ key: "profile", value: text }, { onSuccess: onClose })}>Save</button></>}>
      <Field label="Plain text: family, businesses, ownership, accounts, goals">
        <textarea className="field min-h-[460px] font-mono text-[12px]" value={text} onChange={(e) => setText(e.target.value)} data-testid="profile-text" />
      </Field>
    </Modal>
  );
}
