//! Label suggestions. Nothing here writes a label; the UI shows these and the
//! user accepts them explicitly.
use crate::ledger::{self, TxnInfo};
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashMap;

pub fn suggest(conn: &Connection, t: &TxnInfo) -> Result<Option<Value>> {
    let Some(entity_id) = t.entity_id else { return Ok(None) };
    let mut s = base_suggestion(conn, t, entity_id)?;
    // Charges in a tracked recurring series suggest that series (and its
    // category when nothing better is known).
    if let Some((rid, rkind, racct, rname)) = crate::recurring::series_for(conn, t.id)? {
        let dest = crate::recurring::destination(conn, rid)?;
        match &mut s {
            Some(v) => {
                // Same descriptor, different destination (one spouse's Roth vs the other's) isn't this series.
                let other_dest = dest.is_some() && v["counterpart_account"].as_i64().is_some() && v["counterpart_account"].as_i64() != dest;
                if v["recurring_id"].is_null() && v["recurring_cleared"] != true && !other_dest {
                    v["recurring_id"] = json!(rid);
                }
            }
            None => {
                let splits = match racct {
                    Some(a) => json!([{"account_id": a, "amount": t.amount}]),
                    None => json!([]),
                };
                let needs = matches!(rkind.as_str(), "expense" | "income" | "asset");
                let label = match racct {
                    Some(a) => format!("{} · {rname}", conn.query_row("SELECT name FROM ledger_accounts WHERE id=?", [a], |r| r.get::<_, String>(0))?),
                    None => rname.clone(),
                };
                s = Some(json!({
                    "source": "recurring", "kind": if needs && racct.is_none() { "" } else { rkind.as_str() }, "splits": splits,
                    "recurring_id": rid, "label": label, "recurring_name": rname,
                }));
            }
        }
    }
    Ok(s)
}

fn base_suggestion(conn: &Connection, t: &TxnInfo, entity_id: i64) -> Result<Option<Value>> {
    let mkey: String = conn.query_row("SELECT mkey FROM bank_txns WHERE id=?", [t.id], |r| r.get(0))?;
    let matched = from_match(conn, t, entity_id)?;
    if !mkey.is_empty() {
        if let Some(mut s) = from_history(conn, t, entity_id, &mkey)? {
            if let Some(m) = &matched {
                let pairs = (s["kind"] == "transfer" || s["kind"] == "owner") || (m["payroll"] == true && (s["kind"] == "expense" || s["kind"] == "income"));
                if m["kind"] == s["kind"] && pairs {
                    s["match_txn_id"] = m["match_txn_id"].clone();
                    s["label"] = json!(format!("{} · like {} past", m["label"].as_str().unwrap_or(""), s["count"]));
                    // Same descriptor, different destination (one spouse's Roth vs the other's): don't
                    // file it under the other account's recurring series.
                    let hist_dest: Option<i64> = conn
                        .query_row(
                            "SELECT o.bank_account_id FROM bank_txns h JOIN bank_txns o ON o.match_group=h.match_group AND o.id!=h.id WHERE h.id=? LIMIT 1",
                            [s["template_txn_id"].as_i64().unwrap_or(0)],
                            |r| r.get(0),
                        )
                        .optional()?;
                    if hist_dest.is_some() && hist_dest != m["counterpart_account"].as_i64() {
                        s["recurring_id"] = Value::Null;
                        s["recurring_cleared"] = json!(true);
                    }
                    s["counterpart_account"] = m["counterpart_account"].clone();
                }
            }
            return Ok(Some(s));
        }
    }
    // A matching owner move or brokerage deposit is more specific than an old
    // budget-ledger label like "transfer" or "retirement contribution".
    if let Some(m) = &matched {
        if m["kind"] == "owner" || m["counterpart_type"] == "investment" || m["payroll"] == true {
            return Ok(matched);
        }
    }
    if let Some(s) = from_hint(conn, t, entity_id)? {
        return Ok(Some(s));
    }
    Ok(matched)
}

fn from_match(conn: &Connection, t: &TxnInfo, entity_id: i64) -> Result<Option<Value>> {
    let cands = ledger::match_candidates(conn, t.id)?;
    if let Some(c) = cands.as_array().and_then(|a| a.first()) {
        let d1 = crate::util::parse_date(&t.date)?;
        let d2 = crate::util::parse_date(c["date"].as_str().unwrap_or(""))?;
        if (d1 - d2).num_days().abs() <= 4 {
            let kind = ledger::pair_kind(conn, t, c["entity_id"].as_i64())?;
            let other = c["account_name"].as_str().unwrap_or("");
            // A paycheck between a business and the household is wages, not an owner draw.
            let payroll = t.name.to_lowercase().contains("payroll") || c["name"].as_str().unwrap_or("").to_lowercase().contains("payroll");
            if payroll && kind == Some("owner") {
                let household = crate::accounts::entity_kind(conn, entity_id)? == "household";
                let (k, role, label) = if household {
                    ("income", "salary", format!("Salary & Wages · paycheck from {other}"))
                } else {
                    ("expense", "officer_comp", format!("Officer Compensation · paycheck to {other}"))
                };
                if let Ok(acct) = crate::accounts::account_by_role(conn, entity_id, role) {
                    return Ok(Some(json!({
                        "source": "match", "kind": k, "splits": [{"account_id": acct, "amount": t.amount}], "match_txn_id": c["id"],
                        "counterpart_type": c["account_type"], "counterpart_account": c["bank_account_id"], "payroll": true, "label": label,
                    })));
                }
            }
            let label = match kind {
                Some("owner") => {
                    let household = crate::accounts::entity_kind(conn, entity_id)? == "household";
                    let draw = (t.amount > 0) != household;
                    format!("{} · {other}", if draw { "Owner draw" } else { "Owner contribution" })
                }
                _ => format!("Transfer with {other}"),
            };
            return Ok(Some(json!({
                "source": "match",
                "kind": kind.unwrap_or(""),
                "splits": [],
                "match_txn_id": c["id"],
                "counterpart_type": c["account_type"],
                "counterpart_account": c["bank_account_id"],
                "label": label,
            })));
        }
    }
    Ok(None)
}

fn from_history(conn: &Connection, t: &TxnInfo, entity_id: i64, mkey: &str) -> Result<Option<Value>> {
    let mut stmt = conn.prepare(
        "SELECT e.id, e.kind, e.vendor_id, e.recurring_id, e.date FROM bank_txns t
         JOIN journal_entries e ON e.bank_txn_id=t.id
         WHERE t.mkey=? AND e.entity_id=? AND t.id!=? AND (t.amount>0)=(?>0)
         ORDER BY e.date DESC LIMIT 25",
    )?;
    let rows: Vec<(i64, String, Option<i64>, Option<i64>, String)> = stmt
        .query_map(params![mkey, entity_id, t.id, t.amount], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if rows.is_empty() {
        return Ok(None);
    }
    // Most common (kind, offset accounts) signature wins; ties go to the most recent.
    let mut counts: HashMap<String, (usize, usize)> = HashMap::new();
    let mut sigs = Vec::new();
    for (i, (eid, kind, ..)) in rows.iter().enumerate() {
        let accts: Vec<(i64, Option<i64>, i64)> = conn
            .prepare("SELECT account_id, client_id, billable FROM journal_lines WHERE entry_id=? AND is_bank_line=0 ORDER BY id")?
            .query_map([eid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let sig = format!("{kind}|{accts:?}");
        let e = counts.entry(sig.clone()).or_insert((0, i));
        e.0 += 1;
        sigs.push((sig, accts));
    }
    let (best_sig, (count, first_idx)) = counts.into_iter().max_by(|a, b| a.1 .0.cmp(&b.1 .0).then(b.1 .1.cmp(&a.1 .1))).unwrap();
    let (_, accts) = sigs.iter().find(|(s, _)| *s == best_sig).unwrap();
    let (eid, kind, vendor_id, recurring_id, last_date) = &rows[first_idx];
    let splits: Vec<Value> = if accts.len() == 1 {
        let (a, c, b) = accts[0];
        vec![json!({"account_id": a, "amount": t.amount, "client_id": c, "billable": b != 0})]
    } else {
        // Multi-way split: reuse the same proportions.
        let prev: Vec<i64> = conn
            .prepare("SELECT amount FROM journal_lines WHERE entry_id=? AND is_bank_line=0 ORDER BY id")?
            .query_map([eid], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let prev_total: i64 = prev.iter().sum();
        let mut out = Vec::new();
        let mut used = 0;
        for (i, ((a, c, b), p)) in accts.iter().zip(prev.iter()).enumerate() {
            let amt = if i + 1 == accts.len() {
                t.amount - used
            } else if prev_total != 0 {
                ((*p as f64) * (t.amount as f64) / (prev_total as f64)).round() as i64
            } else {
                0
            };
            used += amt;
            out.push(json!({"account_id": a, "amount": amt, "client_id": c, "billable": *b != 0}));
        }
        out
    };
    let vendor: Option<String> = match vendor_id {
        Some(v) => conn.query_row("SELECT name FROM vendors WHERE id=?", [v], |r| r.get(0)).optional()?,
        None => None,
    };
    let label = label_for(conn, kind, &splits)?;
    let template_txn: Option<i64> = conn.query_row("SELECT bank_txn_id FROM journal_entries WHERE id=?", [eid], |r| r.get(0))?;
    Ok(Some(json!({
        "source": "history",
        "kind": kind,
        "splits": splits,
        "vendor": vendor,
        "recurring_id": recurring_id,
        "count": count,
        "last_date": last_date,
        "label": label,
        "template_txn_id": template_txn,
        "tags": match template_txn { Some(id) => crate::tags::names_for(conn, id)?, None => vec![] },
    })))
}

fn from_hint(conn: &Connection, t: &TxnInfo, entity_id: i64) -> Result<Option<Value>> {
    let hint: Option<(String, Option<String>, Option<i64>, Option<String>)> = conn
        .query_row(
            "SELECT h.source, h.kind, h.account_id, h.note FROM label_hints h JOIN bank_txns b ON b.plaid_txn_id=h.plaid_txn_id WHERE b.id=?",
            [t.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((source, Some(kind), account_id, note)) = hint else { return Ok(None) };
    let account_id = match account_id {
        Some(a) => {
            let ae: i64 = conn.query_row("SELECT entity_id FROM ledger_accounts WHERE id=?", [a], |r| r.get(0))?;
            if ae != entity_id {
                return Ok(None);
            }
            a
        }
        None => return Ok(None),
    };
    let splits = vec![json!({"account_id": account_id, "amount": t.amount})];
    let mut match_id = Value::Null;
    if kind == "transfer" {
        if let Some(c) = ledger::match_candidates(conn, t.id)?.as_array().and_then(|a| a.first()) {
            match_id = c["id"].clone();
        }
    }
    Ok(Some(json!({
        "source": source,
        "kind": kind,
        "splits": splits,
        "note": note,
        "match_txn_id": match_id,
        "label": label_for(conn, &kind, &splits)?,
    })))
}

fn label_for(conn: &Connection, kind: &str, splits: &[Value]) -> Result<String> {
    if splits.len() > 1 {
        return Ok(format!("Split across {} categories", splits.len()));
    }
    let Some(a) = splits.first().and_then(|s| s["account_id"].as_i64()) else { return Ok(kind.to_string()) };
    let name: String = conn.query_row("SELECT name FROM ledger_accounts WHERE id=?", [a], |r| r.get(0))?;
    Ok(match kind {
        "transfer" => "Transfer between accounts".into(),
        "payroll" => "Payroll (Gusto)".into(),
        _ => name,
    })
}
