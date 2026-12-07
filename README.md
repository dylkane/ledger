# Ledger

A local-only Mac app for the books of a household and its small businesses.
Plaid feeds every bank and card in; you label each transaction by hand (fast,
keyboard-first); Ledger keeps cash-basis double-entry books underneath and
hands any accountant the standard year-end package. Scope and design:
[`SCOPE.md`](SCOPE.md).

## Why it exists

QuickBooks is expensive and finicky, and personal-finance apps ignore the
businesses, so no tool showed the *whole* picture: household, an S corp, a
partnership, a sole proprietorship, in one place. Ledger covers what a small
owner actually uses (categorize, invoice with pass-through costs, record
payroll, connect cards) and nothing else. It is **not** a QuickBooks clone.

**Principles**

1. **Trust over cleverness.** An inaccurate number destroys trust in the whole
   app. If a figure can't be made reliably right, don't show it.
2. **Manual labeling, suggestions only.** Ledger never applies a label without
   a click. The only automatic assignment is account → book. Suggestions (past
   labels, matching amounts, recurring series, open invoices) are accepted with
   one key. "Label N more like this" is a reviewed checklist, not automation.
3. **Speed and keyboard-first.** Arrow through the inbox, type to pick a
   category, Enter to save, number keys switch type.
4. **Fun, a little.** Inbox-zero confetti, labeling streak, monthly views.
5. **Any accountant can work with the output**: cash-basis double-entry, standard
   reports, a trial balance with tax-form lines, general ledger,
   reconciliations, 1099 vendors, and a period lock. Debits and credits stay
   hidden unless you enter an accountant's journal entry.
6. **Local only.** One SQLite file on your Mac, no cloud database. The only
   outbound calls are Plaid and (optionally) Anthropic for the assistant.

## What you need

- A Mac (macOS 12+).
- Plaid API keys with Production access for real banks
  ([dashboard.plaid.com](https://dashboard.plaid.com) → Developers → Keys).
  Plaid bills the key owner per connected bank. Sandbox keys work for trying
  the app with fake data.
- Optional: an Anthropic API key for the AI assistant.

## Install (build from source)

One-time tools:

```bash
xcode-select --install                                           # Apple command-line tools
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh   # Rust
brew install node pnpm                                           # Node + pnpm (or install them your own way)
```

Then:

```bash
git clone https://github.com/dylkane/ledger.git
cd ledger
pnpm install
pnpm app:build          # → target/release/bundle/macos/Ledger.app (first build takes a few minutes)
open target/release/bundle/macos/Ledger.app
```

Drag `Ledger.app` into `/Applications` to keep it. To update later:
`git pull && pnpm install && pnpm app:build`, then replace the app. Your data
is stored separately and is not touched by rebuilding.

## First run

1. **Settings → App**: your first name (for the greeting), sync interval,
   notifications, "Open Ledger at login", and the Anthropic key if you want the
   assistant.
2. **Settings → Household & businesses**: rename the household if you like, then
   **Add a business** for each company you keep books for. Pick how it files
   taxes (S corp, partnership, or single-member LLC / sole prop); that chooses
   its equity accounts and tax-form lines. Partnerships get capital, draw and
   contribution accounts per owner. Fill in legal name, address, and invoice
   numbering for businesses that send invoices. Type your ACH remittance
   details into **Payment instructions** yourself; they print on invoices and
   stay in the local database.
3. **Settings → Connections**: paste the Plaid `client_id` and `secret`, pick
   Production (real banks) or Sandbox, then **Add bank or card**. Plaid Link
   opens in your browser; finish there and Ledger picks it up. New links ask
   for two years of history.
4. **Settings → Accounts**: assign every account to the household or a
   business. This is what sorts transactions into the right books. Hide
   duplicates and set nicknames/owners as you like.
5. **Books → Books start & lock**: set each book's start date (default: Jan 1
   of this year). Then **Books → Opening balances** so books match the bank.
6. **Inbox**: start labeling.
7. **Assistant → Profile**: optionally describe your family, businesses,
   accounts and goals in plain text. It's sent with every assistant question.

Closing the window keeps Ledger in the menu bar, syncing Plaid on a timer and
posting a macOS notification for each new transaction and upcoming deadline.

## Your data

Everything lives in `~/Library/Application Support/com.kane.ledger/`:
`ledger.sqlite` plus `attachments/` and `documents/`. Exports, invoice PDFs,
accountant packages, and backups go to `~/Documents/Ledger/`.
Settings → App → **Back up everything** makes a zip.

The database and backups contain your Plaid access tokens, API keys, and bank
details. Keep them private, and never commit them. `.gitignore` covers
`.data/` and database files.

For months a connection can't reach: Settings → Accounts → **Import CSV** (any
bank CSV with date, description and amount; pick the sign). Rows another row
already covers (same amount within 3 days) are skipped, so overlap and
re-imports are harmless.

## Plaid notes (not obvious from the code)

- Plaid can't add history to an existing connection. Settings → Connections →
  "Load full history" re-links a bank, moves each account onto the new
  connection (matched by institution + mask + type), and pairs incoming history
  with existing rows so labels, invoices and reconciliations stay put.
  Unmatched old rows are flagged in Transactions → Needs review.
- Some banks (Discover, for example) return only ~90 days however much is
  asked for. Fill earlier months with Import CSV.
- **Brokerage deposits are not in `/transactions`.** Ledger reads deposits,
  withdrawals and transfers from `/investments/transactions/get`
  (`source='plaid_inv'`), never shows them in the inbox, and uses them only for
  matching (e.g. weekly Roth deposits) and the IRA-contribution report.
- Plaid's `merchant_name` is unstable (it renames merchants mid-series), so
  grouping uses a key derived from the bank's own descriptor
  (`util::merchant_key`), including ACH fields, which banks reorder.
- Pending charges re-post under a new `transaction_id`, sometimes with a
  different amount (tips). `plaid::apply_sync` carries labels, attachments and
  matches across and flags amount changes.
- The same real account can show up under two connections; duplicates are
  auto-hidden so net worth isn't double-counted.

## Accounting decisions

- Transfers, card payments and brokerage deposits post to *Transfers in
  Transit* and are matched pairwise, even across books. Business ↔ household
  moves are **owner draws** or **owner contributions**, labeled in both books
  from one action. A paycheck from an S corp to the household is *wages*:
  Officer Compensation ↔ household Salary & Wages.
- Payroll: pay runs (gross wages, employer taxes) are entered in Books →
  Payroll; the payroll provider's bank debits post to *Payroll Clearing*, which
  nets to zero when complete.
- Recurring items are **series**: bank account + bank descriptor, so every
  charge in the series is known whether or not it's labeled. Price changes
  within a series are normal and shown ("↑ from $179 since Aug 7").
- Invoices are cash basis: income is recorded when the deposit is labeled
  "Invoice paid" (services → Services Revenue, pass-throughs → Billable Expense
  Income). Pass-through costs already billed elsewhere can be marked
  "billed elsewhere" so they leave the unbilled list.
- **Tags** are free-form, cut across categories and books, and never touch the
  books.
- IRA limit $7,500/person for 2026. 1099-NEC threshold $2,000 for payments in
  2026+ ($600 before); card payments are excluded (reported on 1099-K).

## Develop and test

```bash
pnpm test:core          # Rust: ledger, sync, invoices, reports, recon (cargo test)
pnpm typecheck
```

The UI also runs in a browser against the real backend:

```bash
cargo build -p fincore --release --bins
./target/release/devserver .data/dev    # API on :4317 (copy a database into .data/dev first)
pnpm dev                                # UI on :1420
```

`ledgerctl` calls any API command from the shell:

```bash
./target/release/ledgerctl "<data dir>" plaid.sync
./target/release/ledgerctl "<data dir>" reports.pnl '{"entity_id":2,"start":"2026-01-01","end":"2026-12-31"}'
```

To check the bundled app itself (Tauri bridge, live sync, labeling, PDF
rendering), run it against a copy of your data with the self-test on:

```bash
LEDGER_DATA_DIR="$PWD/.data/app-test" LEDGER_SELFTEST=1 LEDGER_SELFTEST_EXIT=1 \
  target/release/bundle/macos/Ledger.app/Contents/MacOS/ledger-app
```

`pnpm test:e2e` runs Playwright browser tests from `e2e-private/` against a
fresh copy of your own database (`scripts/e2e-prepare.mjs`). Those tests depend
on your real accounts and labels, so they aren't in the repo; write your own
there if you want them.

Before changing a real database, work on a copy
(`sqlite3 <db> "VACUUM INTO '<copy>'"`). Upgrades run automatically at launch
via `seed::upgrade` (`PRAGMA user_version`); schema changes need a version bump
and an idempotent migration.

## How it fits together

| Piece | Where | Notes |
| --- | --- | --- |
| Core (Rust) | `crates/fincore` | SQLite schema, posting, Plaid sync, invoices, reports, reconciliation, exports, AI tools. One `api::dispatch(cmd, args)` entry point. |
| Mac shell | `src-tauri` | Tauri 2 window, menu-bar tray, background sync loop, notifications, launch at login. |
| UI | `src` | React + TypeScript + Tailwind. Talks to `dispatch` via Tauri `invoke` (or HTTP in dev). PDFs rendered with react-pdf. |

Books rules worth knowing:

- Amounts are integer cents. Bank amounts follow Plaid (positive = money out); journal lines are debit-positive and every entry sums to zero.
- Labeling a bank transaction creates one journal entry: the bank/card line plus one line per split.
- Investment accounts get a ledger account too (asset, role `investment_account`) so brokerage-side deposits can be matched; they never appear in the inbox.
- Accounts assigned after opening balances were set get their own opening line (`accounts::add_opening_line`).
- Opening balances are derived from today's bank balance minus everything since the books start, so books match the bank once everything is labeled (Books → Opening balances shows the check).

## License

[MIT](LICENSE)
