//! Entities, chart of accounts, bank accounts, settings.
use crate::util::{self, ArgExt};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Value};

pub fn get_setting(conn: &Connection, key: &str) -> Result<Value> {
    let v: Option<String> = conn.query_row("SELECT value FROM settings WHERE key=?", [key], |r| r.get(0)).optional()?;
    Ok(v.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null))
}

pub fn set_setting(conn: &Connection, key: &str, value: &Value) -> Result<()> {
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value.to_string()],
    )?;
    Ok(())
}

pub fn get_secret(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn.query_row("SELECT value FROM secrets WHERE key=?", [key], |r| r.get(0)).optional()?)
}

pub fn set_secret(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO secrets(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn settings_all(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
    let mut map = serde_json::Map::new();
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (k, v) = row?;
        map.insert(k, serde_json::from_str(&v).unwrap_or(Value::Null));
    }
    let has = |k: &str| get_secret(conn, k).ok().flatten().map(|s| !s.is_empty()).unwrap_or(false);
    map.insert("has_plaid".into(), json!(has("plaid_client_id") && has("plaid_secret")));
    map.insert("plaid_env".into(), json!(get_secret(conn, "plaid_env")?.unwrap_or_default()));
    map.insert("has_anthropic".into(), json!(has("anthropic_api_key")));
    Ok(Value::Object(map))
}

// ---------- entities ----------

pub fn entity_json(r: &Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": r.get::<_, i64>("id")?,
        "slug": r.get::<_, String>("slug")?,
        "name": r.get::<_, String>("name")?,
        "short_name": r.get::<_, String>("short_name")?,
        "kind": r.get::<_, String>("kind")?,
        "color": r.get::<_, String>("color")?,
        "ownership_pct": r.get::<_, f64>("ownership_pct")?,
        "owners": serde_json::from_str::<Value>(&r.get::<_, String>("owners")?).unwrap_or(json!([])),
        "legal_name": r.get::<_, Option<String>>("legal_name")?,
        "address": r.get::<_, Option<String>>("address")?,
        "email": r.get::<_, Option<String>>("email")?,
        "phone": r.get::<_, Option<String>>("phone")?,
        "ein": r.get::<_, Option<String>>("ein")?,
        "invoice_prefix": r.get::<_, String>("invoice_prefix")?,
        "next_invoice_number": r.get::<_, i64>("next_invoice_number")?,
        "payment_instructions": r.get::<_, String>("payment_instructions")?,
        "invoice_footer": r.get::<_, String>("invoice_footer")?,
        "books_start": r.get::<_, String>("books_start")?,
        "locked_through": r.get::<_, Option<String>>("locked_through")?,
    }))
}

pub fn list_entities(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT * FROM entities ORDER BY sort, id")?;
    let rows: Vec<Value> = stmt.query_map([], entity_json)?.collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}

pub fn get_entity(conn: &Connection, id: i64) -> Result<Value> {
    conn.query_row("SELECT * FROM entities WHERE id=?", [id], entity_json)
        .optional()?
        .ok_or_else(|| anyhow!("Entity {id} not found"))
}

pub fn entity_kind(conn: &Connection, id: i64) -> Result<String> {
    Ok(conn.query_row("SELECT kind FROM entities WHERE id=?", [id], |r| r.get(0))?)
}

/// Adds a business with its own chart of accounts. Books start Jan 1 of this year.
pub fn create_entity(conn: &Connection, args: &Value) -> Result<Value> {
    let name = args.req_str("name")?.trim().to_string();
    if name.is_empty() {
        bail!("Name is required");
    }
    let kind = args.req_str("kind")?;
    if !["s_corp", "partnership", "sole_prop"].contains(&kind.as_str()) {
        bail!("Kind must be s_corp, partnership or sole_prop");
    }
    let short = args.opt_str("short_name").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| name.clone());
    let base: String = short.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let base = base.split('_').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("_");
    let base = if base.is_empty() { "business".to_string() } else { base };
    let mut slug = base.clone();
    let mut n = 2;
    while conn.query_row("SELECT 1 FROM entities WHERE slug=?", [&slug], |_| Ok(())).optional()?.is_some() {
        slug = format!("{base}_{n}");
        n += 1;
    }
    let owners = args.get("owners").cloned().filter(|o| o.is_array()).unwrap_or(json!([]));
    let pct = args.get("ownership_pct").and_then(|v| v.as_f64()).unwrap_or(100.0);
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM entities WHERE kind!='household'", [], |r| r.get(0))?;
    let color = crate::seed::ENTITY_COLORS[count as usize % crate::seed::ENTITY_COLORS.len()];
    let sort: i64 = conn.query_row("SELECT COALESCE(MAX(sort),0)+1 FROM entities", [], |r| r.get(0))?;
    let books_start = format!("{}-01-01", util::today().format("%Y"));
    conn.execute(
        "INSERT INTO entities(slug,name,short_name,kind,color,ownership_pct,owners,legal_name,books_start,sort) VALUES(?,?,?,?,?,?,?,?,?,?)",
        params![slug, name, short, kind, color, pct, owners.to_string(), name, books_start, sort],
    )?;
    let id = conn.last_insert_rowid();
    crate::seed::seed_chart(conn, id, &kind, &owners)?;
    get_entity(conn, id)
}

/// Removes a business that has nothing recorded yet.
pub fn delete_entity(conn: &mut Connection, id: i64) -> Result<Value> {
    let kind = entity_kind(conn, id)?;
    if kind == "household" {
        bail!("The household can't be removed");
    }
    let count = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, [id], |r| r.get(0))?) };
    if count("SELECT COUNT(*) FROM bank_accounts WHERE entity_id=?")? > 0 {
        bail!("Move this business's bank accounts to another book first (Settings → Accounts)");
    }
    if count("SELECT COUNT(*) FROM journal_entries WHERE entity_id=?")? > 0 || count("SELECT COUNT(*) FROM invoices WHERE entity_id=?")? > 0 {
        bail!("This business has labeled transactions or invoices, so it can't be removed");
    }
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM label_hints WHERE account_id IN (SELECT id FROM ledger_accounts WHERE entity_id=?)", [id])?;
    for table in ["calendar_events", "recurring", "clients", "ledger_accounts", "entities"] {
        let col = if table == "entities" { "id" } else { "entity_id" };
        tx.execute(&format!("DELETE FROM {table} WHERE {col}=?"), [id])?;
    }
    tx.commit()?;
    Ok(json!({"ok": true}))
}

pub fn update_entity(conn: &Connection, args: &Value) -> Result<Value> {
    let id = args.req_i64("id")?;
    let text_fields = [
        "name", "short_name", "color", "legal_name", "address", "email", "phone", "ein", "invoice_prefix",
        "payment_instructions", "invoice_footer", "books_start",
    ];
    for f in text_fields {
        if let Some(v) = args.get(f) {
            if f == "books_start" {
                let s = v.as_str().ok_or_else(|| anyhow!("books_start must be a date"))?;
                util::parse_date(s)?;
                let n: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM journal_entries WHERE entity_id=? AND date<? AND source!='opening'",
                    params![id, s],
                    |r| r.get(0),
                )?;
                if n > 0 {
                    bail!("{n} labeled entries are dated before {s}. Unlabel them first or pick an earlier date.");
                }
            }
            let val = if v.is_null() { None } else { Some(v.as_str().map(String::from).unwrap_or_else(|| v.to_string())) };
            conn.execute(&format!("UPDATE entities SET {f}=? WHERE id=?"), params![val, id])?;
        }
    }
    if let Some(n) = args.opt_i64("next_invoice_number") {
        conn.execute("UPDATE entities SET next_invoice_number=? WHERE id=?", params![n, id])?;
    }
    if let Some(p) = args.get("ownership_pct").and_then(|v| v.as_f64()) {
        conn.execute("UPDATE entities SET ownership_pct=? WHERE id=?", params![p, id])?;
    }
    if let Some(o) = args.get("owners") {
        conn.execute("UPDATE entities SET owners=? WHERE id=?", params![o.to_string(), id])?;
    }
    if args.get("locked_through").is_some() {
        let lt = args.opt_str("locked_through").filter(|s| !s.is_empty());
        if let Some(ref d) = lt {
            util::parse_date(d)?;
        }
        conn.execute("UPDATE entities SET locked_through=? WHERE id=?", params![lt, id])?;
    }
    get_entity(conn, id)
}

// ---------- chart of accounts ----------

pub fn account_json(r: &Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": r.get::<_, i64>("id")?,
        "entity_id": r.get::<_, i64>("entity_id")?,
        "number": r.get::<_, String>("number")?,
        "name": r.get::<_, String>("name")?,
        "type": r.get::<_, String>("type")?,
        "role": r.get::<_, Option<String>>("role")?,
        "tax_line": r.get::<_, Option<String>>("tax_line")?,
        "group_name": r.get::<_, Option<String>>("group_name")?,
        "description": r.get::<_, Option<String>>("description")?,
        "active": r.get::<_, i64>("active")? != 0,
    }))
}

pub fn list_ledger_accounts(conn: &Connection, entity_id: Option<i64>) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT * FROM ledger_accounts WHERE (?1 IS NULL OR entity_id=?1) ORDER BY entity_id, number",
    )?;
    let rows: Vec<Value> = stmt.query_map([entity_id], account_json)?.collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}

pub fn account_by_role(conn: &Connection, entity_id: i64, role: &str) -> Result<i64> {
    conn.query_row(
        "SELECT id FROM ledger_accounts WHERE entity_id=? AND role=? ORDER BY number LIMIT 1",
        params![entity_id, role],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| anyhow!("This entity has no '{role}' account in its chart of accounts"))
}

pub fn upsert_ledger_account(conn: &Connection, args: &Value) -> Result<Value> {
    let name = args.req_str("name")?;
    if name.trim().is_empty() {
        bail!("Account name is required");
    }
    if let Some(id) = args.opt_i64("id") {
        conn.execute(
            "UPDATE ledger_accounts SET name=?, number=COALESCE(?,number), tax_line=?, group_name=?, description=?, active=COALESCE(?,active) WHERE id=?",
            params![
                name,
                args.opt_str("number"),
                args.opt_str("tax_line"),
                args.opt_str("group_name"),
                args.opt_str("description"),
                args.opt_bool("active").map(|b| b as i64),
                id
            ],
        )?;
        return Ok(conn.query_row("SELECT * FROM ledger_accounts WHERE id=?", [id], account_json)?);
    }
    let entity_id = args.req_i64("entity_id")?;
    let typ = args.req_str("type")?;
    if !["asset", "liability", "equity", "income", "expense"].contains(&typ.as_str()) {
        bail!("Unknown account type {typ}");
    }
    let number = match args.opt_str("number").filter(|s| !s.is_empty()) {
        Some(n) => n,
        None => next_number(conn, entity_id, &typ)?,
    };
    conn.execute(
        "INSERT INTO ledger_accounts(entity_id,number,name,type,tax_line,group_name,description) VALUES(?,?,?,?,?,?,?)",
        params![entity_id, number, name, typ, args.opt_str("tax_line"), args.opt_str("group_name"), args.opt_str("description")],
    )
    .map_err(|e| anyhow!("Could not add account (number {number} may already exist): {e}"))?;
    let id = conn.last_insert_rowid();
    Ok(conn.query_row("SELECT * FROM ledger_accounts WHERE id=?", [id], account_json)?)
}

fn next_number(conn: &Connection, entity_id: i64, typ: &str) -> Result<String> {
    let (lo, hi) = match typ {
        "asset" => (1000, 1999),
        "liability" => (2000, 2999),
        "equity" => (3000, 3999),
        "income" => (4000, 4999),
        _ => (6000, 7999),
    };
    let mut stmt = conn.prepare("SELECT number FROM ledger_accounts WHERE entity_id=?")?;
    let used: Vec<i64> = stmt
        .query_map([entity_id], |r| r.get::<_, String>(0))?
        .filter_map(|s| s.ok()?.parse().ok())
        .collect();
    let mut n = lo + 10;
    while used.contains(&n) && n < hi {
        n += 10;
    }
    if used.contains(&n) {
        n = lo + 1;
        while used.contains(&n) {
            n += 1;
        }
    }
    Ok(n.to_string())
}

// ---------- bank accounts ----------

pub fn bank_account_json(r: &Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": r.get::<_, i64>("id")?,
        "plaid_account_id": r.get::<_, Option<String>>("plaid_account_id")?,
        "item_id": r.get::<_, Option<String>>("item_id")?,
        "institution": r.get::<_, String>("institution")?,
        "name": r.get::<_, String>("name")?,
        "official_name": r.get::<_, Option<String>>("official_name")?,
        "mask": r.get::<_, Option<String>>("mask")?,
        "type": r.get::<_, String>("type")?,
        "subtype": r.get::<_, Option<String>>("subtype")?,
        "nickname": r.get::<_, Option<String>>("nickname")?,
        "owner": r.get::<_, Option<String>>("owner")?,
        "entity_id": r.get::<_, Option<i64>>("entity_id")?,
        "ledger_account_id": r.get::<_, Option<i64>>("ledger_account_id")?,
        "track_transactions": r.get::<_, i64>("track_transactions")? != 0,
        "in_net_worth": r.get::<_, i64>("in_net_worth")? != 0,
        "hidden": r.get::<_, i64>("hidden")? != 0,
        "balance_current": r.get::<_, Option<i64>>("balance_current")?,
        "balance_available": r.get::<_, Option<i64>>("balance_available")?,
        "balance_limit": r.get::<_, Option<i64>>("balance_limit")?,
        "balance_updated_at": r.get::<_, Option<String>>("balance_updated_at")?,
        "note": r.get::<_, Option<String>>("note")?,
    }))
}

pub fn display_name(conn: &Connection, bank_account_id: i64) -> Result<String> {
    Ok(conn.query_row(
        "SELECT institution, COALESCE(NULLIF(nickname,''), name), mask FROM bank_accounts WHERE id=?",
        [bank_account_id],
        |r| {
            let inst: String = r.get(0)?;
            let n: String = r.get(1)?;
            let m: Option<String> = r.get(2)?;
            Ok(account_label(&inst, &n, m.as_deref()))
        },
    )?)
}

/// "Chase Sapphire Preferred ••1234", without repeating the bank when the nickname already starts with it.
pub fn account_label(inst: &str, name: &str, mask: Option<&str>) -> String {
    let base = if name.to_lowercase().starts_with(&inst.to_lowercase()) { name.to_string() } else { format!("{inst} {name}") };
    match mask {
        Some(m) if !m.is_empty() => format!("{base} ••{m}"),
        _ => base,
    }
}

pub fn list_bank_accounts(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT b.*, i.error_code AS item_error, i.last_sync AS item_last_sync,
           (SELECT COUNT(*) FROM bank_txns t WHERE t.bank_account_id=b.id AND t.status='inbox') AS inbox_count,
           (SELECT COUNT(*) FROM bank_txns t WHERE t.bank_account_id=b.id AND t.status!='removed') AS txn_count
         FROM bank_accounts b LEFT JOIN plaid_items i ON i.item_id=b.item_id
         ORDER BY b.hidden, b.entity_id IS NULL, b.entity_id, b.type, b.institution, b.mask",
    )?;
    let rows: Vec<Value> = stmt
        .query_map([], |r| {
            let mut v = bank_account_json(r)?;
            v["item_error"] = json!(r.get::<_, Option<String>>("item_error")?);
            v["item_last_sync"] = json!(r.get::<_, Option<String>>("item_last_sync")?);
            v["inbox_count"] = json!(r.get::<_, i64>("inbox_count")?);
            v["txn_count"] = json!(r.get::<_, i64>("txn_count")?);
            Ok(v)
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}

/// Creates the ledger account that represents a bank/card account inside its entity.
pub fn ensure_bank_ledger_account(conn: &Connection, bank_account_id: i64) -> Result<Option<i64>> {
    let (entity_id, ledger_id, typ, track): (Option<i64>, Option<i64>, String, i64) = conn.query_row(
        "SELECT entity_id, ledger_account_id, type, track_transactions FROM bank_accounts WHERE id=?",
        [bank_account_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let Some(entity_id) = entity_id else { return Ok(None) };
    let investment = typ == "investment";
    if track == 0 && !investment {
        return Ok(None);
    }
    if let Some(lid) = ledger_id {
        let same: Option<i64> = conn
            .query_row("SELECT id FROM ledger_accounts WHERE id=? AND entity_id=?", params![lid, entity_id], |r| r.get(0))
            .optional()?;
        if same.is_some() {
            return Ok(Some(lid));
        }
    }
    let (ltype, role, base, tax_key) = match typ.as_str() {
        "credit" | "loan" => ("liability", "card", 2000, "card"),
        "investment" => ("asset", "investment_account", 1600, ""),
        _ => ("asset", "bank", 1000, "cash"),
    };
    let mut stmt = conn.prepare("SELECT number FROM ledger_accounts WHERE entity_id=?")?;
    let used: Vec<i64> = stmt
        .query_map([entity_id], |r| r.get::<_, String>(0))?
        .filter_map(|s| s.ok()?.parse().ok())
        .collect();
    let mut n = base + 10;
    while used.contains(&n) {
        n += 10;
    }
    let name = display_name(conn, bank_account_id)?;
    let kind = entity_kind(conn, entity_id)?;
    let tax = if tax_key.is_empty() { None } else { crate::seed::tax_line(&kind, tax_key) };
    let group = match role {
        "investment_account" => "Investments",
        "card" => "Credit cards",
        _ => "Cash",
    };
    conn.execute(
        "INSERT INTO ledger_accounts(entity_id,number,name,type,role,tax_line,group_name) VALUES(?,?,?,?,?,?,?)",
        params![entity_id, n.to_string(), name, ltype, role, tax, group],
    )?;
    let lid = conn.last_insert_rowid();
    conn.execute("UPDATE bank_accounts SET ledger_account_id=? WHERE id=?", params![lid, bank_account_id])?;
    Ok(Some(lid))
}

pub fn update_bank_account(conn: &Connection, args: &Value) -> Result<Value> {
    let id = args.req_i64("id")?;
    let current_entity: Option<i64> = conn.query_row("SELECT entity_id FROM bank_accounts WHERE id=?", [id], |r| r.get(0))?;
    if args.get("entity_id").is_some() {
        let new_entity = args.opt_i64("entity_id");
        if new_entity != current_entity {
            let labeled: i64 = conn.query_row(
                "SELECT COUNT(*) FROM bank_txns WHERE bank_account_id=? AND status='labeled'",
                [id],
                |r| r.get(0),
            )?;
            if labeled > 0 {
                bail!("This account has {labeled} labeled transactions. Unlabel them before moving it to another entity.");
            }
            conn.execute("UPDATE bank_accounts SET entity_id=?, ledger_account_id=NULL WHERE id=?", params![new_entity, id])?;
        }
    }
    for f in ["nickname", "owner", "note"] {
        if args.get(f).is_some() {
            conn.execute(&format!("UPDATE bank_accounts SET {f}=? WHERE id=?"), params![args.opt_str(f), id])?;
        }
    }
    for f in ["track_transactions", "in_net_worth", "hidden"] {
        if let Some(b) = args.opt_bool(f) {
            conn.execute(&format!("UPDATE bank_accounts SET {f}=? WHERE id=?"), params![b as i64, id])?;
        }
    }
    let lid = ensure_bank_ledger_account(conn, id)?;
    if let Some(lid) = lid {
        let name = display_name(conn, id)?;
        conn.execute("UPDATE ledger_accounts SET name=? WHERE id=?", params![name, lid])?;
        add_opening_line(conn, id, lid)?;
    }
    Ok(conn.query_row("SELECT * FROM bank_accounts WHERE id=?", [id], bank_account_json)?)
}

/// An account assigned after the entity's opening balances were set gets its
/// own opening line, so books still match the bank.
fn add_opening_line(conn: &Connection, bank_id: i64, ledger_id: i64) -> Result<()> {
    let (entity_id, typ, current, track): (Option<i64>, String, Option<i64>, i64) = conn.query_row(
        "SELECT entity_id, type, balance_current, track_transactions FROM bank_accounts WHERE id=?",
        [bank_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let (Some(entity_id), Some(current)) = (entity_id, current) else { return Ok(()) };
    if track == 0 {
        return Ok(());
    }
    let Some((entry_id, start)): Option<(i64, String)> = conn
        .query_row("SELECT id, date FROM journal_entries WHERE entity_id=? AND source='opening' ORDER BY id LIMIT 1", [entity_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
    else {
        return Ok(());
    };
    let has: i64 = conn.query_row("SELECT COUNT(*) FROM journal_lines WHERE entry_id=? AND account_id=?", params![entry_id, ledger_id], |r| r.get(0))?;
    if has > 0 {
        return Ok(());
    }
    let since: i64 = conn.query_row(
        "SELECT COALESCE(SUM(amount),0) FROM bank_txns WHERE bank_account_id=? AND pending=0 AND status!='removed' AND date>=?",
        params![bank_id, start],
        |r| r.get(0),
    )?;
    let ledger_current = if typ == "credit" || typ == "loan" { -current } else { current };
    let opening = ledger_current + since;
    if opening == 0 {
        return Ok(());
    }
    let equity = account_by_role(conn, entity_id, "opening_equity")?;
    conn.execute("INSERT INTO journal_lines(entry_id,account_id,amount,memo) VALUES(?,?,?,'Opening balance')", params![entry_id, ledger_id, opening])?;
    conn.execute("INSERT INTO journal_lines(entry_id,account_id,amount,memo) VALUES(?,?,?,'Opening balance')", params![entry_id, equity, -opening])?;
    Ok(())
}

pub fn unassigned(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT * FROM bank_accounts WHERE entity_id IS NULL AND hidden=0 ORDER BY institution, mask",
    )?;
    let rows: Vec<Value> = stmt.query_map([], bank_account_json)?.collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}
