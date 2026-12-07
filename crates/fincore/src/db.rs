use anyhow::{Context, Result};
use rusqlite::Connection;
use std::path::Path;

pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA foreign_keys=ON;
         PRAGMA busy_timeout=5000;",
    )?;
    Ok(conn)
}

pub fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version < 1 {
        conn.execute_batch(SCHEMA_V1)?;
        conn.execute_batch("PRAGMA user_version=1")?;
    }
    Ok(())
}

const SCHEMA_V1: &str = r#"
CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE secrets(key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE entities(
  id INTEGER PRIMARY KEY,
  slug TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  short_name TEXT NOT NULL,
  kind TEXT NOT NULL CHECK(kind IN ('household','s_corp','partnership','sole_prop')),
  color TEXT NOT NULL,
  ownership_pct REAL NOT NULL DEFAULT 100,
  owners TEXT NOT NULL DEFAULT '[]',
  legal_name TEXT, address TEXT, email TEXT, phone TEXT, ein TEXT,
  invoice_prefix TEXT NOT NULL DEFAULT '',
  next_invoice_number INTEGER NOT NULL DEFAULT 1001,
  payment_instructions TEXT NOT NULL DEFAULT '',
  invoice_footer TEXT NOT NULL DEFAULT '',
  books_start TEXT NOT NULL,
  locked_through TEXT,
  sort INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE ledger_accounts(
  id INTEGER PRIMARY KEY,
  entity_id INTEGER NOT NULL REFERENCES entities(id),
  number TEXT NOT NULL,
  name TEXT NOT NULL,
  type TEXT NOT NULL CHECK(type IN ('asset','liability','equity','income','expense')),
  role TEXT,
  tax_line TEXT,
  group_name TEXT,
  description TEXT,
  active INTEGER NOT NULL DEFAULT 1,
  UNIQUE(entity_id, number)
);
CREATE INDEX idx_la_entity ON ledger_accounts(entity_id);

CREATE TABLE plaid_items(
  item_id TEXT PRIMARY KEY,
  access_token TEXT NOT NULL,
  institution_id TEXT,
  institution_name TEXT,
  products TEXT,
  cursor TEXT,
  last_sync TEXT,
  error_code TEXT,
  error_message TEXT,
  history_status TEXT,
  history_days INTEGER,
  created_at TEXT NOT NULL
);

CREATE TABLE bank_accounts(
  id INTEGER PRIMARY KEY,
  plaid_account_id TEXT UNIQUE,
  item_id TEXT REFERENCES plaid_items(item_id) ON DELETE SET NULL,
  institution TEXT NOT NULL,
  name TEXT NOT NULL,
  official_name TEXT,
  mask TEXT,
  type TEXT NOT NULL,
  subtype TEXT,
  nickname TEXT,
  owner TEXT,
  entity_id INTEGER REFERENCES entities(id),
  ledger_account_id INTEGER REFERENCES ledger_accounts(id),
  track_transactions INTEGER NOT NULL DEFAULT 1,
  in_net_worth INTEGER NOT NULL DEFAULT 1,
  hidden INTEGER NOT NULL DEFAULT 0,
  balance_current INTEGER,
  balance_available INTEGER,
  balance_limit INTEGER,
  balance_updated_at TEXT,
  note TEXT
);

CREATE TABLE balance_history(
  bank_account_id INTEGER NOT NULL REFERENCES bank_accounts(id) ON DELETE CASCADE,
  date TEXT NOT NULL,
  current INTEGER NOT NULL,
  PRIMARY KEY(bank_account_id, date)
);

CREATE TABLE bank_txns(
  id INTEGER PRIMARY KEY,
  plaid_txn_id TEXT UNIQUE,
  bank_account_id INTEGER NOT NULL REFERENCES bank_accounts(id),
  date TEXT NOT NULL,
  authorized_date TEXT,
  amount INTEGER NOT NULL,
  name TEXT NOT NULL,
  merchant_name TEXT,
  mkey TEXT NOT NULL DEFAULT '',
  category TEXT,
  category_detailed TEXT,
  pending INTEGER NOT NULL DEFAULT 0,
  pending_txn_id TEXT,
  payment_channel TEXT,
  logo_url TEXT,
  source TEXT NOT NULL DEFAULT 'plaid',
  raw TEXT,
  status TEXT NOT NULL DEFAULT 'inbox' CHECK(status IN ('inbox','labeled','ignored','removed')),
  match_group TEXT,
  flag TEXT,
  notified_at TEXT,
  relink_pending INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL
);
CREATE INDEX idx_bt_status ON bank_txns(status, date);
CREATE INDEX idx_bt_account ON bank_txns(bank_account_id, date);
CREATE INDEX idx_bt_mkey ON bank_txns(mkey);

CREATE TABLE label_hints(
  plaid_txn_id TEXT PRIMARY KEY,
  source TEXT NOT NULL,
  kind TEXT,
  account_id INTEGER REFERENCES ledger_accounts(id),
  note TEXT
);

CREATE TABLE vendors(
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  is_1099 INTEGER NOT NULL DEFAULT 0,
  tin TEXT, address TEXT, email TEXT,
  w9_on_file INTEGER NOT NULL DEFAULT 0,
  note TEXT
);

CREATE TABLE clients(
  id INTEGER PRIMARY KEY,
  entity_id INTEGER NOT NULL REFERENCES entities(id),
  name TEXT NOT NULL,
  contact_name TEXT, email TEXT, address TEXT,
  terms_days INTEGER NOT NULL DEFAULT 15,
  note TEXT,
  active INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE recurring(
  id INTEGER PRIMARY KEY,
  entity_id INTEGER NOT NULL REFERENCES entities(id),
  name TEXT NOT NULL,
  frequency TEXT NOT NULL CHECK(frequency IN ('weekly','biweekly','semimonthly','monthly','quarterly','semiannual','yearly')),
  kind TEXT NOT NULL DEFAULT 'expense',
  expected_amount INTEGER,
  account_id INTEGER REFERENCES ledger_accounts(id),
  active INTEGER NOT NULL DEFAULT 1,
  note TEXT,
  created_at TEXT NOT NULL
);

CREATE TABLE invoices(
  id INTEGER PRIMARY KEY,
  entity_id INTEGER NOT NULL REFERENCES entities(id),
  client_id INTEGER NOT NULL REFERENCES clients(id),
  number TEXT NOT NULL,
  issue_date TEXT NOT NULL,
  due_date TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'draft' CHECK(status IN ('draft','sent','paid','void')),
  memo TEXT,
  sent_at TEXT,
  paid_at TEXT,
  pdf_path TEXT,
  created_at TEXT NOT NULL,
  UNIQUE(entity_id, number)
);

CREATE TABLE journal_entries(
  id INTEGER PRIMARY KEY,
  entity_id INTEGER NOT NULL REFERENCES entities(id),
  date TEXT NOT NULL,
  memo TEXT,
  source TEXT NOT NULL CHECK(source IN ('bank','manual','opening','payroll')),
  kind TEXT NOT NULL,
  bank_txn_id INTEGER UNIQUE REFERENCES bank_txns(id),
  vendor_id INTEGER REFERENCES vendors(id),
  recurring_id INTEGER REFERENCES recurring(id) ON DELETE SET NULL,
  invoice_id INTEGER REFERENCES invoices(id),
  note TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX idx_je_entity_date ON journal_entries(entity_id, date);
CREATE INDEX idx_bt_match ON bank_txns(match_group);

CREATE TABLE reconciliations(
  id INTEGER PRIMARY KEY,
  account_id INTEGER NOT NULL REFERENCES ledger_accounts(id),
  statement_date TEXT NOT NULL,
  statement_balance INTEGER NOT NULL,
  status TEXT NOT NULL DEFAULT 'open' CHECK(status IN ('open','done')),
  completed_at TEXT,
  created_at TEXT NOT NULL
);

CREATE TABLE journal_lines(
  id INTEGER PRIMARY KEY,
  entry_id INTEGER NOT NULL REFERENCES journal_entries(id) ON DELETE CASCADE,
  account_id INTEGER NOT NULL REFERENCES ledger_accounts(id),
  amount INTEGER NOT NULL,
  memo TEXT,
  client_id INTEGER REFERENCES clients(id),
  billable INTEGER NOT NULL DEFAULT 0,
  billed_elsewhere TEXT,
  is_bank_line INTEGER NOT NULL DEFAULT 0,
  recon_id INTEGER REFERENCES reconciliations(id) ON DELETE SET NULL
);
CREATE INDEX idx_jl_entry ON journal_lines(entry_id);
CREATE INDEX idx_jl_account ON journal_lines(account_id);

CREATE TABLE invoice_lines(
  id INTEGER PRIMARY KEY,
  invoice_id INTEGER NOT NULL REFERENCES invoices(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK(kind IN ('service','passthrough')),
  description TEXT NOT NULL,
  date TEXT,
  quantity REAL NOT NULL DEFAULT 1,
  unit_price INTEGER NOT NULL,
  markup_pct REAL NOT NULL DEFAULT 0,
  amount INTEGER NOT NULL,
  source_line_id INTEGER UNIQUE REFERENCES journal_lines(id),
  sort INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE attachments(
  id INTEGER PRIMARY KEY,
  bank_txn_id INTEGER REFERENCES bank_txns(id) ON DELETE CASCADE,
  entry_id INTEGER REFERENCES journal_entries(id) ON DELETE CASCADE,
  filename TEXT NOT NULL,
  path TEXT NOT NULL,
  mime TEXT,
  size INTEGER NOT NULL,
  added_at TEXT NOT NULL
);

CREATE TABLE manual_assets(
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  is_liability INTEGER NOT NULL DEFAULT 0,
  note TEXT,
  active INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE asset_values(
  id INTEGER PRIMARY KEY,
  asset_id INTEGER NOT NULL REFERENCES manual_assets(id) ON DELETE CASCADE,
  date TEXT NOT NULL,
  value INTEGER NOT NULL
);

CREATE TABLE calendar_events(
  id INTEGER PRIMARY KEY,
  title TEXT NOT NULL,
  note TEXT,
  entity_id INTEGER REFERENCES entities(id),
  rule TEXT NOT NULL CHECK(rule IN ('once','monthly','yearly')),
  date TEXT,
  dates TEXT,
  day INTEGER,
  remind_days INTEGER NOT NULL DEFAULT 7,
  active INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE calendar_done(
  event_id INTEGER NOT NULL REFERENCES calendar_events(id) ON DELETE CASCADE,
  occurrence TEXT NOT NULL,
  done_at TEXT NOT NULL,
  PRIMARY KEY(event_id, occurrence)
);
CREATE TABLE calendar_notified(
  event_id INTEGER NOT NULL,
  occurrence TEXT NOT NULL,
  kind TEXT NOT NULL,
  PRIMARY KEY(event_id, occurrence, kind)
);

CREATE TABLE documents(
  id INTEGER PRIMARY KEY,
  title TEXT NOT NULL,
  filename TEXT NOT NULL,
  path TEXT NOT NULL,
  mime TEXT,
  year INTEGER,
  kind TEXT,
  text TEXT,
  size INTEGER NOT NULL,
  include_default INTEGER NOT NULL DEFAULT 1,
  added_at TEXT NOT NULL
);

CREATE TABLE chat_threads(id INTEGER PRIMARY KEY, title TEXT NOT NULL, created_at TEXT NOT NULL);
CREATE TABLE chat_messages(
  id INTEGER PRIMARY KEY,
  thread_id INTEGER NOT NULL REFERENCES chat_threads(id) ON DELETE CASCADE,
  role TEXT NOT NULL,
  content TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE activity(
  date TEXT PRIMARY KEY,
  labeled INTEGER NOT NULL DEFAULT 0,
  inbox_zero INTEGER NOT NULL DEFAULT 0
);
"#;
