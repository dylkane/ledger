import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e-private",
  fullyParallel: false,
  workers: 1,
  timeout: 90_000,
  expect: { timeout: 10_000 },
  reporter: [["list"]],
  outputDir: ".data/test-results",
  use: {
    baseURL: "http://localhost:1421",
    viewport: { width: 1440, height: 900 },
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
  },
  projects: [{ name: "webkit", use: { ...devices["Desktop Safari"], viewport: { width: 1440, height: 900 } } }],
  webServer: [
    {
      command: "node scripts/e2e-prepare.mjs && ./target/release/devserver .data/e2e",
      port: 4318,
      env: { LEDGER_DEV_PORT: "4318" },
      reuseExistingServer: false,
      timeout: 60_000,
    },
    {
      command: "./node_modules/.bin/vite --port 1421 --strictPort",
      port: 1421,
      env: { LEDGER_DEV_API: "http://127.0.0.1:4318" },
      reuseExistingServer: false,
      timeout: 60_000,
    },
  ],
});
