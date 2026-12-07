// Fresh copy of your own Ledger database for end-to-end tests (e2e-private/, not in git:
// they depend on your real accounts and labels), so tests exercise
// real Plaid data without touching the real file.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, rmSync } from "node:fs";
import path from "node:path";
import os from "node:os";

const dir = path.resolve(".data/e2e");
const src = process.env.LEDGER_SOURCE_DB ?? path.join(os.homedir(), "Library/Application Support/com.kane.ledger/ledger.sqlite");
rmSync(dir, { recursive: true, force: true });
mkdirSync(dir, { recursive: true });
if (!existsSync(src)) throw new Error(`No source database at ${src}`);
execFileSync("sqlite3", [src, `VACUUM INTO '${path.join(dir, "ledger.sqlite")}'`]);
const exports = path.join(dir, "exports");
execFileSync("sqlite3", [path.join(dir, "ledger.sqlite"), `INSERT OR REPLACE INTO settings(key,value) VALUES('export_dir', '"${exports}"'), ('ai_model', '"claude-haiku-5-5"')`]);
console.log("e2e data ready:", dir);
