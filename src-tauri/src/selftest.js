// Runs inside the real app window when LEDGER_SELFTEST=1. Drives the UI through
// the Tauri bridge and reports each result to the terminal.
(async () => {
  const invoke = window.__TAURI_INTERNALS__.invoke;
  const api = (cmd, args = {}) => invoke("api", { cmd, args });
  // Sleep in Rust: WebKit freezes JS timers in windows the user can't see.
  const sleep = (ms) => invoke("selftest_sleep", { ms });
  const $ = (sel) => document.querySelector(sel);
  const errors = [];
  window.addEventListener("error", (e) => errors.push(String(e.message)));
  window.addEventListener("unhandledrejection", (e) => errors.push(String(e.reason)));
  const log = (msg) => invoke("selftest_log", { msg }).catch(() => {});
  const waitFor = async (sel, ms = 8000) => {
    const t = Date.now();
    while (Date.now() - t < ms) {
      const el = $(sel);
      if (el) return el;
      await sleep(100);
    }
    throw new Error(`timeout waiting for ${sel}`);
  };
  const setVal = (el, v) => {
    const proto = Object.getPrototypeOf(el);
    Object.getOwnPropertyDescriptor(proto, "value").set.call(el, v);
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  };
  const steps = [];
  const step = async (name, fn) => {
    const t = performance.now();
    try {
      const detail = await fn();
      const ms = Math.round(performance.now() - t);
      steps.push({ name, ok: true, ms, detail });
      log(`PASS ${name} (${ms}ms) ${detail ?? ""}`);
    } catch (e) {
      const error = String(e && e.message ? e.message : e);
      steps.push({ name, ok: false, error });
      log(`FAIL ${name} — ${error}`);
    }
  };

  await step("bridge: bootstrap", async () => {
    const b = await api("bootstrap");
    return `${b.entities.length} entities, inbox ${b.inbox.total}`;
  });

  await step("live Plaid sync via the app's Sync now", async () => {
    const r = await invoke("sync_now");
    const conns = r.items.filter((i) => i.added !== undefined || i.error_code);
    const added = r.items.reduce((s, i) => s + (i.added || 0), 0);
    return `${conns.filter((i) => i.ok).length}/${conns.length} connections ok, ${added} new`;
  });

  await step("label a transaction with its suggestion (Enter)", async () => {
    const list = await api("txns.list", { view: "inbox", with_suggestions: true, limit: 2000 });
    const row = list.rows.find((r) => r.suggestion && r.suggestion.kind === "expense" && !r.pending);
    if (!row) return "no suggested rows left";
    location.hash = "#/inbox";
    const el = await waitFor(`[data-row="${row.id}"]`);
    el.scrollIntoView();
    el.click();
    await waitFor('[data-testid="suggestion"]');
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    for (let i = 0; i < 40; i++) {
      const d = await api("txns.detail", { id: row.id });
      if (d.status === "labeled") return `${row.merchant_name ?? row.name} → ${d.categories}`;
      await sleep(150);
    }
    throw new Error("not labeled");
  });

  await step("invoice PDF rendered in this WebKit window", async () => {
    const ents = await api("entities.list");
    const bf = ents.find((e) => e.kind !== "household") ?? (await api("entities.create", { name: "Selftest Business LLC", kind: "s_corp" }));
    const c = await api("clients.save", { entity_id: bf.id, name: "Selftest Client", email: "x@example.com" });
    location.hash = "#/invoices";
    (await waitFor('[data-testid="new-invoice"]')).click();
    const sel = await waitFor('[data-testid="invoice-client"]');
    await sleep(400);
    setVal(sel, String(c.id));
    await sleep(200);
    setVal(await waitFor('[data-testid="line-desc"]'), "Selftest work");
    setVal($('[data-testid="line-rate"]'), "1234.56");
    await sleep(200);
    $('[data-testid="make-pdf"]').click();
    for (let i = 0; i < 60; i++) {
      const inv = (await api("invoices.list")).find((x) => x.client_name === "Selftest Client");
      if (inv && inv.pdf_path) {
        const f = await api("files.read_base64", { path: inv.pdf_path });
        if (!atob(f.data_base64.slice(0, 8)).startsWith("%PDF")) throw new Error("not a PDF");
        return `${inv.pdf_path.split("/").pop()} (${Math.round((f.data_base64.length * 3) / 4 / 1024)} KB, total $${inv.total / 100})`;
      }
      await sleep(250);
    }
    throw new Error("PDF never saved");
  });

  await step("autostart query", async () => String(await invoke("get_autostart")));

  for (const r of ["/", "/inbox", "/transactions", "/spending", "/net-worth", "/recurring", "/invoices", "/reports", "/books", "/reconcile", "/calendar", "/assistant", "/settings"]) {
    await step(`render ${r}`, async () => {
      location.hash = `#${r}`;
      await sleep(600);
      const main = $("main");
      if (!main || main.innerText.trim().length < 20) throw new Error("page looks empty");
      return main.innerText.trim().split("\n")[0].slice(0, 60);
    });
  }

  location.hash = "#/";
  await invoke("selftest_report", { report: { steps, errors } });
})();
