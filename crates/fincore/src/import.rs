//! History Plaid can't supply: rows from a bank's CSV or statements, and
//! closed accounts that exist only on paper.
//!
//! Rows arrive in Plaid's sign convention (positive = money out). Anything
//! already in the account is left alone, so importing a year-to-date file over
//! a partly synced account adds only the gap, and importing it twice adds nothing.
use crate::util::{self, ArgExt};
use anyhow::{bail, Result};
use chrono::Datelike;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::HashSet;

/// A same-amount row within this many days of an imported one is the same transaction
/// (banks differ on whether they report the swipe date or the posting date).
const WINDOW_DAYS: i64 = 3;

/// { institution, name, mask?, type: depository|credit, subtype?, entity_id, owner?, note?, balance_current? (cents) }
/// For an account that's gone or never linked. Balance defaults to zero (a closed account).
pub fn create_manual_account(conn: &Connection, args: &Value) -> Result<Value> {
    let institution = args.req_str("institution")?;
    let name = args.req_str("name")?;
    let typ = args.opt_str("type").unwrap_or_else(|| "depository".into());
    if !["depository", "credit"].contains(&typ.as_str()) {
        bail!("Type must be depository or credit");
    }
    let entity_id = args.req_i64("entity_id")?;
    let balance = args.opt_i64("balance_current").unwrap_or(0);
    let subtype = args.opt_str("subtype").unwrap_or_else(|| if typ == "credit" { "credit card".into() } else { "checking".into() });
    conn.execute(
        "INSERT INTO bank_accounts(institution,name,mask,type,subtype,owner,entity_id,track_transactions,in_net_worth,hidden,balance_current,balance_updated_at,note)
         VALUES(?,?,?,?,?,?,?,1,?,0,?,?,?)",
        params![
            institution,
            name,
            args.opt_str("mask"),
            typ,
            subtype,
            args.opt_str("owner"),
            entity_id,
            (balance != 0) as i64,
            balance,
            util::now_str(),
            args.opt_str("note")
        ],
    )?;
    let id = conn.last_insert_rowid();
    crate::accounts::update_bank_account(conn, &json!({ "id": id }))
}

fn name_hash(s: &str) -> u64 {
    // FNV-1a: stable across runs, which is what makes a re-import recognise its own rows.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ").bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// { bank_account_id, rows:[{date, amount (cents, + = out), name}], since?, until?, dry_run?, source? }
pub fn import_txns(conn: &mut Connection, args: &Value) -> Result<Value> {
    let bank_id = args.req_i64("bank_account_id")?;
    let rows = args.get("rows").and_then(|v| v.as_array()).ok_or_else(|| anyhow::anyhow!("Missing argument: rows"))?;
    let dry = args.opt_bool("dry_run").unwrap_or(false);
    let since = args.opt_str("since").filter(|s| !s.is_empty());
    let until = args.opt_str("until").filter(|s| !s.is_empty());
    let source = args.opt_str("source").unwrap_or_else(|| "import".into());
    let (track,): (i64,) = conn
        .query_row("SELECT track_transactions FROM bank_accounts WHERE id=?", [bank_id], |r| Ok((r.get(0)?,)))
        .map_err(|_| anyhow::anyhow!("Account {bank_id} not found"))?;
    if track == 0 {
        bail!("This account isn't tracked. Turn tracking on (assign it to a book) first.");
    }

    struct Row {
        date: String,
        amount: i64,
        name: String,
    }
    let mut parsed: Vec<Row> = Vec::new();
    let mut out_of_range = 0;
    for (i, r) in rows.iter().enumerate() {
        let date = r.req_str("date")?;
        util::parse_date(&date).map_err(|_| anyhow::anyhow!("Row {}: bad date {date}", i + 1))?;
        let amount = r.req_i64("amount")?;
        let name = r.opt_str("name").unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            bail!("Row {}: no description", i + 1);
        }
        if since.as_deref().is_some_and(|s| date.as_str() < s) || until.as_deref().is_some_and(|u| date.as_str() > u) {
            out_of_range += 1;
            continue;
        }
        parsed.push(Row { date, amount, name });
    }

    let tx = conn.transaction()?;
    // Existing rows, each able to vouch for one imported row.
    let existing: Vec<(String, i64)> = tx
        .prepare("SELECT date, amount FROM bank_txns WHERE bank_account_id=? AND status!='removed'")?
        .query_map([bank_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut taken: HashSet<usize> = HashSet::new();
    let mut vouched = vec![false; parsed.len()];
    let day = |d: &str| util::parse_date(d).map(|d| d.num_days_from_ce() as i64);
    let existing_days: Vec<i64> = existing.iter().map(|(d, _)| day(d).unwrap_or(i64::MIN)).collect();
    // Exact date first so a near miss can't steal the match from its own twin.
    for pass in 0..2 {
        for (i, p) in parsed.iter().enumerate() {
            if vouched[i] {
                continue;
            }
            let pd = day(&p.date)?;
            let found = existing.iter().enumerate().find(|(j, (_, a))| {
                !taken.contains(j) && *a == p.amount && {
                    let diff = (existing_days[*j] - pd).abs();
                    if pass == 0 { diff == 0 } else { diff <= WINDOW_DAYS }
                }
            });
            if let Some((j, _)) = found {
                taken.insert(j);
                vouched[i] = true;
            }
        }
    }

    let now = util::now_str();
    let mut added = Vec::new();
    let mut seen: std::collections::HashMap<(String, i64, u64), usize> = Default::default();
    for (i, p) in parsed.iter().enumerate() {
        if vouched[i] {
            continue;
        }
        let h = name_hash(&p.name);
        let seq = seen.entry((p.date.clone(), p.amount, h)).or_insert(0);
        let pid = format!("{source}:{bank_id}:{}:{}:{:x}:{}", p.date, p.amount, h, seq);
        *seq += 1;
        if !dry {
            let n = tx.execute(
                "INSERT INTO bank_txns(plaid_txn_id,bank_account_id,date,amount,name,mkey,source,raw,notified_at,created_at)
                 VALUES(?,?,?,?,?,?,?,?,?,?) ON CONFLICT(plaid_txn_id) DO NOTHING",
                params![pid, bank_id, p.date, p.amount, p.name, util::merchant_key(None, &p.name), source, json!({"imported": true}).to_string(), now, now],
            )?;
            if n == 0 {
                continue;
            }
        }
        added.push(json!({"date": p.date, "amount": p.amount, "name": p.name}));
    }
    tx.commit()?;
    Ok(json!({
        "added": added.len(),
        "already_there": vouched.iter().filter(|v| **v).count(),
        "out_of_range": out_of_range,
        "dry_run": dry,
        "rows": added,
    }))
}
