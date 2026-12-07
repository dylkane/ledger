// Renders scripts/icon.svg and scripts/tray.svg to PNGs with a transparent background.
import { chromium } from "@playwright/test";
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const jobs = [
  { svg: "icon.svg", out: "icon-1024.png", size: 1024 },
  { svg: "tray.svg", out: "../src-tauri/icons/tray.png", size: 44 },
];

const browser = await chromium.launch();
const page = await browser.newPage({ deviceScaleFactor: 1 });
for (const j of jobs) {
  const svg = readFileSync(path.join(here, j.svg), "utf8");
  await page.setViewportSize({ width: j.size, height: j.size });
  await page.setContent(`<html><body style="margin:0;background:transparent">${svg}</body></html>`);
  await page.locator("svg").screenshot({ path: path.join(here, j.out), omitBackground: true });
}
await browser.close();
console.log("icons rendered");
