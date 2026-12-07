use crate::accounts::{self, get_secret, set_secret};
use crate::ledger;
use crate::util::{self, ArgExt};
use crate::Core;
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug)]
pub struct PlaidError {
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for PlaidError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Plaid {}: {}", self.code, self.message)
    }
}
impl std::error::Error for PlaidError {}

pub struct Client {
    base: String,
    client_id: String,
    secret: String,
    agent: ureq::Agent,
}

impl Client {
    pub fn from_db(core: &Core, conn: &Connection) -> Result<Client> {
        let client_id = get_secret(conn, "plaid_client_id")?.filter(|s| !s.is_empty()).ok_or_else(|| anyhow!("Add your Plaid keys in Settings"))?;
        let secret = get_secret(conn, "plaid_secret")?.filter(|s| !s.is_empty()).ok_or_else(|| anyhow!("Add your Plaid keys in Settings"))?;
        let env = get_secret(conn, "plaid_env")?.unwrap_or_else(|| "production".into());
        let base = if !core.plaid_base.is_empty() {
            core.plaid_base.clone()
        } else {
            match env.as_str() {
                "sandbox" => "https://sandbox.plaid.com".into(),
                _ => "https://production.plaid.com".into(),
            }
        };
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(90)))
            .build()
            .into();
        Ok(Client { base, client_id, secret, agent })
    }

    pub fn post(&self, path: &str, mut body: Value) -> Result<Value> {
        body["client_id"] = json!(self.client_id);
        body["secret"] = json!(self.secret);
        let mut resp = self
            .agent
            .post(&format!("{}{}", self.base, path))
            .header("Content-Type", "application/json")
            .header("Plaid-Version", "2020-09-14")
            .send_json(&body)
            .map_err(|e| anyhow!("Couldn't reach Plaid: {e}"))?;
        let status = resp.status().as_u16();
        let v: Value = resp.body_mut().with_config().limit(64 * 1024 * 1024).read_json().map_err(|e| anyhow!("Bad response from Plaid: {e}"))?;
        if status >= 400 {
            return Err(PlaidError {
                code: v["error_code"].as_str().unwrap_or("UNKNOWN").to_string(),
                message: v["display_message"].as_str().or(v["error_message"].as_str()).unwrap_or("Unknown error").to_string(),
            }
            .into());
        }
        Ok(v)
    }
}

fn cents(v: &Value) -> Option<i64> {
    v.as_f64().map(util::dollars_to_cents)
}

// ---------- setup ----------

pub fn save_keys(conn: &Connection, args: &Value) -> Result<Value> {
    let id = args.req_str("client_id")?;
    let secret = args.req_str("secret")?;
    let env = args.opt_str("env").unwrap_or_else(|| "production".into());
    if !["production", "sandbox"].contains(&env.as_str()) {
        bail!("Environment must be production or sandbox");
    }
    set_secret(conn, "plaid_client_id", id.trim())?;
    set_secret(conn, "plaid_secret", secret.trim())?;
    set_secret(conn, "plaid_env", &env)?;
    Ok(json!({"ok": true}))
}

#[allow(clippy::too_many_arguments)]
fn upsert_account(conn: &Connection, aid: &str, item: &str, inst: &str, name: &str, official: Option<&str>, typ: &str, subtype: Option<&str>, mask: Option<&str>) -> Result<usize> {
    let exists: Option<i64> = conn.query_row("SELECT id FROM bank_accounts WHERE plaid_account_id=?", [aid], |r| r.get(0)).optional()?;
    if let Some(id) = exists {
        conn.execute(
            "UPDATE bank_accounts SET item_id=?, name=?, official_name=?, type=?, subtype=?, mask=? WHERE id=?",
            params![item, name, official, typ, subtype, mask, id],
        )?;
        return Ok(0);
    }
    // A second Plaid link to the same real account would double-count net worth.
    let dup: Option<i64> = conn
        .query_row(
            "SELECT id FROM bank_accounts WHERE institution=? AND mask IS ? AND type=? AND name=? AND hidden=0",
            params![inst, mask, typ, name],
            |r| r.get(0),
        )
        .optional()?;
    let track = matches!(typ, "depository" | "credit") as i64;
    conn.execute(
        "INSERT INTO bank_accounts(plaid_account_id,item_id,institution,name,official_name,type,subtype,mask,track_transactions,hidden,in_net_worth,note)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
        params![aid, item, inst, name, official, typ, subtype, mask, track, dup.is_some() as i64, dup.is_none() as i64,
                dup.map(|_| "Duplicate Plaid link of another account; hidden".to_string())],
    )?;
    Ok(1)
}

// ---------- sync ----------

pub fn sync_all(core: &Core) -> Result<Value> {
    let conn = core.conn()?;
    let client = Client::from_db(core, &conn)?;
    let items: Vec<(String, String, Option<String>, Option<String>)> = conn
        .prepare("SELECT item_id, access_token, cursor, institution_name FROM plaid_items ORDER BY created_at")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    drop(conn);
    let first_sync = {
        let c = core.conn()?;
        c.query_row("SELECT COUNT(*) FROM bank_txns", [], |r| r.get::<_, i64>(0))? == 0
    };
    let mut report = Vec::new();
    let mut new_ids: Vec<i64> = Vec::new();
    for (item_id, token, cursor, inst) in items {
        let r = sync_item(core, &client, &item_id, &token, cursor);
        let mut conn = core.conn()?;
        match r {
            Ok(page) => match apply_sync(&mut conn, &item_id, inst.as_deref().unwrap_or("Bank"), page) {
                Ok((stats, ids)) => {
                    new_ids.extend(ids);
                    report.push(json!({"item_id": item_id, "institution": inst, "ok": true, "added": stats.0, "modified": stats.1, "removed": stats.2, "matched": stats.3}));
                }
                Err(e) => report.push(json!({"item_id": item_id, "institution": inst, "ok": false, "error": e.to_string()})),
            },
            Err(e) => {
                let (code, msg) = match e.downcast_ref::<PlaidError>() {
                    Some(p) => (p.code.clone(), p.message.clone()),
                    None => ("NETWORK".into(), e.to_string()),
                };
                conn.execute("UPDATE plaid_items SET error_code=?, error_message=?, last_sync=? WHERE item_id=?", params![code, msg, util::now_str(), item_id])?;
                report.push(json!({"item_id": item_id, "institution": inst, "ok": false, "error_code": code, "error": msg}));
            }
        }
        if let Err(e) = refresh_balances(core, &client, &item_id, &token) {
            report.push(json!({"item_id": item_id, "institution": inst, "ok": false, "balances_error": e.to_string()}));
        }
        match sync_investment_moves(core, &client, &item_id, &token) {
            Ok(n) if n > 0 => report.push(json!({"item_id": item_id, "institution": inst, "investment_moves": n})),
            Ok(_) => {}
            Err(e) => report.push(json!({"item_id": item_id, "institution": inst, "investments_error": e.to_string()})),
        }
    }
    let conn = core.conn()?;
    if first_sync {
        // Don't notify about history on the very first import.
        conn.execute("UPDATE bank_txns SET notified_at=?", [util::now_str()])?;
        new_ids.clear();
    }
    accounts::set_setting(&conn, "last_sync", &json!(util::now_str()))?;
    Ok(json!({"items": report, "new_txn_ids": new_ids, "first_sync": first_sync}))
}

pub struct SyncPage {
    pub added: Vec<Value>,
    pub modified: Vec<Value>,
    pub removed: Vec<Value>,
    pub accounts: Vec<Value>,
    pub cursor: String,
    /// Plaid's transactions_update_status: NOT_READY, INITIAL_UPDATE_COMPLETE or HISTORICAL_UPDATE_COMPLETE.
    pub update_status: Option<String>,
}

fn sync_item(_core: &Core, client: &Client, _item_id: &str, token: &str, cursor: Option<String>) -> Result<SyncPage> {
    let start_cursor = cursor.clone();
    'restart: for _attempt in 0..3 {
        let mut page = SyncPage { added: vec![], modified: vec![], removed: vec![], accounts: vec![], cursor: start_cursor.clone().unwrap_or_default(), update_status: None };
        loop {
            let mut body = json!({"access_token": token, "count": 500, "options": {"include_personal_finance_category": true}});
            if !page.cursor.is_empty() {
                body["cursor"] = json!(page.cursor);
            }
            let v = match client.post("/transactions/sync", body) {
                Ok(v) => v,
                Err(e) => {
                    if let Some(p) = e.downcast_ref::<PlaidError>() {
                        if p.code == "TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION" {
                            continue 'restart;
                        }
                    }
                    return Err(e);
                }
            };
            let arr = |k: &str| v[k].as_array().cloned().unwrap_or_default();
            page.added.extend(arr("added"));
            page.modified.extend(arr("modified"));
            page.removed.extend(arr("removed"));
            page.accounts = arr("accounts");
            page.cursor = v["next_cursor"].as_str().unwrap_or("").to_string();
            page.update_status = v["transactions_update_status"].as_str().map(String::from);
            if !v["has_more"].as_bool().unwrap_or(false) {
                return Ok(page);
            }
        }
    }
    bail!("Plaid kept changing during sync; try again in a minute")
}

fn txn_fields(t: &Value) -> Fields {
    let pfc = &t["personal_finance_category"];
    (
        t["date"].as_str().unwrap_or("").to_string(),
        t["authorized_date"].as_str().map(String::from),
        cents(&t["amount"]).unwrap_or(0),
        t["name"].as_str().or(t["merchant_name"].as_str()).unwrap_or("Transaction").to_string(),
        t["merchant_name"].as_str().map(String::from),
        pfc["primary"].as_str().map(String::from),
        pfc["detailed"].as_str().map(String::from),
        t["pending"].as_bool().unwrap_or(false),
        t["pending_transaction_id"].as_str().map(String::from),
        t["payment_channel"].as_str().map(String::from),
        t["logo_url"].as_str().or(t["counterparties"][0]["logo_url"].as_str()).map(String::from),
    )
}

/// Applies one item's sync results atomically. Returns (added, modified, removed,
/// matched to rows from an earlier connection) and new inbox ids worth announcing.
pub fn apply_sync(conn: &mut Connection, item_id: &str, inst: &str, page: SyncPage) -> Result<((usize, usize, usize, usize), Vec<i64>)> {
    let tx = conn.transaction()?;
    for a in &page.accounts {
        upsert_account(
            &tx,
            a["account_id"].as_str().unwrap_or(""),
            item_id,
            inst,
            a["name"].as_str().unwrap_or("Account"),
            a["official_name"].as_str(),
            a["type"].as_str().unwrap_or("other"),
            a["subtype"].as_str(),
            a["mask"].as_str(),
        )?;
    }
    let mut new_ids = Vec::new();
    let mut n_added = 0;
    let mut n_matched = 0;
    let mut rows: Vec<Added> = Vec::new();
    for t in &page.added {
        let pid = t["transaction_id"].as_str().unwrap_or("").to_string();
        let aid = t["account_id"].as_str().unwrap_or("");
        let Some((bank_id, track)) = tx
            .query_row("SELECT id, track_transactions FROM bank_accounts WHERE plaid_account_id=?", [aid], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .optional()?
        else {
            continue;
        };
        if track == 0 || tx.query_row("SELECT 1 FROM bank_txns WHERE plaid_txn_id=?", [&pid], |_| Ok(())).optional()?.is_some() {
            continue;
        }
        let f = txn_fields(t);
        let mkey = util::merchant_key(f.4.as_deref(), &f.3);
        rows.push(Added { t, pid, bank_id, mkey, f });
    }
    let claims = relink_claims(&tx, &rows)?;
    // History from a fresh link isn't news; only recent charges get a notification.
    let quiet_before = util::fmt_date(util::today() - chrono::Duration::days(7));
    for (i, r) in rows.iter().enumerate() {
        let (date, auth, amount, name, merchant, cat, det, pending, pending_id, channel, logo) = r.f.clone();
        if let Some(&old) = claims.get(&i) {
            rekey_relinked(&tx, old, &r.pid, r.t, &date, auth.as_deref(), pending, pending_id.as_deref())?;
            n_matched += 1;
            continue;
        }
        let quiet = date < quiet_before;
        let inserted = tx.execute(
            "INSERT INTO bank_txns(plaid_txn_id,bank_account_id,date,authorized_date,amount,name,merchant_name,mkey,category,category_detailed,pending,pending_txn_id,payment_channel,logo_url,source,raw,notified_at,created_at)
             VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,'plaid',?,?,?) ON CONFLICT(plaid_txn_id) DO NOTHING",
            params![r.pid, r.bank_id, date, auth, amount, name, merchant, r.mkey, cat, det, pending as i64, pending_id, channel, logo, r.t.to_string(), quiet.then(util::now_str), util::now_str()],
        )?;
        if inserted == 0 {
            continue;
        }
        n_added += 1;
        let new_id = tx.last_insert_rowid();
        let carried = match &pending_id {
            Some(p) => carry_pending_label(&tx, p, new_id, amount, &date)?,
            None => false,
        };
        if !carried && !quiet {
            new_ids.push(new_id);
        }
    }
    let mut n_mod = 0;
    for t in &page.modified {
        let pid = t["transaction_id"].as_str().unwrap_or("");
        let (date, auth, amount, name, merchant, cat, det, pending, pending_id, channel, logo) = txn_fields(t);
        let existing: Option<(i64, i64, String)> = tx
            .query_row("SELECT id, amount, status FROM bank_txns WHERE plaid_txn_id=?", [pid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let Some((id, old_amount, status)) = existing else { continue };
        let mkey = util::merchant_key(merchant.as_deref(), &name);
        tx.execute(
            "UPDATE bank_txns SET date=?, authorized_date=?, amount=?, name=?, merchant_name=?, mkey=?, category=?, category_detailed=?, pending=?, pending_txn_id=?, payment_channel=?, logo_url=?, raw=? WHERE id=?",
            params![date, auth, amount, name, merchant, mkey, cat, det, pending as i64, pending_id, channel, logo, t.to_string(), id],
        )?;
        if status == "labeled" {
            adjust_labeled(&tx, id, old_amount, amount, &date)?;
        }
        n_mod += 1;
    }
    let mut n_rem = 0;
    for r in &page.removed {
        let pid = r["transaction_id"].as_str().unwrap_or("");
        let existing: Option<(i64, String, i64)> =
            tx.query_row("SELECT id, status, pending FROM bank_txns WHERE plaid_txn_id=?", [pid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
        let Some((id, status, pending)) = existing else { continue };
        n_rem += 1;
        if status == "labeled" {
            if ledger::delete_bank_entry(&tx, id).is_err() {
                tx.execute("UPDATE bank_txns SET flag='removed_by_bank' WHERE id=?", [id])?;
                continue;
            }
        }
        if pending != 0 {
            // Pending rows that posted already handed their label to the posted row.
            tx.execute("UPDATE attachments SET bank_txn_id=NULL WHERE bank_txn_id=?", [id])?;
            ledger::unmatch(&tx, id)?;
        }
        tx.execute("UPDATE bank_txns SET status='removed', flag=NULL WHERE id=?", [id])?;
    }
    tx.execute(
        "UPDATE plaid_items SET cursor=?, last_sync=?, error_code=NULL, error_message=NULL, history_status=COALESCE(?, history_status) WHERE item_id=?",
        params![page.cursor, util::now_str(), page.update_status, item_id],
    )?;
    if page.update_status.as_deref() == Some("HISTORICAL_UPDATE_COMPLETE") {
        finish_relink(&tx, item_id)?;
    }
    tx.commit()?;
    Ok(((n_added, n_mod, n_rem, n_matched), new_ids))
}

type Fields = (String, Option<String>, i64, String, Option<String>, Option<String>, Option<String>, bool, Option<String>, Option<String>, Option<String>);

struct Added<'a> {
    t: &'a Value,
    pid: String,
    bank_id: i64,
    mkey: String,
    f: Fields,
}

/// After a re-link, pairs incoming transactions with the rows Ledger already had
/// for that account (same amount, within 5 days, same description or merchant),
/// so labels stay put and only missing history is added. A leftover pair with
/// the same account, amount and date is matched only when it's the only one on
/// both sides. Returns incoming index -> existing bank_txns id.
fn relink_claims(tx: &Connection, rows: &[Added]) -> Result<std::collections::HashMap<usize, i64>> {
    let mut out = std::collections::HashMap::new();
    let banks: std::collections::BTreeSet<i64> = rows.iter().map(|r| r.bank_id).collect();
    let mut old: Vec<(i64, i64, String, i64, String, String, bool)> = Vec::new();
    for b in banks {
        let mut stmt = tx.prepare("SELECT id, bank_account_id, date, amount, name, mkey, pending FROM bank_txns WHERE bank_account_id=? AND relink_pending=1")?;
        for r in stmt.query_map([b], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get::<_, i64>(6)? != 0)))? {
            old.push(r?);
        }
    }
    if old.is_empty() {
        return Ok(out);
    }
    let gap = |a: &str, b: &str| match (util::parse_date(a), util::parse_date(b)) {
        (Ok(x), Ok(y)) => (x - y).num_days().abs(),
        _ => i64::MAX,
    };
    let mut taken = std::collections::HashSet::new();
    for (i, r) in rows.iter().enumerate() {
        let best = old
            .iter()
            .filter(|o| !taken.contains(&o.0) && o.1 == r.bank_id && o.3 == r.f.2)
            .filter_map(|o| {
                let g = gap(&o.2, &r.f.0);
                let tier = if o.4 == r.f.3 { 0 } else if o.5 == r.mkey { 1 } else { return None };
                (g <= 5).then_some(((tier, g, o.6 != r.f.7), o.0))
            })
            .min_by_key(|x| x.0)
            .map(|x| x.1);
        if let Some(id) = best {
            taken.insert(id);
            out.insert(i, id);
        }
    }
    for (i, r) in rows.iter().enumerate() {
        if out.contains_key(&i) {
            continue;
        }
        let same = |date: &str, amount: i64, bank: i64| bank == r.bank_id && amount == r.f.2 && date == r.f.0;
        let olds: Vec<i64> = old.iter().filter(|o| !taken.contains(&o.0) && same(&o.2, o.3, o.1)).map(|o| o.0).collect();
        let news = rows.iter().enumerate().filter(|(j, x)| !out.contains_key(j) && same(&x.f.0, x.f.2, x.bank_id)).count();
        if olds.len() == 1 && news == 1 {
            taken.insert(olds[0]);
            out.insert(i, olds[0]);
        }
    }
    Ok(out)
}

/// Gives an existing row the new connection's transaction id, keeping its
/// description (recurring series key off it) and its label.
#[allow(clippy::too_many_arguments)]
fn rekey_relinked(tx: &Connection, id: i64, pid: &str, t: &Value, date: &str, auth: Option<&str>, pending: bool, pending_id: Option<&str>) -> Result<()> {
    let (was_pending, amount, status): (i64, i64, String) = tx.query_row("SELECT pending, amount, status FROM bank_txns WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    tx.execute(
        "UPDATE bank_txns SET plaid_txn_id=?, pending=?, pending_txn_id=?, raw=?, relink_pending=0 WHERE id=?",
        params![pid, pending as i64, pending_id, t.to_string(), id],
    )?;
    if was_pending != 0 && !pending {
        tx.execute("UPDATE bank_txns SET date=?, authorized_date=? WHERE id=?", params![date, auth, id])?;
        if status == "labeled" {
            adjust_labeled(tx, id, amount, amount, date)?;
        }
    }
    Ok(())
}

/// Once Plaid has sent the full history, anything the new connection didn't
/// send back is either a stale pending charge (dropped if unlabeled) or needs a
/// look. Some banks (Discover) share only ~90 days however much is asked for, so
/// rows older than the earliest one the new connection sent are simply kept.
fn finish_relink(tx: &Connection, item_id: &str) -> Result<()> {
    let accounts: Vec<i64> = tx.prepare("SELECT id FROM bank_accounts WHERE item_id=?")?.query_map([item_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for b in accounts {
        let reach: Option<String> = tx.query_row(
            "SELECT MIN(date) FROM bank_txns WHERE bank_account_id=? AND relink_pending=0 AND source='plaid' AND status!='removed'",
            [b],
            |r| r.get(0),
        )?;
        let reach = reach.unwrap_or_else(|| "9999-12-31".into());
        tx.execute("UPDATE bank_txns SET relink_pending=0 WHERE relink_pending=1 AND bank_account_id=? AND date<?", params![b, reach])?;
        tx.execute("UPDATE bank_txns SET status='removed', relink_pending=0 WHERE relink_pending=1 AND pending=1 AND status='inbox' AND bank_account_id=?", [b])?;
        tx.execute("UPDATE bank_txns SET relink_pending=0, flag='missing_after_relink' WHERE relink_pending=1 AND bank_account_id=?", [b])?;
    }
    Ok(())
}

/// A new link to a bank Ledger already has: each account it shares with an
/// older connection (same institution, mask and type) moves onto the new
/// connection with its history and labels, instead of becoming a hidden duplicate.
/// Its rows then wait to be matched against the new connection's fuller history.
pub fn adopt_accounts(conn: &mut Connection, item_id: &str, inst: &str, inst_id: Option<&str>, accounts: &[Value]) -> Result<Value> {
    let tx = conn.transaction()?;
    let mut moved = Vec::new();
    let mut old_items = std::collections::BTreeSet::new();
    for a in accounts {
        let aid = a["account_id"].as_str().unwrap_or("");
        if tx.query_row("SELECT 1 FROM bank_accounts WHERE plaid_account_id=?", [aid], |_| Ok(())).optional()?.is_some() {
            continue;
        }
        let found: Option<(i64, Option<String>)> = tx
            .query_row(
                "SELECT b.id, b.item_id FROM bank_accounts b LEFT JOIN plaid_items i ON i.item_id=b.item_id
                 WHERE (b.institution=?1 OR (?2 IS NOT NULL AND i.institution_id=?2)) AND b.mask IS ?3 AND b.type=?4
                   AND (b.subtype IS ?5 OR b.subtype IS NULL OR ?5 IS NULL) AND b.hidden=0 AND COALESCE(b.item_id,'')!=?6
                 ORDER BY b.id LIMIT 1",
                params![inst, inst_id, a["mask"].as_str(), a["type"].as_str().unwrap_or("other"), a["subtype"].as_str(), item_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((bid, old)) = found else { continue };
        tx.execute("UPDATE bank_accounts SET plaid_account_id=?, item_id=? WHERE id=?", params![aid, item_id, bid])?;
        tx.execute("UPDATE bank_txns SET relink_pending=1 WHERE bank_account_id=? AND source='plaid' AND status!='removed'", [bid])?;
        moved.push(json!({"bank_account_id": bid, "name": accounts::display_name(&tx, bid)?}));
        if let Some(o) = old {
            old_items.insert(o);
        }
    }
    let mut emptied = Vec::new();
    let mut kept = Vec::new();
    for o in old_items {
        let left: Vec<String> = tx
            .prepare("SELECT id FROM bank_accounts WHERE item_id=?")?
            .query_map([&o], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(|id| accounts::display_name(&tx, id))
            .collect::<Result<_>>()?;
        if left.is_empty() {
            emptied.push(o);
        } else {
            kept.push(json!({"item_id": o, "accounts": left}));
        }
    }
    tx.commit()?;
    Ok(json!({"moved": moved, "emptied_items": emptied, "kept_items": kept}))
}

/// A pending charge was labeled, then posted under a new transaction id.
fn carry_pending_label(tx: &Connection, pending_plaid_id: &str, new_id: i64, amount: i64, date: &str) -> Result<bool> {
    let old: Option<(i64, String, Option<String>)> = tx
        .query_row("SELECT id, status, match_group FROM bank_txns WHERE plaid_txn_id=?", [pending_plaid_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let Some((old_id, status, group)) = old else { return Ok(false) };
    tx.execute("UPDATE attachments SET bank_txn_id=? WHERE bank_txn_id=?", params![new_id, old_id])?;
    if group.is_some() {
        tx.execute("UPDATE bank_txns SET match_group=? WHERE id=?", params![group, new_id])?;
        tx.execute("UPDATE bank_txns SET match_group=NULL WHERE id=?", [old_id])?;
    }
    match status.as_str() {
        "labeled" => {
            let old_amount: i64 = tx.query_row("SELECT amount FROM bank_txns WHERE id=?", [old_id], |r| r.get(0))?;
            tx.execute("UPDATE journal_entries SET bank_txn_id=?, date=? WHERE bank_txn_id=?", params![new_id, date, old_id])?;
            tx.execute("UPDATE bank_txns SET status='labeled' WHERE id=?", [new_id])?;
            tx.execute("UPDATE bank_txns SET status='removed' WHERE id=?", [old_id])?;
            adjust_labeled(tx, new_id, old_amount, amount, date)?;
            Ok(true)
        }
        "ignored" => {
            tx.execute("UPDATE bank_txns SET status='ignored' WHERE id=?", [new_id])?;
            tx.execute("UPDATE bank_txns SET status='removed' WHERE id=?", [old_id])?;
            Ok(true)
        }
        _ => {
            tx.execute("UPDATE bank_txns SET notified_at=(SELECT notified_at FROM bank_txns WHERE id=?) WHERE id=?", params![old_id, new_id])?;
            tx.execute("UPDATE bank_txns SET status='removed' WHERE id=?", [old_id])?;
            let notified: Option<String> = tx.query_row("SELECT notified_at FROM bank_txns WHERE id=?", [new_id], |r| r.get(0))?;
            Ok(notified.is_some())
        }
    }
}

/// Amount changed after labeling (tips, currency). A single-category label
/// just follows the new amount; splits go back to the inbox for review.
fn adjust_labeled(tx: &Connection, txn_id: i64, old_amount: i64, new_amount: i64, date: &str) -> Result<()> {
    let Some(eid) = tx.query_row("SELECT id FROM journal_entries WHERE bank_txn_id=?", [txn_id], |r| r.get::<_, i64>(0)).optional()? else {
        return Ok(());
    };
    tx.execute("UPDATE journal_entries SET date=? WHERE id=?", params![date, eid])?;
    if old_amount == new_amount {
        return Ok(());
    }
    let offsets: i64 = tx.query_row("SELECT COUNT(*) FROM journal_lines WHERE entry_id=? AND is_bank_line=0", [eid], |r| r.get(0))?;
    let billed: i64 = tx.query_row(
        "SELECT COUNT(*) FROM invoice_lines il JOIN journal_lines l ON l.id=il.source_line_id WHERE l.entry_id=?",
        [eid],
        |r| r.get(0),
    )?;
    if offsets == 1 && billed == 0 {
        tx.execute("UPDATE journal_lines SET amount=? WHERE entry_id=? AND is_bank_line=1", params![-new_amount, eid])?;
        tx.execute("UPDATE journal_lines SET amount=? WHERE entry_id=? AND is_bank_line=0", params![new_amount, eid])?;
        tx.execute("UPDATE bank_txns SET flag='amount_changed' WHERE id=?", [txn_id])?;
    } else {
        tx.execute("UPDATE journal_lines SET amount=? WHERE entry_id=? AND is_bank_line=1", params![-new_amount, eid])?;
        let diff = new_amount - old_amount;
        let suspense: i64 = tx.query_row(
            "SELECT a.id FROM ledger_accounts a JOIN journal_entries e ON e.entity_id=a.entity_id WHERE e.id=? AND a.role='suspense'",
            [eid],
            |r| r.get(0),
        )?;
        tx.execute("INSERT INTO journal_lines(entry_id,account_id,amount,memo) VALUES(?,?,?,'Bank changed the amount')", params![eid, suspense, diff])?;
        tx.execute("UPDATE bank_txns SET flag='amount_changed' WHERE id=?", [txn_id])?;
    }
    Ok(())
}

pub fn refresh_balances(core: &Core, client: &Client, item_id: &str, token: &str) -> Result<()> {
    let v = client.post("/accounts/get", json!({"access_token": token}))?;
    let conn = core.conn()?;
    let inst: Option<String> = conn.query_row("SELECT institution_name FROM plaid_items WHERE item_id=?", [item_id], |r| r.get(0))?;
    let today = util::today_str();
    for a in v["accounts"].as_array().cloned().unwrap_or_default() {
        let aid = a["account_id"].as_str().unwrap_or("");
        upsert_account(&conn, aid, item_id, inst.as_deref().unwrap_or("Bank"), a["name"].as_str().unwrap_or("Account"), a["official_name"].as_str(), a["type"].as_str().unwrap_or("other"), a["subtype"].as_str(), a["mask"].as_str())?;
        let b = &a["balances"];
        let cur = cents(&b["current"]);
        conn.execute(
            "UPDATE bank_accounts SET balance_current=?, balance_available=?, balance_limit=?, balance_updated_at=? WHERE plaid_account_id=?",
            params![cur, cents(&b["available"]), cents(&b["limit"]), util::now_str(), aid],
        )?;
        if let Some(c) = cur {
            conn.execute(
                "INSERT INTO balance_history(bank_account_id,date,current) SELECT id,?,? FROM bank_accounts WHERE plaid_account_id=?
                 ON CONFLICT(bank_account_id,date) DO UPDATE SET current=excluded.current",
                params![today, c, aid],
            )?;
        }
    }
    Ok(())
}

/// Brokerages report cash moving in and out through Plaid's investments feed,
/// not /transactions. Only deposits and withdrawals are imported: they're the
/// other side of transfers like the weekly Roth contributions. They don't go to
/// the inbox; they exist to be matched.
fn sync_investment_moves(core: &Core, client: &Client, item_id: &str, token: &str) -> Result<usize> {
    let conn = core.conn()?;
    let has: i64 = conn.query_row("SELECT COUNT(*) FROM bank_accounts WHERE item_id=? AND type='investment'", [item_id], |r| r.get(0))?;
    if has == 0 {
        return Ok(0);
    }
    let last: Option<String> = conn.query_row(
        "SELECT MAX(t.date) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id WHERE b.item_id=? AND t.source='plaid_inv'",
        [item_id],
        |r| r.get(0),
    )?;
    drop(conn);
    let today = util::today();
    let start = match last {
        Some(d) => util::parse_date(&d)? - chrono::Duration::days(14),
        None => today - chrono::Duration::days(730),
    };
    let mut all = Vec::new();
    let mut offset = 0i64;
    loop {
        let body = json!({"access_token": token, "start_date": util::fmt_date(start), "end_date": util::fmt_date(today), "options": {"count": 500, "offset": offset}});
        let v = match client.post("/investments/transactions/get", body) {
            Ok(v) => v,
            Err(e) => {
                if let Some(p) = e.downcast_ref::<PlaidError>() {
                    if matches!(p.code.as_str(), "PRODUCTS_NOT_SUPPORTED" | "PRODUCT_NOT_READY" | "NO_INVESTMENT_ACCOUNTS" | "INVALID_PRODUCT" | "ADDITIONAL_CONSENT_REQUIRED" | "NO_ACCOUNTS") {
                        return Ok(0);
                    }
                }
                return Err(e);
            }
        };
        let page = v["investment_transactions"].as_array().cloned().unwrap_or_default();
        let total = v["total_investment_transactions"].as_i64().unwrap_or(0);
        offset += page.len() as i64;
        let empty = page.is_empty();
        all.extend(page);
        if empty || offset >= total {
            break;
        }
    }
    let conn = core.conn()?;
    let now = util::now_str();
    let mut n = 0;
    for t in all {
        let typ = t["type"].as_str().unwrap_or("");
        let sub = t["subtype"].as_str().unwrap_or("");
        let movement = typ == "transfer" || (typ == "cash" && matches!(sub, "deposit" | "withdrawal" | "contribution" | "transfer"));
        if !movement {
            continue;
        }
        let Some(bank_id) = conn
            .query_row("SELECT id FROM bank_accounts WHERE plaid_account_id=? AND hidden=0", [t["account_id"].as_str().unwrap_or("")], |r| r.get::<_, i64>(0))
            .optional()?
        else {
            continue;
        };
        let name = t["name"].as_str().unwrap_or("Transfer").to_string();
        n += conn.execute(
            "INSERT INTO bank_txns(plaid_txn_id,bank_account_id,date,amount,name,mkey,category,category_detailed,pending,source,raw,notified_at,created_at)
             VALUES(?,?,?,?,?,?,?,?,0,'plaid_inv',?,?,?) ON CONFLICT(plaid_txn_id) DO NOTHING",
            params![
                t["investment_transaction_id"].as_str().unwrap_or(""),
                bank_id,
                t["date"].as_str().unwrap_or(""),
                cents(&t["amount"]).unwrap_or(0),
                name,
                util::merchant_key(None, &name),
                typ,
                sub,
                t.to_string(),
                now,
                now
            ],
        )?;
    }
    Ok(n)
}

pub fn list_items(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT i.item_id, i.institution_name, i.last_sync, i.error_code, i.error_message, i.created_at,
           (SELECT COUNT(*) FROM bank_accounts b WHERE b.item_id=i.item_id),
           (SELECT GROUP_CONCAT(COALESCE(NULLIF(b.nickname,''), b.name) || COALESCE(' ••' || b.mask, ''), ', ') FROM bank_accounts b WHERE b.item_id=i.item_id AND b.hidden=0),
           i.history_status,
           (SELECT MIN(t.date) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id WHERE b.item_id=i.item_id AND t.source='plaid' AND t.status!='removed'),
           (SELECT COUNT(*) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id WHERE b.item_id=i.item_id AND t.relink_pending=1),
           (SELECT COUNT(*) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id WHERE b.item_id=i.item_id AND t.flag='missing_after_relink' AND t.status!='removed'),
           (SELECT COUNT(*) FROM bank_accounts b WHERE b.item_id=i.item_id AND b.track_transactions=1 AND b.hidden=0),
           i.history_days
         FROM plaid_items i ORDER BY i.created_at",
    )?;
    let rows: Vec<Value> = stmt
        .query_map([], |r| {
            Ok(json!({"item_id": r.get::<_, String>(0)?, "institution": r.get::<_, Option<String>>(1)?, "last_sync": r.get::<_, Option<String>>(2)?,
                      "error_code": r.get::<_, Option<String>>(3)?, "error_message": r.get::<_, Option<String>>(4)?, "created_at": r.get::<_, String>(5)?,
                      "accounts": r.get::<_, i64>(6)?, "account_names": r.get::<_, Option<String>>(7)?,
                      "history_status": r.get::<_, Option<String>>(8)?, "earliest": r.get::<_, Option<String>>(9)?,
                      "relink_waiting": r.get::<_, i64>(10)?, "relink_missing": r.get::<_, i64>(11)?, "txn_accounts": r.get::<_, i64>(12)?,
                      "history_days": r.get::<_, Option<i64>>(13)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}

// ---------- Link (add / repair a connection) ----------

/// Returns a Plaid Hosted Link URL to open in the browser. With `item_id`,
/// starts update mode to repair a broken connection or pick new accounts.
pub fn create_link(core: &Core, conn: &Connection, item_id: Option<String>) -> Result<Value> {
    let client = Client::from_db(core, conn)?;
    // Plaid expects one id per end user; installs sharing a Plaid account must not share it.
    let user_id = match accounts::get_setting(conn, "plaid_user_id")?.as_str() {
        Some(id) if !id.is_empty() => id.to_string(),
        _ => {
            let id = uuid::Uuid::new_v4().to_string();
            accounts::set_setting(conn, "plaid_user_id", &json!(id))?;
            id
        }
    };
    let mut body = json!({
        "client_name": "Ledger",
        "language": "en",
        "country_codes": ["US"],
        "user": {"client_user_id": user_id},
        "hosted_link": {},
    });
    if let Some(id) = &item_id {
        let token: String = conn.query_row("SELECT access_token FROM plaid_items WHERE item_id=?", [id], |r| r.get(0))?;
        body["access_token"] = json!(token);
        body["update"] = json!({"account_selection_enabled": true});
    } else {
        body["products"] = json!(["transactions"]);
        body["required_if_supported_products"] = json!(["investments", "liabilities"]);
        body["transactions"] = json!({"days_requested": 730});
    }
    let v = client.post("/link/token/create", body)?;
    Ok(json!({"link_token": v["link_token"], "url": v["hosted_link_url"], "expiration": v["expiration"], "item_id": item_id}))
}

/// Polls a Hosted Link session once. Returns status pending|completed.
pub fn link_status(core: &Core, args: &Value) -> Result<Value> {
    let link_token = args.req_str("link_token")?;
    let update_item = args.opt_str("item_id");
    let mut conn = core.conn()?;
    let client = Client::from_db(core, &conn)?;
    let v = client.post("/link/token/get", json!({"link_token": link_token}))?;
    let sessions = v["link_sessions"].as_array().cloned().unwrap_or_default();
    for s in &sessions {
        let results = &s["results"];
        for add in results["item_add_results"].as_array().cloned().unwrap_or_default() {
            if let Some(pt) = add["public_token"].as_str() {
                let ex = client.post("/item/public_token/exchange", json!({"public_token": pt}))?;
                let token = ex["access_token"].as_str().unwrap_or("").to_string();
                let item_id = ex["item_id"].as_str().unwrap_or("").to_string();
                let inst = add["institution"]["name"].as_str().map(String::from);
                conn.execute(
                    "INSERT INTO plaid_items(item_id,access_token,institution_id,institution_name,products,history_days,created_at) VALUES(?,?,?,?,?,730,?)
                     ON CONFLICT(item_id) DO UPDATE SET access_token=excluded.access_token",
                    params![item_id, token, add["institution"]["institution_id"].as_str(), inst, "[\"transactions\"]", util::now_str()],
                )?;
                let accts = client.post("/accounts/get", json!({"access_token": token}))?["accounts"].as_array().cloned().unwrap_or_default();
                let adopted = adopt_accounts(&mut conn, &item_id, inst.as_deref().unwrap_or("Bank"), add["institution"]["institution_id"].as_str(), &accts)?;
                for old in adopted["emptied_items"].as_array().cloned().unwrap_or_default() {
                    let old = old.as_str().unwrap_or("");
                    let old_token: Option<String> = conn.query_row("SELECT access_token FROM plaid_items WHERE item_id=?", [old], |r| r.get(0)).optional()?;
                    if let Some(t) = old_token {
                        let _ = client.post("/item/remove", json!({"access_token": t}));
                    }
                    conn.execute("DELETE FROM plaid_items WHERE item_id=?", [old])?;
                }
                refresh_balances(core, &client, &item_id, &token)?;
                return Ok(json!({"status": "completed", "item_id": item_id, "institution": inst, "moved": adopted["moved"], "kept_items": adopted["kept_items"]}));
            }
        }
        if update_item.is_some() && (s["finished_at"].is_string() || s["on_success"].is_object()) {
            let id = update_item.unwrap();
            conn.execute("UPDATE plaid_items SET error_code=NULL, error_message=NULL WHERE item_id=?", [&id])?;
            let token: String = conn.query_row("SELECT access_token FROM plaid_items WHERE item_id=?", [&id], |r| r.get(0))?;
            refresh_balances(core, &client, &id, &token)?;
            return Ok(json!({"status": "completed", "item_id": id}));
        }
    }
    Ok(json!({"status": "pending"}))
}

pub fn remove_item(core: &Core, item_id: &str) -> Result<Value> {
    let conn = core.conn()?;
    let labeled: i64 = conn.query_row(
        "SELECT COUNT(*) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id WHERE b.item_id=? AND t.status='labeled'",
        [item_id],
        |r| r.get(0),
    )?;
    let client = Client::from_db(core, &conn)?;
    let token: String = conn.query_row("SELECT access_token FROM plaid_items WHERE item_id=?", [item_id], |r| r.get(0))?;
    let _ = client.post("/item/remove", json!({"access_token": token}));
    conn.execute("DELETE FROM plaid_items WHERE item_id=?", [item_id])?;
    Ok(json!({"ok": true, "kept_labeled": labeled}))
}
