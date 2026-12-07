//! Rehearses a Plaid re-link on a copy of the real database: every existing
//! account moves to a fake new connection, which "returns" the same history
//! under new ids. A clean merge matches everything and changes no balances.
//!   cargo run -p fincore --release --example relink_rehearsal -- <data_dir>
use fincore::plaid::{adopt_accounts, apply_sync, SyncPage};
use fincore::{api, Core};
use serde_json::{json, Value};

fn main() -> anyhow::Result<()> {
    let dir = std::env::args().nth(1).expect("data dir");
    let core = Core::open(std::path::Path::new(&dir))?;
    let checks = |core: &Core| -> anyhow::Result<Vec<(String, i64)>> {
        let v = api::dispatch(core, "reports.bank_check", json!({}))?;
        Ok(v.as_array().unwrap().iter().map(|c| (c["name"].as_str().unwrap_or("").to_string(), c["difference"].as_i64().unwrap_or(0))).collect())
    };
    let before = checks(&core)?;
    let mut conn = core.conn()?;
    let labeled_before: i64 = conn.query_row("SELECT COUNT(*) FROM bank_txns WHERE status='labeled'", [], |r| r.get(0))?;
    let items: Vec<(String, String, Option<String>)> = conn
        .prepare("SELECT item_id, COALESCE(institution_name,'Bank'), institution_id FROM plaid_items")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (item, inst, inst_id) in items {
        let accts: Vec<(i64, String, Option<String>, String, Option<String>)> = conn
            .prepare("SELECT id, plaid_account_id, mask, type, subtype FROM bank_accounts WHERE item_id=? AND hidden=0 AND track_transactions=1")?
            .query_map([&item], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let n_txns: i64 = conn.query_row(
            "SELECT COUNT(*) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id WHERE b.item_id=? AND t.source='plaid' AND t.status!='removed'",
            [&item],
            |r| r.get(0),
        )?;
        if n_txns == 0 {
            continue;
        }
        let new_item = format!("rehearse-{item}");
        conn.execute(
            "INSERT INTO plaid_items(item_id,access_token,institution_id,institution_name,created_at) VALUES(?,?,?,?,?)",
            rusqlite::params![new_item, "x", inst_id, inst, "2026-10-10"],
        )?;
        let new_accounts: Vec<Value> = accts.iter().map(|a| json!({"account_id": format!("new-{}", a.1), "mask": a.2, "type": a.3, "subtype": a.4})).collect();
        let adopted = adopt_accounts(&mut conn, &new_item, &inst, inst_id.as_deref(), &new_accounts)?;
        let mut added = Vec::new();
        for a in &accts {
            let raws: Vec<(String, String)> = conn
                .prepare("SELECT plaid_txn_id, raw FROM bank_txns WHERE bank_account_id=? AND source='plaid' AND status!='removed' ORDER BY date DESC")?
                .query_map([a.0], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (pid, raw) in raws {
                let mut t: Value = serde_json::from_str(&raw)?;
                t["transaction_id"] = json!(format!("new-{pid}"));
                t["account_id"] = json!(format!("new-{}", a.1));
                if let Some(p) = t["pending_transaction_id"].as_str() {
                    t["pending_transaction_id"] = json!(format!("new-{p}"));
                }
                added.push(t);
            }
        }
        let n = added.len();
        let (stats, _) = apply_sync(&mut conn, &new_item, &inst, SyncPage { added, modified: vec![], removed: vec![], accounts: vec![], cursor: "r".into(), update_status: Some("HISTORICAL_UPDATE_COMPLETE".into()) })?;
        let flagged: i64 = conn.query_row(
            "SELECT COUNT(*) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id WHERE b.item_id=? AND t.flag='missing_after_relink'",
            [&new_item],
            |r| r.get(0),
        )?;
        let removed: i64 = conn.query_row(
            "SELECT COUNT(*) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id WHERE b.item_id=? AND t.status='removed' AND t.relink_pending=0 AND t.plaid_txn_id NOT LIKE 'new-%'",
            [&new_item],
            |r| r.get(0),
        )?;
        println!(
            "{inst} {item}: moved {} accounts (old item emptied: {}), sent {n}, matched {}, added {}, flagged {flagged}, old rows not re-keyed and removed {removed}",
            adopted["moved"].as_array().unwrap().len(),
            !adopted["emptied_items"].as_array().unwrap().is_empty(),
            stats.3,
            stats.0
        );
    }
    let labeled_after: i64 = conn.query_row("SELECT COUNT(*) FROM bank_txns WHERE status='labeled'", [], |r| r.get(0))?;
    drop(conn);
    let after = checks(&core)?;
    println!("labeled: {labeled_before} -> {labeled_after}");
    println!("books vs bank unchanged: {}", before == after);
    if before != after {
        println!("before {before:?}\nafter  {after:?}");
    }
    Ok(())
}
