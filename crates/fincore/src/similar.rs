//! "Label the rest like this one": after a label is saved, find the other
//! unlabeled transactions from the same account with the same descriptor, and
//! apply the same label to the ones the user approves.
use crate::accounts;
use crate::ledger::{self, txn_info};
use crate::util::ArgExt;
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashSet;

struct Template {
    kind: String,
    lines: Vec<(i64, i64, Option<i64>, bool, Option<String>)>,
    vendor: Option<String>,
    recurring_id: Option<i64>,
    recurring_name: Option<String>,
    counterpart_account: Option<i64>,
}

fn template(conn: &Connection, txn_id: i64) -> Result<Template> {
    let (eid, kind, vendor, recurring_id, recurring_name): (i64, String, Option<String>, Option<i64>, Option<String>) = conn
        .query_row(
            "SELECT e.id, e.kind, v.name, e.recurring_id, r.name FROM journal_entries e LEFT JOIN vendors v ON v.id=e.vendor_id
             LEFT JOIN recurring r ON r.id=e.recurring_id WHERE e.bank_txn_id=?",
            [txn_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?
        .ok_or_else(|| anyhow!("Label this transaction first"))?;
    let lines = conn
        .prepare("SELECT account_id, amount, client_id, billable, memo FROM journal_lines WHERE entry_id=? AND is_bank_line=0 ORDER BY id")?
        .query_map([eid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let counterpart_account: Option<i64> = conn
        .query_row(
            "SELECT o.bank_account_id FROM bank_txns t JOIN bank_txns o ON o.match_group=t.match_group AND o.id!=t.id WHERE t.id=? LIMIT 1",
            [txn_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(Template { kind, lines, vendor, recurring_id, recurring_name, counterpart_account })
}

pub fn find_counterpart(conn: &Connection, account: i64, amount: i64, date: &str, taken: &HashSet<i64>) -> Result<Option<(i64, String)>> {
    let mut stmt = conn.prepare(
        "SELECT id, date FROM bank_txns WHERE bank_account_id=? AND amount=? AND match_group IS NULL AND status IN ('inbox','labeled')
           AND abs(julianday(date)-julianday(?))<=5 ORDER BY abs(julianday(date)-julianday(?)), id",
    )?;
    let rows: Vec<(i64, String)> = stmt.query_map(params![account, -amount, date, date], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(rows.into_iter().find(|(id, _)| !taken.contains(id)))
}

fn candidates(conn: &Connection, txn_id: i64) -> Result<Vec<(i64, String, i64, String)>> {
    let t = txn_info(conn, txn_id)?;
    let mkey: String = conn.query_row("SELECT mkey FROM bank_txns WHERE id=?", [txn_id], |r| r.get(0))?;
    if mkey.is_empty() {
        return Ok(vec![]);
    }
    let mut stmt = conn.prepare(
        "SELECT t.id, t.date, t.amount, t.name FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id JOIN entities en ON en.id=b.entity_id
         WHERE t.bank_account_id=? AND t.mkey=? AND t.status='inbox' AND t.id!=? AND (t.amount>0)=(?>0) AND t.date>=en.books_start
           AND (en.locked_through IS NULL OR t.date>en.locked_through)
         ORDER BY t.date DESC",
    )?;
    let rows = stmt
        .query_map(params![t.bank_account_id, mkey, txn_id, t.amount], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Proposal for the user to review. Transfers get each row's other side
/// lined up in the same destination account as the original.
pub fn similar(conn: &Connection, txn_id: i64) -> Result<Value> {
    let t = txn_info(conn, txn_id)?;
    if t.status != "labeled" {
        return Ok(json!({"rows": []}));
    }
    let tpl = template(conn, txn_id)?;
    if tpl.kind == "invoice_payment" {
        return Ok(json!({"rows": []}));
    }
    let cands = candidates(conn, txn_id)?;
    let mut taken = HashSet::new();
    let mut rows = Vec::new();
    for (id, date, amount, name) in cands {
        let mut v = json!({"id": id, "date": date, "amount": amount, "name": name, "same_amount": amount == t.amount, "match": null});
        if let Some(acct) = tpl.counterpart_account {
            match find_counterpart(conn, acct, amount, &date, &taken)? {
                Some((mid, mdate)) => {
                    taken.insert(mid);
                    v["match"] = json!({"id": mid, "date": mdate});
                }
                None => v["no_match"] = json!(true),
            }
        }
        rows.push(v);
    }
    let amounts: Vec<i64> = rows.iter().map(|r| r["amount"].as_i64().unwrap().abs()).collect();
    let label: String = conn.query_row(
        "SELECT GROUP_CONCAT(a.name, ' + ') FROM journal_lines l JOIN journal_entries e ON e.id=l.entry_id JOIN ledger_accounts a ON a.id=l.account_id
         WHERE e.bank_txn_id=? AND l.is_bank_line=0",
        [txn_id],
        |r| r.get::<_, Option<String>>(0),
    )?.unwrap_or_default();
    Ok(json!({
        "template": {
            "id": txn_id, "kind": tpl.kind, "label": label, "vendor": tpl.vendor, "recurring_name": tpl.recurring_name,
            "name": t.merchant_name.clone().unwrap_or(t.name.clone()), "amount": t.amount,
            "account_name": accounts::display_name(conn, t.bank_account_id)?,
            "counterpart_account": tpl.counterpart_account.map(|a| accounts::display_name(conn, a)).transpose()?,
        },
        "rows": rows,
        "min": amounts.iter().min(), "max": amounts.iter().max(),
    }))
}

/// { id, txn_ids } — labels each approved row like the template.
pub fn apply(conn: &mut Connection, args: &Value) -> Result<Value> {
    let id = args.req_i64("id")?;
    let wanted: HashSet<i64> = args.get("txn_ids").and_then(|v| v.as_array()).ok_or_else(|| anyhow!("txn_ids required"))?.iter().filter_map(|v| v.as_i64()).collect();
    let tpl = template(conn, id)?;
    if tpl.kind == "invoice_payment" {
        bail!("Invoice payments are labeled one at a time");
    }
    let total: i64 = tpl.lines.iter().map(|l| l.1).sum();
    let tags = crate::tags::names_for(conn, id)?;
    let mut taken = HashSet::new();
    let mut done = 0;
    let mut errors = Vec::new();
    for (cid, date, amount, _) in candidates(conn, id)? {
        if !wanted.contains(&cid) {
            continue;
        }
        let splits: Vec<Value> = if tpl.lines.len() <= 1 || total == 0 {
            tpl.lines.iter().map(|l| json!({"account_id": l.0, "amount": amount, "client_id": l.2, "billable": l.3, "memo": l.4})).collect()
        } else {
            let mut used = 0;
            tpl.lines
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    let a = if i + 1 == tpl.lines.len() { amount - used } else { ((l.1 as f64) * (amount as f64) / (total as f64)).round() as i64 };
                    used += a;
                    json!({"account_id": l.0, "amount": a, "client_id": l.2, "billable": l.3, "memo": l.4})
                })
                .collect()
        };
        let mut a = json!({"txn_id": cid, "kind": tpl.kind, "splits": splits, "vendor": tpl.vendor, "recurring_id": tpl.recurring_id, "tags": tags});
        if let Some(acct) = tpl.counterpart_account {
            if let Some((mid, _)) = find_counterpart(conn, acct, amount, &date, &taken)? {
                taken.insert(mid);
                a["match_txn_id"] = json!(mid);
            }
        }
        match ledger::label_txn(conn, &a) {
            Ok(_) => done += 1,
            Err(e) => errors.push(json!({"id": cid, "error": e.to_string()})),
        }
    }
    Ok(json!({"labeled": done, "errors": errors}))
}
