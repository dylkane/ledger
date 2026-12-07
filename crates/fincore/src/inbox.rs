use crate::ledger;
use crate::util::ArgExt;
use crate::{accounts, hints, invoices, Core};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

const TXN_SELECT: &str = "
SELECT t.id, t.date, t.amount, t.name, t.merchant_name, t.pending, t.status, t.flag, t.category, t.category_detailed,
  t.bank_account_id, t.match_group, t.logo_url, t.payment_channel,
  b.institution, COALESCE(NULLIF(b.nickname,''), b.name) AS acct_name, b.mask, b.type AS acct_type,
  b.entity_id, en.short_name, en.color, en.books_start,
  e.id AS entry_id, e.kind,
  (SELECT GROUP_CONCAT(a.name, ' + ') FROM journal_lines l JOIN ledger_accounts a ON a.id=l.account_id WHERE l.entry_id=e.id AND l.is_bank_line=0) AS categories,
  (SELECT GROUP_CONCAT(DISTINCT c.name) FROM journal_lines l JOIN clients c ON c.id=l.client_id WHERE l.entry_id=e.id) AS clients,
  (SELECT MAX(l.billable) FROM journal_lines l WHERE l.entry_id=e.id) AS billable,
  r.name AS recurring_name, r.frequency AS recurring_frequency, v.name AS vendor_name, e.note,
  (SELECT COUNT(*) FROM attachments x WHERE x.bank_txn_id=t.id) AS attachments,
  (SELECT GROUP_CONCAT(g.name, ', ') FROM txn_tags x JOIN tags g ON g.id=x.tag_id WHERE x.bank_txn_id=t.id) AS tags
FROM bank_txns t
JOIN bank_accounts b ON b.id=t.bank_account_id
LEFT JOIN entities en ON en.id=b.entity_id
LEFT JOIN journal_entries e ON e.bank_txn_id=t.id
LEFT JOIN recurring r ON r.id=e.recurring_id
LEFT JOIN vendors v ON v.id=e.vendor_id
";

fn row_json(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let mask: Option<String> = r.get("mask")?;
    let acct = accounts::account_label(&r.get::<_, String>("institution")?, &r.get::<_, String>("acct_name")?, mask.as_deref());
    Ok(json!({
        "id": r.get::<_, i64>("id")?,
        "date": r.get::<_, String>("date")?,
        "amount": r.get::<_, i64>("amount")?,
        "name": r.get::<_, String>("name")?,
        "merchant_name": r.get::<_, Option<String>>("merchant_name")?,
        "pending": r.get::<_, i64>("pending")? != 0,
        "status": r.get::<_, String>("status")?,
        "flag": r.get::<_, Option<String>>("flag")?,
        "plaid_category": r.get::<_, Option<String>>("category")?,
        "plaid_detailed": r.get::<_, Option<String>>("category_detailed")?,
        "bank_account_id": r.get::<_, i64>("bank_account_id")?,
        "account_name": acct,
        "account_type": r.get::<_, String>("acct_type")?,
        "match_group": r.get::<_, Option<String>>("match_group")?,
        "logo_url": r.get::<_, Option<String>>("logo_url")?,
        "entity_id": r.get::<_, Option<i64>>("entity_id")?,
        "entity_short": r.get::<_, Option<String>>("short_name")?,
        "entity_color": r.get::<_, Option<String>>("color")?,
        "before_start": match (r.get::<_, Option<String>>("books_start")?, r.get::<_, String>("date")?) { (Some(s), d) => d < s, _ => false },
        "entry_id": r.get::<_, Option<i64>>("entry_id")?,
        "kind": r.get::<_, Option<String>>("kind")?,
        "categories": r.get::<_, Option<String>>("categories")?,
        "clients": r.get::<_, Option<String>>("clients")?,
        "billable": r.get::<_, Option<i64>>("billable")?.unwrap_or(0) != 0,
        "recurring_name": r.get::<_, Option<String>>("recurring_name")?,
        "recurring_frequency": r.get::<_, Option<String>>("recurring_frequency")?,
        "vendor_name": r.get::<_, Option<String>>("vendor_name")?,
        "note": r.get::<_, Option<String>>("note")?,
        "attachments": r.get::<_, i64>("attachments")?,
        "tags": r.get::<_, Option<String>>("tags")?,
    }))
}

/// { view: inbox|all|labeled|ignored|backlog, entity_id?, bank_account_id?, account_id?, search?, start?, end?, kind?, limit?, offset?, order? }
pub fn list_txns(conn: &Connection, args: &Value) -> Result<Value> {
    let view = args.opt_str("view").unwrap_or_else(|| "inbox".into());
    let mut where_ = vec!["t.status!='removed'".to_string()];
    let mut p: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
    match view.as_str() {
        "inbox" => where_.push("t.status='inbox' AND b.type!='investment' AND (en.books_start IS NULL OR t.date>=en.books_start)".into()),
        "backlog" => where_.push("t.status='inbox' AND b.type!='investment' AND en.books_start IS NOT NULL AND t.date<en.books_start".into()),
        "labeled" => where_.push("t.status='labeled'".into()),
        "ignored" => where_.push("t.status='ignored'".into()),
        "flagged" => where_.push("t.flag IS NOT NULL".into()),
        _ => {}
    }
    if let Some(e) = args.opt_i64("entity_id") {
        where_.push("b.entity_id=?".into());
        p.push(Box::new(e));
    }
    if let Some(b) = args.opt_i64("bank_account_id") {
        where_.push("t.bank_account_id=?".into());
        p.push(Box::new(b));
    }
    if let Some(a) = args.opt_i64("account_id") {
        where_.push("EXISTS (SELECT 1 FROM journal_lines l WHERE l.entry_id=e.id AND l.account_id=?)".into());
        p.push(Box::new(a));
    }
    if let Some(tag) = args.opt_i64("tag_id") {
        where_.push("EXISTS (SELECT 1 FROM txn_tags x WHERE x.bank_txn_id=t.id AND x.tag_id=?)".into());
        p.push(Box::new(tag));
    }
    if let Some(k) = args.opt_str("kind").filter(|s| !s.is_empty()) {
        where_.push("e.kind=?".into());
        p.push(Box::new(k));
    }
    if let Some(s) = args.opt_str("start").filter(|s| !s.is_empty()) {
        where_.push("t.date>=?".into());
        p.push(Box::new(s));
    }
    if let Some(s) = args.opt_str("end").filter(|s| !s.is_empty()) {
        where_.push("t.date<=?".into());
        p.push(Box::new(s));
    }
    if let Some(q) = args.opt_str("search").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        let cents: Option<i64> = q.trim_start_matches('$').replace(',', "").parse::<f64>().ok().map(|f| (f * 100.0).round() as i64);
        let like = format!("%{q}%");
        if let Some(c) = cents {
            where_.push("(t.name LIKE ? OR t.merchant_name LIKE ? OR abs(t.amount)=?)".into());
            p.push(Box::new(like.clone()));
            p.push(Box::new(like));
            p.push(Box::new(c));
        } else {
            where_.push("(t.name LIKE ? OR t.merchant_name LIKE ? OR e.note LIKE ? OR EXISTS (SELECT 1 FROM journal_lines l JOIN ledger_accounts a ON a.id=l.account_id WHERE l.entry_id=e.id AND a.name LIKE ?))".into());
            for _ in 0..4 {
                p.push(Box::new(like.clone()));
            }
        }
    }
    let order = if args.opt_str("order").as_deref() == Some("oldest") { "t.date ASC, t.id ASC" } else { "t.date DESC, t.id DESC" };
    let limit = args.opt_i64("limit").unwrap_or(500).clamp(1, 5000);
    let offset = args.opt_i64("offset").unwrap_or(0).max(0);
    let w = where_.join(" AND ");
    let sql = format!("{TXN_SELECT} WHERE {w} ORDER BY {order} LIMIT {limit} OFFSET {offset}");
    let mut stmt = conn.prepare(&sql)?;
    let refs: Vec<&dyn rusqlite::ToSql> = p.iter().map(|b| b.as_ref()).collect();
    let mut rows: Vec<Value> = stmt.query_map(refs.as_slice(), row_json)?.collect::<rusqlite::Result<_>>()?;
    if args.opt_bool("with_suggestions").unwrap_or(false) {
        for r in rows.iter_mut().filter(|r| r["status"] == "inbox") {
            let t = ledger::txn_info(conn, r["id"].as_i64().unwrap())?;
            if let Some(s) = hints::suggest(conn, &t)? {
                if !s["kind"].as_str().unwrap_or("").is_empty() {
                    r["suggestion"] = json!({"label": s["label"], "kind": s["kind"], "source": s["source"]});
                }
            }
        }
    }
    let count_sql = format!(
        "SELECT COUNT(*), COALESCE(SUM(t.amount),0) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id LEFT JOIN entities en ON en.id=b.entity_id LEFT JOIN journal_entries e ON e.bank_txn_id=t.id WHERE {w}"
    );
    let (total, sum): (i64, i64) = conn.query_row(&count_sql, refs.as_slice(), |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(json!({"rows": rows, "total": total, "sum": sum}))
}

pub fn txn_row(conn: &Connection, id: i64) -> Result<Value> {
    conn.query_row(&format!("{TXN_SELECT} WHERE t.id=?"), [id], row_json)
        .optional()?
        .ok_or_else(|| anyhow!("Transaction {id} not found"))
}

pub fn txn_detail(conn: &Connection, id: i64) -> Result<Value> {
    let mut v = txn_row(conn, id)?;
    let t = ledger::txn_info(conn, id)?;
    if let Some(eid) = v["entry_id"].as_i64() {
        v["entry"] = ledger::entry_json(conn, eid)?;
    }
    v["suggestion"] = if t.status == "inbox" { hints::suggest(conn, &t)?.unwrap_or(Value::Null) } else { Value::Null };
    v["match_candidates"] = ledger::match_candidates(conn, id)?;
    if let Some(g) = &t.match_group {
        let mut stmt = conn.prepare(&format!("{TXN_SELECT} WHERE t.match_group=? AND t.id!=?"))?;
        v["matched_with"] = Value::Array(stmt.query_map(params![g, id], row_json)?.collect::<rusqlite::Result<_>>()?);
    } else {
        v["matched_with"] = json!([]);
    }
    v["open_invoices"] = match t.entity_id {
        Some(e) if t.amount < 0 => invoices::open_invoices_for_amount(conn, e, t.amount)?,
        _ => json!([]),
    };
    let mut stmt = conn.prepare("SELECT id, filename, path, mime, size, added_at FROM attachments WHERE bank_txn_id=? ORDER BY id")?;
    v["attachment_list"] = Value::Array(
        stmt.query_map([id], |r| {
            Ok(json!({"id": r.get::<_, i64>(0)?, "filename": r.get::<_, String>(1)?, "path": r.get::<_, String>(2)?,
                      "mime": r.get::<_, Option<String>>(3)?, "size": r.get::<_, i64>(4)?, "added_at": r.get::<_, String>(5)?}))
        })?
        .collect::<rusqlite::Result<_>>()?,
    );
    let raw: Option<String> = conn.query_row("SELECT raw FROM bank_txns WHERE id=?", [id], |r| r.get(0))?;
    let raw: Value = raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    v["authorized_date"] = raw.get("authorized_date").cloned().unwrap_or(Value::Null);
    v["location"] = raw.get("location").cloned().unwrap_or(Value::Null);
    v["website"] = raw.get("website").cloned().unwrap_or(Value::Null);
    v["ignored_note"] = raw.get("ledger_note").cloned().unwrap_or(Value::Null);
    v["tag_list"] = json!(crate::tags::names_for(conn, id)?);
    Ok(v)
}

/// Same label applied to many transactions: { txn_ids, kind, account_id?, client_id?, billable?, vendor?, recurring_id? }
pub fn label_bulk(conn: &mut Connection, args: &Value) -> Result<Value> {
    let ids: Vec<i64> = args.get("txn_ids").and_then(|v| v.as_array()).ok_or_else(|| anyhow!("txn_ids required"))?.iter().filter_map(|v| v.as_i64()).collect();
    let kind = args.req_str("kind")?;
    let mut done = 0;
    let mut errors = Vec::new();
    for id in ids {
        let t = ledger::txn_info(conn, id)?;
        let mut a = json!({"txn_id": id, "kind": kind, "vendor": args.get("vendor"), "recurring_id": args.get("recurring_id"), "note": args.get("note")});
        if let Some(acct) = args.opt_i64("account_id") {
            a["splits"] = json!([{"account_id": acct, "amount": t.amount, "client_id": args.get("client_id"), "billable": args.opt_bool("billable").unwrap_or(false)}]);
        }
        match ledger::label_txn(conn, &a) {
            Ok(_) => done += 1,
            Err(e) => errors.push(json!({"id": id, "error": e.to_string()})),
        }
    }
    Ok(json!({"labeled": done, "errors": errors}))
}

/// Accepts the shown suggestion for each listed transaction.
pub fn accept_suggestions(conn: &mut Connection, args: &Value) -> Result<Value> {
    let ids: Vec<i64> = args.get("txn_ids").and_then(|v| v.as_array()).ok_or_else(|| anyhow!("txn_ids required"))?.iter().filter_map(|v| v.as_i64()).collect();
    let mut done = 0;
    let mut skipped = 0;
    let mut errors = Vec::new();
    for id in ids {
        let t = ledger::txn_info(conn, id)?;
        if t.status != "inbox" {
            skipped += 1;
            continue;
        }
        let Some(s) = hints::suggest(conn, &t)? else {
            skipped += 1;
            continue;
        };
        let kind = s["kind"].as_str().unwrap_or("");
        if kind.is_empty() {
            skipped += 1;
            continue;
        }
        let a = json!({"txn_id": id, "kind": kind, "splits": s["splits"], "vendor": s["vendor"], "recurring_id": s["recurring_id"],
                       "match_txn_id": s["match_txn_id"], "note": s["note"], "tags": s["tags"]});
        match ledger::label_txn(conn, &a) {
            Ok(_) => done += 1,
            Err(e) => errors.push(json!({"id": id, "error": e.to_string()})),
        }
    }
    Ok(json!({"labeled": done, "skipped": skipped, "errors": errors}))
}

pub fn inbox_counts(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT b.entity_id, COUNT(*) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id LEFT JOIN entities en ON en.id=b.entity_id
         WHERE t.status='inbox' AND b.type!='investment' AND (en.books_start IS NULL OR t.date>=en.books_start) GROUP BY b.entity_id",
    )?;
    let mut by = serde_json::Map::new();
    let mut total = 0;
    for r in stmt.query_map([], |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, i64>(1)?)))? {
        let (e, n) = r?;
        total += n;
        by.insert(e.map(|e| e.to_string()).unwrap_or_else(|| "unassigned".into()), json!(n));
    }
    let backlog: i64 = conn.query_row(
        "SELECT COUNT(*) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id JOIN entities en ON en.id=b.entity_id WHERE t.status='inbox' AND b.type!='investment' AND t.date<en.books_start",
        [],
        |r| r.get(0),
    )?;
    let flagged: i64 = conn.query_row("SELECT COUNT(*) FROM bank_txns WHERE flag IS NOT NULL AND status!='removed'", [], |r| r.get(0))?;
    Ok(json!({"total": total, "by_entity": by, "backlog": backlog, "flagged": flagged}))
}

pub fn streak(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT date, labeled, inbox_zero FROM activity ORDER BY date DESC LIMIT 400")?;
    let rows: Vec<(String, i64, i64)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    let today = crate::util::today();
    let mut streak = 0;
    let mut day = today;
    let set: std::collections::HashMap<String, (i64, i64)> = rows.iter().map(|(d, l, z)| (d.clone(), (*l, *z))).collect();
    // Today counts if it already has activity; otherwise the streak runs through yesterday.
    if !set.contains_key(&crate::util::fmt_date(day)) {
        day -= chrono::Duration::days(1);
    }
    while let Some((l, _)) = set.get(&crate::util::fmt_date(day)) {
        if *l == 0 {
            break;
        }
        streak += 1;
        day -= chrono::Duration::days(1);
    }
    let labeled_week: i64 = rows.iter().filter(|(d, ..)| *d >= crate::util::fmt_date(today - chrono::Duration::days(6))).map(|r| r.1).sum();
    let zero_days: i64 = rows.iter().filter(|r| r.2 != 0).count() as i64;
    Ok(json!({"streak": streak, "labeled_week": labeled_week, "inbox_zero_days": zero_days}))
}

// ---------- attachments ----------

pub fn add_attachment(core: &Core, conn: &Connection, args: &Value) -> Result<Value> {
    use base64::Engine;
    let txn_id = args.opt_i64("txn_id");
    let entry_id = args.opt_i64("entry_id");
    if txn_id.is_none() && entry_id.is_none() {
        bail!("Attach to a transaction or entry");
    }
    let filename = args.req_str("filename")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(args.req_str("data_base64")?)?;
    if bytes.len() > 50 * 1024 * 1024 {
        bail!("File is larger than 50 MB");
    }
    let dir = core.files_dir("attachments")?;
    let stored = dir.join(format!("{}-{}", uuid::Uuid::new_v4(), invoices::sanitize(&filename)));
    std::fs::write(&stored, &bytes)?;
    conn.execute(
        "INSERT INTO attachments(bank_txn_id,entry_id,filename,path,mime,size,added_at) VALUES(?,?,?,?,?,?,?)",
        params![txn_id, entry_id, filename, stored.to_string_lossy(), args.opt_str("mime"), bytes.len() as i64, crate::util::now_str()],
    )?;
    Ok(json!({"id": conn.last_insert_rowid()}))
}

pub fn delete_attachment(conn: &Connection, id: i64) -> Result<Value> {
    let path: Option<String> = conn.query_row("SELECT path FROM attachments WHERE id=?", [id], |r| r.get(0)).optional()?;
    conn.execute("DELETE FROM attachments WHERE id=?", [id])?;
    if let Some(p) = path {
        let _ = std::fs::remove_file(p);
    }
    Ok(json!({"ok": true}))
}

pub fn categories_for(conn: &Connection, entity_id: i64) -> Result<Value> {
    accounts::list_ledger_accounts(conn, Some(entity_id))
}
