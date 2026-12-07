// Screenshots every page in WebKit (same engine as the Mac app) and reports console errors.
//   node scripts/shots.mjs [route ...]
import { webkit } from "@playwright/test";
import { mkdirSync } from "node:fs";

const base = process.env.LEDGER_URL ?? "http://localhost:1420";
const out = process.env.SHOTS_DIR ?? ".data/shots";
mkdirSync(out, { recursive: true });
const routes = process.argv.slice(2).length
  ? process.argv.slice(2)
  : ["/", "/inbox", "/transactions", "/spending", "/net-worth", "/recurring", "/invoices", "/reports", "/books", "/reconcile", "/calendar", "/assistant", "/settings"];

const browser = await webkit.launch();
const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 });
const errors = [];
page.on("console", (m) => m.type() === "error" && errors.push(`${page.url()} ${m.text()}`));
page.on("pageerror", (e) => errors.push(`${page.url()} PAGEERROR ${e.message}`));
for (const r of routes) {
  await page.goto(`${base}/#${r}`);
  await page.waitForLoadState("networkidle");
  await page.waitForTimeout(500);
  const name = r === "/" ? "home" : r.slice(1).replace(/\//g, "_");
  await page.screenshot({ path: `${out}/${name}.png` });
  console.log("shot", name);
}
await browser.close();
if (errors.length) {
  console.log("ERRORS:\n" + errors.join("\n"));
  process.exit(1);
}
