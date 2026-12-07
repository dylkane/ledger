//! Recurring series. A series is identified by the account its charges hit
//! and the bank's descriptor (`bank_account_id` + `mkey`), so every charge in
//! it is known whether or not it's been labeled yet.
use crate::ledger;
use crate::util::{self, ArgExt};
use anyhow::{anyhow, bail, Result};
use chrono::{Duration, NaiveDate};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

pub const FREQUENCIES: &[&str] = &["weekly", "biweekly", "semimonthly", "monthly", "quarterly", "semiannual", "yearly"];

pub fn next_after(d: NaiveDate, freq: &str) -> NaiveDate {
    match freq {
        "weekly" => d + Duration::days(7),
        "biweekly" => d + Duration::days(14),
        "semimonthly" => d + Duration::days(15),
        "monthly" => util::add_months(d, 1),
        "quarterly" => util::add_months(d, 3),
        "semiannual" => util::add_months(d, 6),
        _ => util::add_months(d, 12),
    }
}

fn grace_days(freq: &str) -> i64 {
    match freq {
        "weekly" => 2,
        "biweekly" | "semimonthly" => 3,
        "monthly" => 5,
        "quarterly" => 10,
        _ => 21,
    }
}

/// Every non-removed charge in the series: the descriptor match plus anything
/// linked by hand. A charge whose journal entry points at a different series
/// has been moved off this descriptor (another GoDaddy domain) and stays there.
const SERIES: &str = "t.status IN ('inbox','labeled') AND (
    (t.bank_account_id=?1 AND t.mkey=?2 AND NOT EXISTS (
       SELECT 1 FROM journal_entries e WHERE e.bank_txn_id=t.id AND e.recurring_id IS NOT NULL AND e.recurring_id!=?3))
    OR t.id IN (SELECT bank_txn_id FROM journal_entries WHERE recurring_id=?3 AND bank_txn_id IS NOT NULL))";

fn series(conn: &Connection, bank: Option<i64>, mkey: Option<&str>, id: i64) -> Result<Vec<(i64, String, i64, String)>> {
    let sql = format!("SELECT t.id, t.date, t.amount, t.status FROM bank_txns t WHERE {SERIES} ORDER BY t.date DESC, t.id DESC");
    let rows = conn
        .prepare(&sql)?
        .query_map(params![bank, mkey, id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn list(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT r.id, r.entity_id, r.name, r.frequency, r.kind, r.expected_amount, r.account_id, a.name, r.active, r.note, en.short_name, en.color,
           r.bank_account_id, r.mkey, en.books_start
         FROM recurring r JOIN entities en ON en.id=r.entity_id LEFT JOIN ledger_accounts a ON a.id=r.account_id
         ORDER BY r.active DESC, en.sort, r.name",
    )?;
    type Row = (i64, i64, String, String, String, Option<i64>, Option<i64>, Option<String>, i64, Option<String>, String, String, Option<i64>, Option<String>, String);
    let base: Vec<Row> = stmt
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?, r.get(10)?, r.get(11)?, r.get(12)?, r.get(13)?, r.get(14)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let today = util::today();
    let mut out = Vec::new();
    for (id, entity_id, name, freq, kind, expected, account_id, account_name, active, note, short, color, bank, mkey, books_start) in base {
        let s = series(conn, bank, mkey.as_deref(), id)?;
        let last = s.first();
        let last_date = last.map(|x| x.1.clone());
        let amount = last.map(|x| x.2.abs()).or(expected).unwrap_or(0);
        let next = last_date.as_deref().and_then(|d| util::parse_date(d).ok()).map(|d| next_after(d, &freq));
        let status = match next {
            // Two periods with nothing: the subscription or transfer probably ended.
            Some(n) if today > next_after(n, &freq) + Duration::days(grace_days(&freq)) => "stopped",
            Some(n) if today > n + Duration::days(grace_days(&freq)) => "late",
            Some(n) if n - today <= Duration::days(7) => "due_soon",
            Some(_) => "ok",
            None => "no_history",
        };
        let unlabeled = if matches!(kind.as_str(), "transfer" | "owner") {
            unlabeled(conn, id)?.as_array().map(|a| a.len()).unwrap_or(0)
        } else {
            s.iter().filter(|x| x.3 == "inbox" && x.1 >= books_start).count()
        };
        let paid_from = bank.map(|b| crate::accounts::display_name(conn, b)).transpose()?;
        out.push(json!({
            "id": id, "entity_id": entity_id, "name": name, "frequency": freq, "kind": kind, "expected_amount": expected,
            "account_id": account_id, "account_name": account_name, "active": active != 0, "note": note,
            "entity_short": short, "entity_color": color, "last_date": last_date, "count": s.len(), "unlabeled": unlabeled,
            "amount": amount, "next_due": next.map(util::fmt_date), "status": status, "paid_from": paid_from,
            "bank_account_id": bank, "pattern": amount_pattern(&s),
        }));
    }
    Ok(Value::Array(out))
}

/// Fixed, price change (one step up/down), or varies (utilities).
fn amount_pattern(s: &[(i64, String, i64, String)]) -> Value {
    let hist: Vec<(String, i64)> = s.iter().take(12).map(|x| (x.1.clone(), x.2.abs())).collect();
    if hist.len() < 2 {
        return json!({"type": "fixed"});
    }
    let latest = hist[0].1;
    let steady_since = hist.iter().take_while(|h| h.1 == latest).count();
    if steady_since == hist.len() {
        return json!({"type": "fixed"});
    }
    let previous = hist[steady_since].1;
    // Earlier charges within ~3% of each other (e.g. $178 → $179) still read as one price.
    let rest_steady = hist[steady_since..].iter().take(4).all(|h| (h.1 - previous).abs() * 100 <= previous * 3);
    let step = (latest - previous).abs() * 100 > previous * 3;
    if steady_since >= 2 && rest_steady && step {
        return json!({"type": "price_change", "from": previous, "to": latest, "since": hist[steady_since - 1].0});
    }
    let take: Vec<i64> = hist.iter().take(6).map(|h| h.1).collect();
    if take.iter().all(|a| (a - latest).abs() * 100 <= latest * 3) {
        return json!({"type": "fixed"});
    }
    json!({"type": "varies", "min": take.iter().min(), "max": take.iter().max()})
}

/// The active series a transaction belongs to, if any.
pub fn series_for(conn: &Connection, txn_id: i64) -> Result<Option<(i64, String, Option<i64>, String)>> {
    Ok(conn
        .query_row(
            "SELECT r.id, r.kind, r.account_id, r.name FROM recurring r JOIN bank_txns t ON t.bank_account_id=r.bank_account_id AND t.mkey=r.mkey
             WHERE t.id=? AND r.active=1 ORDER BY r.id LIMIT 1",
            [txn_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?)
}

/// Gives a series its identity and category from a transaction labeled with it.
pub fn learn_from(conn: &Connection, recurring_id: i64, txn_id: i64, account_id: Option<i64>) -> Result<()> {
    // Don't adopt a merchant key another active series already owns. Saving
    // this charge again would otherwise pull every charge of that descriptor
    // into this series.
    conn.execute(
        "UPDATE recurring SET bank_account_id=COALESCE(bank_account_id, (SELECT bank_account_id FROM bank_txns WHERE id=?2)),
           mkey=COALESCE(mkey, (
             SELECT t.mkey FROM bank_txns t WHERE t.id=?2
               AND NOT EXISTS (
                 SELECT 1 FROM recurring o WHERE o.id!=?1 AND o.active=1 AND o.bank_account_id=t.bank_account_id AND o.mkey=t.mkey))),
           account_id=COALESCE(account_id, ?3) WHERE id=?1",
        params![recurring_id, txn_id, account_id],
    )?;
    Ok(())
}

/// Bills on the calendar: projected upcoming dates plus ones already paid.
pub fn calendar_items(conn: &Connection, start: NaiveDate, end: NaiveDate) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    let today = util::today();
    for r in list(conn)?.as_array().unwrap() {
        if r["active"] != true || r["status"] == "stopped" {
            continue;
        }
        let Some(mut d) = r["next_due"].as_str().and_then(|s| util::parse_date(s).ok()) else { continue };
        let freq = r["frequency"].as_str().unwrap_or("monthly");
        for _ in 0..120 {
            if d > end {
                break;
            }
            if d >= start {
                out.push(json!({
                    "kind": "bill", "recurring_id": r["id"], "date": util::fmt_date(d), "title": r["name"], "amount": r["amount"],
                    "entity_id": r["entity_id"], "entity_short": r["entity_short"], "entity_color": r["entity_color"],
                    "done": false, "overdue": d < today, "days_away": (d - today).num_days(), "rule": freq, "note": null, "event_id": null,
                }));
            }
            d = next_after(d, freq);
        }
        let sql = format!("SELECT t.date, t.amount FROM bank_txns t WHERE {SERIES} AND t.date BETWEEN ?4 AND ?5");
        let id = r["id"].as_i64().unwrap();
        let paid: Vec<(String, i64)> = conn
            .prepare(&sql)?
            .query_map(params![r["bank_account_id"].as_i64(), conn.query_row("SELECT mkey FROM recurring WHERE id=?", [id], |x| x.get::<_, Option<String>>(0))?, id, util::fmt_date(start), util::fmt_date(end)], |x| Ok((x.get(0)?, x.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (date, amount) in paid {
            out.push(json!({"kind": "paid", "date": date, "recurring_id": id, "title": r["name"], "amount": amount.abs(),
                            "entity_id": r["entity_id"], "entity_short": r["entity_short"], "entity_color": r["entity_color"],
                            "done": true, "overdue": false, "days_away": 0, "event_id": null}));
        }
    }
    Ok(out)
}

pub fn save(conn: &Connection, args: &Value) -> Result<Value> {
    let freq = args.req_str("frequency")?;
    if !FREQUENCIES.contains(&freq.as_str()) {
        bail!("Unknown frequency {freq}");
    }
    let name = args.req_str("name")?;
    if let Some(id) = args.opt_i64("id") {
        conn.execute(
            "UPDATE recurring SET name=?, frequency=?, expected_amount=?, account_id=?, active=COALESCE(?,active), note=?, kind=COALESCE(?,kind) WHERE id=?",
            params![name, freq, args.opt_i64("expected_amount"), args.opt_i64("account_id"), args.opt_bool("active").map(|b| b as i64), args.opt_str("note"), args.opt_str("kind"), id],
        )?;
    } else {
        conn.execute(
            "INSERT INTO recurring(entity_id,name,frequency,kind,expected_amount,account_id,note,bank_account_id,mkey,created_at) VALUES(?,?,?,?,?,?,?,?,?,?)",
            params![
                args.req_i64("entity_id")?, name, freq, args.opt_str("kind").unwrap_or_else(|| "expense".into()), args.opt_i64("expected_amount"),
                args.opt_i64("account_id"), args.opt_str("note"), args.opt_i64("bank_account_id"), args.opt_str("mkey"), util::now_str()
            ],
        )?;
        return Ok(json!({"id": conn.last_insert_rowid()}));
    }
    list(conn)
}

pub fn delete(conn: &Connection, id: i64) -> Result<Value> {
    conn.execute("UPDATE journal_entries SET recurring_id=NULL WHERE recurring_id=?", [id])?;
    conn.execute("DELETE FROM recurring WHERE id=?", [id])?;
    list(conn)
}

/// For transfers: the account the money lands in (one spouse's Roth vs the other's),
/// learned from the series' most recent matched charge. Two transfer series
/// can share an account and descriptor and differ only here.
pub fn destination(conn: &Connection, id: i64) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT o.bank_account_id FROM journal_entries e JOIN bank_txns t ON t.id=e.bank_txn_id
             JOIN bank_txns o ON o.match_group=t.match_group AND o.id!=t.id
             WHERE e.recurring_id=? ORDER BY e.date DESC LIMIT 1",
            [id],
            |r| r.get(0),
        )
        .optional()?)
}

/// Unlabeled charges in a series, for a reviewed one-click label. Transfer
/// series only include charges whose other side landed in their destination.
pub fn unlabeled(conn: &Connection, id: i64) -> Result<Value> {
    let (bank, mkey, start): (Option<i64>, Option<String>, String) = conn.query_row(
        "SELECT r.bank_account_id, r.mkey, en.books_start FROM recurring r JOIN entities en ON en.id=r.entity_id WHERE r.id=?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let dest = destination(conn, id)?;
    let mut taken = std::collections::HashSet::new();
    let mut rows = Vec::new();
    for (tid, date, amount, status) in series(conn, bank, mkey.as_deref(), id)? {
        if status != "inbox" || date < start {
            continue;
        }
        let mut m = Value::Null;
        if let Some(d) = dest {
            match crate::similar::find_counterpart(conn, d, amount, &date, &taken)? {
                Some((mid, mdate)) => {
                    taken.insert(mid);
                    m = json!({"id": mid, "date": mdate});
                }
                None => continue,
            }
        }
        let name: String = conn.query_row("SELECT COALESCE(merchant_name, name) FROM bank_txns WHERE id=?", [tid], |r| r.get(0)).unwrap_or_default();
        rows.push(json!({"id": tid, "date": date, "amount": amount, "name": name, "match": m}));
    }
    Ok(Value::Array(rows))
}

/// Labels the chosen charges with the series' type, category and link.
pub fn label_series(conn: &mut Connection, args: &Value) -> Result<Value> {
    let id = args.req_i64("id")?;
    let (kind, account_id): (String, Option<i64>) = conn.query_row("SELECT kind, account_id FROM recurring WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let needs_category = matches!(kind.as_str(), "expense" | "income" | "asset");
    if needs_category && account_id.is_none() {
        bail!("Pick a category for this recurring item first");
    }
    let wanted: std::collections::HashSet<i64> =
        args.get("txn_ids").and_then(|v| v.as_array()).ok_or_else(|| anyhow!("txn_ids required"))?.iter().filter_map(|v| v.as_i64()).collect();
    let plan = unlabeled(conn, id)?;
    let mut done = 0;
    let mut errors = Vec::new();
    for row in plan.as_array().unwrap() {
        let tid = row["id"].as_i64().unwrap();
        if !wanted.contains(&tid) {
            continue;
        }
        let mut a = json!({"txn_id": tid, "kind": kind, "recurring_id": id});
        if needs_category {
            a["splits"] = json!([{"account_id": account_id, "amount": row["amount"]}]);
        }
        if let Some(m) = row["match"]["id"].as_i64() {
            a["match_txn_id"] = json!(m);
        } else if matches!(kind.as_str(), "transfer" | "owner") {
            if let Some(c) = ledger::match_candidates(conn, tid)?.as_array().and_then(|c| c.first().cloned()) {
                a["match_txn_id"] = c["id"].clone();
            }
        }
        match ledger::label_txn(conn, &a) {
            Ok(_) => done += 1,
            Err(e) => errors.push(json!({"id": tid, "error": e.to_string()})),
        }
    }
    Ok(json!({"labeled": done, "errors": errors}))
}

fn classify(interval: f64) -> Option<&'static str> {
    match interval {
        x if (6.0..=8.0).contains(&x) => Some("weekly"),
        x if (13.0..=16.0).contains(&x) => Some("biweekly"),
        x if (26.0..=34.0).contains(&x) => Some("monthly"),
        x if (84.0..=97.0).contains(&x) => Some("quarterly"),
        x if (175.0..=190.0).contains(&x) => Some("semiannual"),
        x if (350.0..=380.0).contains(&x) => Some("yearly"),
        _ => None,
    }
}

/// Looks for repeating charges not yet tracked. Suggestions only.
pub fn candidates(conn: &Connection) -> Result<Value> {
    let since = util::fmt_date(util::today() - Duration::days(400));
    let mut stmt = conn.prepare(
        "SELECT t.mkey, t.bank_account_id, b.entity_id, t.date, t.amount, COALESCE(t.merchant_name, t.name), t.id
         FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id
         WHERE t.status IN ('inbox','labeled') AND t.pending=0 AND t.date>=? AND t.mkey!='' AND b.entity_id IS NOT NULL
           AND b.hidden=0 AND b.type!='investment'
           AND NOT EXISTS (SELECT 1 FROM recurring r WHERE r.bank_account_id=t.bank_account_id AND r.mkey=t.mkey)
           AND NOT EXISTS (SELECT 1 FROM journal_entries e WHERE e.bank_txn_id=t.id AND e.recurring_id IS NOT NULL)
         ORDER BY t.mkey, t.bank_account_id, t.date",
    )?;
    let rows: Vec<(String, i64, i64, String, i64, String, i64)> = stmt
        .query_map([since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut groups: std::collections::BTreeMap<(String, i64, bool), Vec<&(String, i64, i64, String, i64, String, i64)>> = Default::default();
    for r in &rows {
        groups.entry((r.0.clone(), r.1, r.4 > 0)).or_default().push(r);
    }
    let dismissed: Vec<String> = crate::accounts::get_setting(conn, "recurring_dismissed")?
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|v| v.as_str().map(String::from))
        .collect();
    let today = util::today();
    let mut out = Vec::new();
    for ((mkey, bank, _out), g) in groups {
        if g.len() < 3 || dismissed.contains(&format!("{mkey}|{bank}")) {
            continue;
        }
        let dates: Vec<NaiveDate> = g.iter().filter_map(|r| util::parse_date(&r.3).ok()).collect();
        let mut gaps: Vec<f64> = dates.windows(2).map(|w| (w[1] - w[0]).num_days() as f64).filter(|d| *d > 0.0).collect();
        if gaps.len() < 2 {
            continue;
        }
        gaps.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let median = gaps[gaps.len() / 2];
        let Some(freq) = classify(median) else { continue };
        let within = gaps.iter().filter(|x| classify(**x) == Some(freq)).count();
        if (within as f64) < (gaps.len() as f64) * 0.6 {
            continue;
        }
        // Ended series (nothing for two periods) aren't worth tracking.
        if let Some(last) = dates.last() {
            if today > next_after(next_after(*last, freq), freq) {
                continue;
            }
        }
        let amounts: Vec<i64> = g.iter().map(|r| r.4.abs()).collect();
        let avg = amounts.iter().sum::<i64>() / amounts.len() as i64;
        let spread = amounts.iter().map(|a| (a - avg).abs()).max().unwrap_or(0);
        if avg == 0 || spread as f64 > avg as f64 * 0.35 {
            continue;
        }
        let last = g.last().unwrap();
        out.push(json!({
            "key": format!("{mkey}|{bank}"), "mkey": mkey, "name": last.5, "entity_id": last.2, "bank_account_id": bank,
            "account_name": crate::accounts::display_name(conn, bank).unwrap_or_default(), "frequency": freq, "amount": last.4.abs(),
            "count": g.len(), "last_date": last.3, "money_in": last.4 < 0,
        }));
    }
    out.sort_by(|a, b| b["amount"].as_i64().cmp(&a["amount"].as_i64()));
    Ok(Value::Array(out))
}

/// Creates a recurring series from a detected pattern. Labels nothing; the UI
/// offers to label the series' unlabeled charges next.
pub fn accept_candidate(conn: &Connection, args: &Value) -> Result<Value> {
    let name = args.req_str("name")?;
    let freq = args.req_str("frequency")?;
    if !FREQUENCIES.contains(&freq.as_str()) {
        bail!("Unknown frequency {freq}");
    }
    let bank = args.req_i64("bank_account_id")?;
    let mkey = args.req_str("mkey")?;
    let entity_id: i64 = conn.query_row("SELECT entity_id FROM bank_accounts WHERE id=?", [bank], |r| r.get(0))?;
    let kind = args.opt_str("kind").unwrap_or_else(|| if args.opt_bool("money_in").unwrap_or(false) { "income".into() } else { "expense".into() });
    conn.execute(
        "INSERT INTO recurring(entity_id,name,frequency,kind,expected_amount,account_id,bank_account_id,mkey,created_at) VALUES(?,?,?,?,?,?,?,?,?)",
        params![entity_id, name, freq, kind, args.opt_i64("amount"), args.opt_i64("account_id"), bank, mkey, util::now_str()],
    )?;
    let id = conn.last_insert_rowid();
    // Charges already labeled before the series existed join it now.
    conn.execute(
        "UPDATE journal_entries SET recurring_id=? WHERE recurring_id IS NULL AND bank_txn_id IN (SELECT id FROM bank_txns WHERE bank_account_id=? AND mkey=?)",
        params![id, bank, mkey],
    )?;
    Ok(json!({"id": id}))
}

pub fn dismiss_candidate(conn: &Connection, key: &str) -> Result<Value> {
    let mut v = crate::accounts::get_setting(conn, "recurring_dismissed")?.as_array().cloned().unwrap_or_default();
    v.push(json!(key));
    crate::accounts::set_setting(conn, "recurring_dismissed", &Value::Array(v))?;
    Ok(json!({"ok": true}))
}
