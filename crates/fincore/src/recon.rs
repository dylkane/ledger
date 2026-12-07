//! Statement reconciliation: tick off book lines until the cleared balance
//! equals the statement's ending balance.
use crate::util::{self, ArgExt};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

fn is_liability(conn: &Connection, account_id: i64) -> Result<bool> {
    let t: String = conn.query_row("SELECT type FROM ledger_accounts WHERE id=?", [account_id], |r| r.get(0))?;
    Ok(t == "liability")
}

fn cleared_before(conn: &Connection, account_id: i64, exclude: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(l.amount),0) FROM journal_lines l JOIN reconciliations r ON r.id=l.recon_id
         WHERE l.account_id=? AND r.status='done' AND r.id!=?",
        params![account_id, exclude],
        |r| r.get(0),
    )?)
}

pub fn accounts_overview(conn: &Connection, entity_id: Option<i64>) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT a.id, a.entity_id, a.name, a.type, e.short_name, e.color,
           (SELECT MAX(statement_date) FROM reconciliations r WHERE r.account_id=a.id AND r.status='done') AS last_done,
           (SELECT id FROM reconciliations r WHERE r.account_id=a.id AND r.status='open') AS open_id,
           (SELECT COALESCE(SUM(amount),0) FROM journal_lines l WHERE l.account_id=a.id) AS book
         FROM ledger_accounts a JOIN entities e ON e.id=a.entity_id
         WHERE a.role IN ('bank','card') AND (?1 IS NULL OR a.entity_id=?1) ORDER BY e.sort, a.number",
    )?;
    let rows: Vec<Value> = stmt
        .query_map([entity_id], |r| {
            let typ: String = r.get(3)?;
            let book: i64 = r.get(8)?;
            Ok(json!({"account_id": r.get::<_, i64>(0)?, "entity_id": r.get::<_, i64>(1)?, "name": r.get::<_, String>(2)?, "type": typ,
                      "entity_short": r.get::<_, String>(4)?, "entity_color": r.get::<_, String>(5)?, "last_reconciled": r.get::<_, Option<String>>(6)?,
                      "open_id": r.get::<_, Option<i64>>(7)?, "book_balance": if typ == "liability" { -book } else { book }}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}

/// { account_id, statement_date, statement_balance (as printed on the statement, cents) }
pub fn start(conn: &Connection, args: &Value) -> Result<Value> {
    let account_id = args.req_i64("account_id")?;
    let date = args.req_str("statement_date")?;
    util::parse_date(&date)?;
    let printed = args.req_i64("statement_balance")?;
    let ledger_bal = if is_liability(conn, account_id)? { -printed } else { printed };
    let open: Option<i64> = conn.query_row("SELECT id FROM reconciliations WHERE account_id=? AND status='open'", [account_id], |r| r.get(0)).optional()?;
    let last: Option<String> = conn.query_row("SELECT MAX(statement_date) FROM reconciliations WHERE account_id=? AND status='done'", [account_id], |r| r.get(0))?;
    if let Some(l) = last {
        if date <= l {
            bail!("This account is already reconciled through {l}");
        }
    }
    let id = match open {
        Some(id) => {
            conn.execute("UPDATE reconciliations SET statement_date=?, statement_balance=? WHERE id=?", params![date, ledger_bal, id])?;
            id
        }
        None => {
            conn.execute(
                "INSERT INTO reconciliations(account_id,statement_date,statement_balance,created_at) VALUES(?,?,?,?)",
                params![account_id, date, ledger_bal, util::now_str()],
            )?;
            conn.last_insert_rowid()
        }
    };
    detail(conn, id)
}

pub fn detail(conn: &Connection, id: i64) -> Result<Value> {
    let (account_id, date, bal, status, completed): (i64, String, i64, String, Option<String>) = conn
        .query_row("SELECT account_id, statement_date, statement_balance, status, completed_at FROM reconciliations WHERE id=?", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .optional()?
        .ok_or_else(|| anyhow!("Reconciliation {id} not found"))?;
    let liab = is_liability(conn, account_id)?;
    let sign = if liab { -1 } else { 1 };
    let begin = cleared_before(conn, account_id, id)?;
    let mut stmt = conn.prepare(
        "SELECT l.id, e.date, COALESCE(t.merchant_name, t.name, e.memo) AS payee, l.amount, l.recon_id, e.kind, t.id
         FROM journal_lines l JOIN journal_entries e ON e.id=l.entry_id LEFT JOIN bank_txns t ON t.id=e.bank_txn_id
         WHERE l.account_id=? AND e.date<=? AND (l.recon_id IS NULL OR l.recon_id=? OR l.recon_id IN (SELECT id FROM reconciliations WHERE status='open' AND id!=?))
         ORDER BY e.date, l.id",
    )?;
    let lines: Vec<Value> = stmt
        .query_map(params![account_id, date, id, id], |r| {
            let rid: Option<i64> = r.get(4)?;
            Ok(json!({"line_id": r.get::<_, i64>(0)?, "date": r.get::<_, String>(1)?, "payee": r.get::<_, Option<String>>(2)?,
                      "amount": r.get::<_, i64>(3)? * sign, "cleared": rid == Some(id), "kind": r.get::<_, String>(5)?, "txn_id": r.get::<_, Option<i64>>(6)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let cleared_now: i64 = lines.iter().filter(|l| l["cleared"] == true).map(|l| l["amount"].as_i64().unwrap()).sum();
    let cleared_balance = begin * sign + cleared_now;
    let statement = bal * sign;
    let bank_id: Option<i64> = conn.query_row("SELECT id FROM bank_accounts WHERE ledger_account_id=?", [account_id], |r| r.get(0)).optional()?;
    let unlabeled: i64 = match bank_id {
        Some(b) => conn.query_row(
            "SELECT COUNT(*) FROM bank_txns t JOIN bank_accounts ba ON ba.id=t.bank_account_id JOIN entities en ON en.id=ba.entity_id
             WHERE t.bank_account_id=? AND t.status='inbox' AND t.pending=0 AND t.date<=? AND t.date>=en.books_start",
            params![b, date],
            |r| r.get(0),
        )?,
        None => 0,
    };
    let name: String = conn.query_row("SELECT name FROM ledger_accounts WHERE id=?", [account_id], |r| r.get(0))?;
    Ok(json!({
        "id": id, "account_id": account_id, "account_name": name, "is_card": liab, "statement_date": date, "statement_balance": statement,
        "status": status, "completed_at": completed, "beginning_balance": begin * sign, "cleared_balance": cleared_balance,
        "difference": statement - cleared_balance, "lines": lines, "unlabeled_count": unlabeled,
    }))
}

/// { id, line_ids:[..], cleared: bool }
pub fn toggle(conn: &Connection, args: &Value) -> Result<Value> {
    let id = args.req_i64("id")?;
    let cleared = args.opt_bool("cleared").unwrap_or(true);
    let status: String = conn.query_row("SELECT status FROM reconciliations WHERE id=?", [id], |r| r.get(0))?;
    if status != "open" {
        bail!("Reopen this reconciliation to change it");
    }
    let ids: Vec<i64> = args.get("line_ids").and_then(|v| v.as_array()).cloned().unwrap_or_default().iter().filter_map(|v| v.as_i64()).collect();
    for lid in ids {
        if cleared {
            conn.execute("UPDATE journal_lines SET recon_id=? WHERE id=? AND (recon_id IS NULL OR recon_id=?)", params![id, lid, id])?;
        } else {
            conn.execute("UPDATE journal_lines SET recon_id=NULL WHERE id=? AND recon_id=?", params![lid, id])?;
        }
    }
    detail(conn, id)
}

pub fn finish(conn: &Connection, id: i64) -> Result<Value> {
    let d = detail(conn, id)?;
    if d["difference"].as_i64() != Some(0) {
        bail!("Cleared balance is off from the statement by {}", crate::ledger::fmt_cents(d["difference"].as_i64().unwrap_or(0).abs()));
    }
    conn.execute("UPDATE reconciliations SET status='done', completed_at=? WHERE id=?", params![util::now_str(), id])?;
    detail(conn, id)
}

pub fn reopen(conn: &Connection, id: i64) -> Result<Value> {
    let (account_id, date): (i64, String) = conn.query_row("SELECT account_id, statement_date FROM reconciliations WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let later: i64 = conn.query_row(
        "SELECT COUNT(*) FROM reconciliations WHERE account_id=? AND status='done' AND statement_date>?",
        params![account_id, date],
        |r| r.get(0),
    )?;
    if later > 0 {
        bail!("Reopen the most recent reconciliation for this account first");
    }
    let open: i64 = conn.query_row("SELECT COUNT(*) FROM reconciliations WHERE account_id=? AND status='open' AND id!=?", params![account_id, id], |r| r.get(0))?;
    if open > 0 {
        bail!("Finish or discard the reconciliation in progress first");
    }
    conn.execute("UPDATE reconciliations SET status='open', completed_at=NULL WHERE id=?", [id])?;
    detail(conn, id)
}

pub fn discard(conn: &Connection, id: i64) -> Result<Value> {
    let status: String = conn.query_row("SELECT status FROM reconciliations WHERE id=?", [id], |r| r.get(0))?;
    if status != "open" {
        bail!("Only an in-progress reconciliation can be discarded");
    }
    conn.execute("UPDATE journal_lines SET recon_id=NULL WHERE recon_id=?", [id])?;
    conn.execute("DELETE FROM reconciliations WHERE id=?", [id])?;
    Ok(json!({"ok": true}))
}

pub fn history(conn: &Connection, account_id: i64) -> Result<Value> {
    let liab = is_liability(conn, account_id)?;
    let mut stmt = conn.prepare("SELECT id, statement_date, statement_balance, status, completed_at FROM reconciliations WHERE account_id=? ORDER BY statement_date DESC")?;
    let rows: Vec<Value> = stmt
        .query_map([account_id], |r| {
            let b: i64 = r.get(2)?;
            Ok(json!({"id": r.get::<_, i64>(0)?, "statement_date": r.get::<_, String>(1)?, "statement_balance": if liab { -b } else { b },
                      "status": r.get::<_, String>(3)?, "completed_at": r.get::<_, Option<String>>(4)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}
