//! Double-entry posting. Amounts are integer cents; journal line amounts are
//! debit-positive. Bank transaction amounts follow Plaid: positive = money out.
use crate::accounts;
use crate::util::{self, ArgExt};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{json, Value};

pub const KINDS: &[&str] = &["expense", "income", "transfer", "owner", "payroll", "asset", "invoice_payment"];

#[derive(Debug, Clone)]
pub struct Split {
    pub account_id: i64,
    pub amount: i64,
    pub memo: Option<String>,
    pub client_id: Option<i64>,
    pub billable: bool,
}

#[derive(Debug, Clone)]
pub struct TxnInfo {
    pub id: i64,
    pub bank_account_id: i64,
    pub entity_id: Option<i64>,
    pub bank_ledger_id: Option<i64>,
    pub date: String,
    pub amount: i64,
    pub name: String,
    pub merchant_name: Option<String>,
    pub status: String,
    pub pending: bool,
    pub match_group: Option<String>,
}

pub fn txn_info(conn: &Connection, id: i64) -> Result<TxnInfo> {
    conn.query_row(
        "SELECT t.id, t.bank_account_id, b.entity_id, b.ledger_account_id, t.date, t.amount, t.name, t.merchant_name, t.status, t.pending, t.match_group
         FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id WHERE t.id=?",
        [id],
        |r| {
            Ok(TxnInfo {
                id: r.get(0)?,
                bank_account_id: r.get(1)?,
                entity_id: r.get(2)?,
                bank_ledger_id: r.get(3)?,
                date: r.get(4)?,
                amount: r.get(5)?,
                name: r.get(6)?,
                merchant_name: r.get(7)?,
                status: r.get(8)?,
                pending: r.get::<_, i64>(9)? != 0,
                match_group: r.get(10)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| anyhow!("Transaction {id} not found"))
}

pub fn check_period(conn: &Connection, entity_id: i64, date: &str) -> Result<()> {
    let (start, locked, name): (String, Option<String>, String) = conn.query_row(
        "SELECT books_start, locked_through, short_name FROM entities WHERE id=?",
        [entity_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if let Some(l) = locked {
        if date <= l.as_str() {
            bail!("{name}'s books are locked through {l}. Unlock the period in Settings to change entries dated {date}.");
        }
    }
    if date < start.as_str() {
        bail!("{date} is before {name}'s books start date ({start}). Change the start date in Settings to label older transactions.");
    }
    Ok(())
}

fn existing_entry(conn: &Connection, txn_id: i64) -> Result<Option<(i64, String)>> {
    Ok(conn
        .query_row("SELECT id, date FROM journal_entries WHERE bank_txn_id=?", [txn_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

pub fn parse_splits(v: &Value) -> Result<Vec<Split>> {
    let arr = v.as_array().ok_or_else(|| anyhow!("splits must be a list"))?;
    arr.iter()
        .map(|s| {
            Ok(Split {
                account_id: s.req_i64("account_id")?,
                amount: s.req_i64("amount")?,
                memo: s.opt_str("memo").filter(|m| !m.is_empty()),
                client_id: s.opt_i64("client_id"),
                billable: s.opt_bool("billable").unwrap_or(false),
            })
        })
        .collect()
}

/// Labels (or relabels) a bank transaction. `args`:
/// { txn_id, kind, splits:[{account_id, amount, memo?, client_id?, billable?}], vendor?, note?,
///   recurring_id? | new_recurring:{name,frequency}, match_txn_id?, invoice_id? }
pub fn label_txn(conn: &mut Connection, args: &Value) -> Result<Value> {
    let txn_id = args.req_i64("txn_id")?;
    let kind = args.req_str("kind")?;
    if kind == "ignore" {
        return ignore_txn(conn, txn_id, args.opt_str("note"));
    }
    if !KINDS.contains(&kind.as_str()) {
        bail!("Unknown type {kind}");
    }
    let t = txn_info(conn, txn_id)?;
    if t.status == "removed" {
        bail!("The bank removed this transaction; it can't be labeled.");
    }
    let entity_id = t.entity_id.ok_or_else(|| anyhow!("Assign this account to an entity (Accounts screen) before labeling its transactions."))?;
    let bank_ledger = accounts::ensure_bank_ledger_account(conn, t.bank_account_id)?
        .ok_or_else(|| anyhow!("This account doesn't track transactions"))?;
    check_period(conn, entity_id, &t.date)?;

    let invoice_id = args.opt_i64("invoice_id");
    let mut splits = match (kind.as_str(), invoice_id) {
        ("invoice_payment", Some(inv)) => crate::invoices::payment_splits(conn, entity_id, inv, t.amount)?,
        ("invoice_payment", None) => bail!("Pick the invoice this payment is for"),
        _ => match args.get("splits") {
            Some(s) => parse_splits(s)?,
            None => default_splits(conn, entity_id, &kind, t.amount)?,
        },
    };
    if splits.is_empty() {
        splits = default_splits(conn, entity_id, &kind, t.amount)?;
    }
    validate_splits(conn, entity_id, &splits, t.amount)?;

    let vendor_id = match args.opt_str("vendor").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        Some(name) => Some(upsert_vendor(conn, &name)?),
        None => args.opt_i64("vendor_id"),
    };

    let tx = conn.transaction()?;
    let old = existing_entry(&tx, txn_id)?;
    if let Some((_, old_date)) = &old {
        check_period(&tx, entity_id, old_date)?;
    }
    let recurring_id = resolve_recurring(&tx, txn_id, entity_id, &kind, &splits, t.amount, args)?;
    let memo = t.merchant_name.clone().unwrap_or_else(|| t.name.clone());
    let now = util::now_str();

    let mut old_invoice: Option<i64> = None;
    let entry_id = match old {
        Some((eid, _)) => {
            old_invoice = tx.query_row("SELECT invoice_id FROM journal_entries WHERE id=?", [eid], |r| r.get(0))?;
            tx.execute(
                "UPDATE journal_entries SET kind=?, memo=?, vendor_id=?, recurring_id=?, invoice_id=?, note=?, date=?, updated_at=? WHERE id=?",
                params![kind, memo, vendor_id, recurring_id, invoice_id, args.opt_str("note"), t.date, now, eid],
            )?;
            eid
        }
        None => {
            tx.execute(
                "INSERT INTO journal_entries(entity_id,date,memo,source,kind,bank_txn_id,vendor_id,recurring_id,invoice_id,note,created_at,updated_at)
                 VALUES(?,?,?,'bank',?,?,?,?,?,?,?,?)",
                params![entity_id, t.date, memo, kind, txn_id, vendor_id, recurring_id, invoice_id, args.opt_str("note"), now, now],
            )?;
            tx.last_insert_rowid()
        }
    };
    replace_lines(&tx, entry_id, bank_ledger, t.amount, &splits)?;
    if let Some(prev_inv) = old_invoice.filter(|p| Some(*p) != invoice_id) {
        crate::invoices::reopen_after_payment_removed(&tx, prev_inv)?;
    }
    if let Some(inv) = invoice_id {
        tx.execute("UPDATE invoices SET status='paid', paid_at=? WHERE id=?", params![t.date, inv])?;
    }
    tx.execute("UPDATE bank_txns SET status='labeled', flag=NULL WHERE id=?", [txn_id])?;
    if let Some(other) = args.opt_i64("match_txn_id") {
        match_txns(&tx, txn_id, other)?;
    }
    if let Some(names) = crate::tags::parse_names(args.get("tags")) {
        crate::tags::set_for_txn(&tx, txn_id, &names)?;
    }
    bump_activity(&tx, 1)?;
    tx.commit()?;
    if let Some(other) = args.opt_i64("match_txn_id") {
        match kind.as_str() {
            "transfer" | "owner" => label_match_counterpart(conn, txn_id, other, &kind)?,
            "expense" | "income" => label_paycheck_counterpart(conn, entry_id, other)?,
            _ => {}
        }
    }
    entry_json(conn, entry_id)
}

pub fn default_splits(conn: &Connection, entity_id: i64, kind: &str, amount: i64) -> Result<Vec<Split>> {
    let money_out = amount > 0;
    let role = match kind {
        "transfer" => "clearing",
        "payroll" => "payroll_clearing",
        // Business → personal is an owner draw; personal → business is a contribution.
        "owner" => match (accounts::entity_kind(conn, entity_id)?.as_str(), money_out) {
            ("household", false) => "business_draws",
            ("household", true) => "business_contributions",
            (_, true) => "distributions",
            (_, false) => "contributions",
        },
        _ => bail!("Pick a category"),
    };
    Ok(vec![Split { account_id: accounts::account_by_role(conn, entity_id, role)?, amount, memo: None, client_id: None, billable: false }])
}

pub fn validate_splits(conn: &Connection, entity_id: i64, splits: &[Split], amount: i64) -> Result<()> {
    if splits.is_empty() {
        bail!("Pick a category");
    }
    let total: i64 = splits.iter().map(|s| s.amount).sum();
    if total != amount {
        bail!(
            "Splits add up to {} but the transaction is {}",
            fmt_cents(total.abs()),
            fmt_cents(amount.abs())
        );
    }
    for s in splits {
        let (eid, role, active): (i64, Option<String>, i64) = conn
            .query_row("SELECT entity_id, role, active FROM ledger_accounts WHERE id=?", [s.account_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?
            .ok_or_else(|| anyhow!("Category {} not found", s.account_id))?;
        if eid != entity_id {
            bail!("That category belongs to a different entity");
        }
        if active == 0 {
            bail!("That category is archived");
        }
        if matches!(role.as_deref(), Some("bank") | Some("card") | Some("investment_account")) {
            bail!("Use Transfer (and match it) for money moving between your own accounts");
        }
        if s.billable && s.client_id.is_none() {
            bail!("Pick the client to bill this pass-through cost to");
        }
        if let Some(c) = s.client_id {
            let ce: Option<i64> = conn.query_row("SELECT entity_id FROM clients WHERE id=?", [c], |r| r.get(0)).optional()?;
            if ce != Some(entity_id) {
                bail!("That client belongs to a different entity");
            }
        }
    }
    Ok(())
}

/// Rewrites an entry's lines while keeping invoice links and reconciliation marks.
fn replace_lines(tx: &Transaction, entry_id: i64, bank_ledger: i64, amount: i64, splits: &[Split]) -> Result<()> {
    let recon: Option<i64> = tx
        .query_row("SELECT recon_id FROM journal_lines WHERE entry_id=? AND is_bank_line=1", [entry_id], |r| r.get(0))
        .optional()?
        .flatten();
    let mut billed: Vec<(i64, Option<i64>, i64, String)> = Vec::new();
    {
        let mut stmt = tx.prepare(
            "SELECT il.id, l.client_id, l.amount, i.number FROM invoice_lines il
             JOIN journal_lines l ON l.id=il.source_line_id JOIN invoices i ON i.id=il.invoice_id WHERE l.entry_id=?",
        )?;
        for r in stmt.query_map([entry_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))? {
            billed.push(r?);
        }
    }
    for (il, ..) in &billed {
        tx.execute("UPDATE invoice_lines SET source_line_id=NULL WHERE id=?", [il])?;
    }
    let elsewhere: Vec<(Option<i64>, i64, String)> = tx
        .prepare("SELECT client_id, amount, billed_elsewhere FROM journal_lines WHERE entry_id=? AND billed_elsewhere IS NOT NULL")?
        .query_map([entry_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    tx.execute("DELETE FROM journal_lines WHERE entry_id=?", [entry_id])?;
    tx.execute(
        "INSERT INTO journal_lines(entry_id,account_id,amount,is_bank_line,recon_id) VALUES(?,?,?,1,?)",
        params![entry_id, bank_ledger, -amount, recon],
    )?;
    let mut new_ids = Vec::new();
    for s in splits {
        tx.execute(
            "INSERT INTO journal_lines(entry_id,account_id,amount,memo,client_id,billable) VALUES(?,?,?,?,?,?)",
            params![entry_id, s.account_id, s.amount, s.memo, s.client_id, s.billable as i64],
        )?;
        new_ids.push((tx.last_insert_rowid(), s.clone()));
    }
    let mut taken = std::collections::HashSet::new();
    for (il, client, amt, number) in billed {
        let found = new_ids
            .iter()
            .find(|(id, s)| !taken.contains(id) && s.billable && s.client_id == client && s.amount == amt)
            .map(|(id, _)| *id);
        match found {
            Some(id) => {
                taken.insert(id);
                tx.execute("UPDATE invoice_lines SET source_line_id=? WHERE id=?", params![id, il])?;
            }
            None => bail!("This charge is billed on invoice {number}. Keep it billable to the same client and amount, or remove it from that invoice first."),
        }
    }
    for (client, amt, note) in elsewhere {
        let found = new_ids.iter().find(|(id, s)| !taken.contains(id) && s.billable && s.client_id == client && s.amount == amt).map(|(id, _)| *id);
        if let Some(id) = found {
            taken.insert(id);
            tx.execute("UPDATE journal_lines SET billed_elsewhere=? WHERE id=?", params![note, id])?;
        }
    }
    Ok(())
}

pub fn ignore_txn(conn: &mut Connection, txn_id: i64, note: Option<String>) -> Result<Value> {
    let t = txn_info(conn, txn_id)?;
    let tx = conn.transaction()?;
    if existing_entry(&tx, txn_id)?.is_some() {
        delete_bank_entry(&tx, txn_id)?;
    }
    tx.execute("UPDATE bank_txns SET status='ignored', flag=NULL WHERE id=?", [txn_id])?;
    if let Some(n) = note {
        tx.execute("UPDATE bank_txns SET raw=json_set(COALESCE(raw,'{}'),'$.ledger_note',?) WHERE id=?", params![n, txn_id])?;
    }
    if t.match_group.is_some() {
        unmatch(&tx, txn_id)?;
    }
    bump_activity(&tx, 1)?;
    tx.commit()?;
    Ok(json!({"ok": true}))
}

/// Removes the journal entry for a bank transaction, refusing if that would break
/// an invoice, a completed reconciliation, or a locked period.
pub fn delete_bank_entry(tx: &Connection, txn_id: i64) -> Result<()> {
    let Some((eid, date)) = existing_entry(tx, txn_id)? else { return Ok(()) };
    let entity_id: i64 = tx.query_row("SELECT entity_id FROM journal_entries WHERE id=?", [eid], |r| r.get(0))?;
    let locked: Option<String> = tx.query_row("SELECT locked_through FROM entities WHERE id=?", [entity_id], |r| r.get(0))?;
    if let Some(l) = locked {
        if date <= l {
            bail!("Books are locked through {l}; this entry can't be removed.");
        }
    }
    let billed: Option<String> = tx
        .query_row(
            "SELECT i.number FROM invoice_lines il JOIN journal_lines l ON l.id=il.source_line_id JOIN invoices i ON i.id=il.invoice_id WHERE l.entry_id=? LIMIT 1",
            [eid],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(n) = billed {
        bail!("This charge is billed on invoice {n}. Remove it from the invoice first.");
    }
    let recon: Option<String> = tx
        .query_row(
            "SELECT r.statement_date FROM journal_lines l JOIN reconciliations r ON r.id=l.recon_id WHERE l.entry_id=? AND r.status='done' LIMIT 1",
            [eid],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(d) = recon {
        bail!("This transaction is part of the reconciliation through {d}. Reopen that reconciliation first.");
    }
    let inv: Option<i64> = tx.query_row("SELECT invoice_id FROM journal_entries WHERE id=?", [eid], |r| r.get(0))?;
    tx.execute("DELETE FROM journal_entries WHERE id=?", [eid])?;
    if let Some(inv) = inv {
        crate::invoices::reopen_after_payment_removed(tx, inv)?;
    }
    Ok(())
}

pub fn unlabel_txn(conn: &mut Connection, txn_id: i64) -> Result<Value> {
    let t = txn_info(conn, txn_id)?;
    let tx = conn.transaction()?;
    delete_bank_entry(&tx, txn_id)?;
    let status = if t.status == "removed" { "removed" } else { "inbox" };
    tx.execute("UPDATE bank_txns SET status=? WHERE id=?", params![status, txn_id])?;
    tx.commit()?;
    Ok(json!({"ok": true}))
}

// ---------- matching ----------

pub fn match_txns(conn: &Connection, a: i64, b: i64) -> Result<String> {
    if a == b {
        bail!("Can't match a transaction with itself");
    }
    let ta = txn_info(conn, a)?;
    let tb = txn_info(conn, b)?;
    if ta.bank_account_id == tb.bank_account_id {
        bail!("Both sides are on the same account");
    }
    let group = ta
        .match_group
        .clone()
        .or(tb.match_group.clone())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    conn.execute("UPDATE bank_txns SET match_group=? WHERE id IN (?,?)", params![group, a, b])?;
    if let (Some(old_a), Some(old_b)) = (&ta.match_group, &tb.match_group) {
        if old_a != old_b {
            conn.execute("UPDATE bank_txns SET match_group=? WHERE match_group IN (?,?)", params![group, old_a, old_b])?;
        }
    }
    Ok(group)
}

pub fn unmatch(conn: &Connection, txn_id: i64) -> Result<()> {
    let g: Option<String> = conn.query_row("SELECT match_group FROM bank_txns WHERE id=?", [txn_id], |r| r.get(0))?;
    conn.execute("UPDATE bank_txns SET match_group=NULL WHERE id=?", [txn_id])?;
    if let Some(g) = g {
        let left: i64 = conn.query_row("SELECT COUNT(*) FROM bank_txns WHERE match_group=?", [&g], |r| r.get(0))?;
        if left < 2 {
            conn.execute("UPDATE bank_txns SET match_group=NULL WHERE match_group=?", [&g])?;
        }
    }
    Ok(())
}

/// A matched transfer or owner draw/contribution has only one sensible label
/// on the other side, so it's labeled too: same-entity transfers as transfers,
/// business ↔ household moves as owner draws/contributions in each book.
pub fn label_match_counterpart(conn: &mut Connection, txn_id: i64, other_id: i64, kind: &str) -> Result<()> {
    let t = txn_info(conn, txn_id)?;
    let o = txn_info(conn, other_id)?;
    let (Some(te), Some(oe)) = (t.entity_id, o.entity_id) else { return Ok(()) };
    if o.status != "inbox" {
        return Ok(());
    }
    let other_kind = if te == oe {
        "transfer"
    } else {
        let household = |e: i64| -> Result<bool> { Ok(accounts::entity_kind(conn, e)? == "household") };
        if household(te)? == household(oe)? {
            return Ok(());
        }
        "owner"
    };
    if (kind == "transfer") != (other_kind == "transfer") {
        return Ok(());
    }
    label_txn(conn, &json!({"txn_id": other_id, "kind": other_kind, "match_txn_id": txn_id}))?;
    Ok(())
}

/// A paycheck is one payment seen twice: officer/employee wages leaving the
/// business and salary arriving in the household. Labeling either side with
/// its payroll category labels the other.
fn label_paycheck_counterpart(conn: &mut Connection, entry_id: i64, other_id: i64) -> Result<()> {
    let o = txn_info(conn, other_id)?;
    let Some(oe) = o.entity_id else { return Ok(()) };
    if o.status != "inbox" {
        return Ok(());
    }
    let roles: Vec<String> = conn
        .prepare("SELECT a.role FROM journal_lines l JOIN ledger_accounts a ON a.id=l.account_id WHERE l.entry_id=? AND l.is_bank_line=0 AND a.role IS NOT NULL")?
        .query_map([entry_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let other_household = accounts::entity_kind(conn, oe)? == "household";
    let (kind, role) = if other_household && roles.iter().any(|r| r == "officer_comp" || r == "wages") {
        ("income", "salary")
    } else if !other_household && roles.iter().any(|r| r == "salary") {
        ("expense", "officer_comp")
    } else {
        return Ok(());
    };
    let Ok(acct) = accounts::account_by_role(conn, oe, role) else { return Ok(()) };
    label_txn(conn, &json!({"txn_id": other_id, "kind": kind, "splits": [{"account_id": acct, "amount": o.amount}]}))?;
    Ok(())
}

/// The kind that fits moving money between these two accounts, if any.
pub fn pair_kind(conn: &Connection, a: &TxnInfo, b_entity: Option<i64>) -> Result<Option<&'static str>> {
    let (Some(ae), Some(be)) = (a.entity_id, b_entity) else { return Ok(None) };
    if ae == be {
        return Ok(Some("transfer"));
    }
    let ha = accounts::entity_kind(conn, ae)? == "household";
    let hb = accounts::entity_kind(conn, be)? == "household";
    Ok(if ha != hb { Some("owner") } else { None })
}

pub fn match_candidates(conn: &Connection, txn_id: i64) -> Result<Value> {
    let t = txn_info(conn, txn_id)?;
    let d = util::parse_date(&t.date)?;
    let lo = util::fmt_date(d - chrono::Duration::days(7));
    let hi = util::fmt_date(d + chrono::Duration::days(7));
    let mut stmt = conn.prepare(
        "SELECT t.id, t.date, t.amount, t.name, t.merchant_name, t.status, t.bank_account_id, b.entity_id, e.short_name, e.color, b.type
         FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id LEFT JOIN entities e ON e.id=b.entity_id
         WHERE t.amount=? AND t.bank_account_id!=? AND t.date BETWEEN ? AND ? AND t.status IN ('inbox','labeled')
           AND t.match_group IS NULL AND t.id!=? AND b.hidden=0
         ORDER BY abs(julianday(t.date)-julianday(?)), t.id LIMIT 8",
    )?;
    let rows: Vec<Value> = stmt
        .query_map(params![-t.amount, t.bank_account_id, lo, hi, txn_id, t.date], |r| {
            let ba: i64 = r.get(6)?;
            Ok((
                (r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, String>(5)?),
                (ba, r.get::<_, Option<i64>>(7)?, r.get::<_, Option<String>>(8)?, r.get::<_, Option<String>>(9)?, r.get::<_, String>(10)?),
            ))
        })?
        .filter_map(|r| r.ok())
        .map(|((id, date, amount, name, merchant, status), (ba, ent, short, color, typ))| {
            json!({"id": id, "date": date, "amount": amount, "name": name, "merchant_name": merchant, "status": status,
                   "bank_account_id": ba, "account_name": accounts::display_name(conn, ba).unwrap_or_default(), "account_type": typ,
                   "entity_id": ent, "entity_short": short, "entity_color": color})
        })
        .collect();
    Ok(Value::Array(rows))
}

// ---------- vendors / recurring ----------

pub fn upsert_vendor(conn: &Connection, name: &str) -> Result<i64> {
    conn.execute("INSERT OR IGNORE INTO vendors(name) VALUES(?)", [name])?;
    Ok(conn.query_row("SELECT id FROM vendors WHERE name=? COLLATE NOCASE", [name], |r| r.get(0))?)
}

fn resolve_recurring(tx: &Transaction, txn_id: i64, entity_id: i64, kind: &str, splits: &[Split], amount: i64, args: &Value) -> Result<Option<i64>> {
    let category = if matches!(kind, "expense" | "income" | "asset") && splits.len() == 1 { Some(splits[0].account_id) } else { None };
    if let Some(nr) = args.get("new_recurring").filter(|v| v.is_object()) {
        let name = nr.req_str("name")?;
        let freq = nr.req_str("frequency")?;
        // An explicit new name is a different subscription, even when the bank
        // descriptor already has a series (two GoDaddy domains on one card).
        // Leave that merchant key on the series that already owns it, or both
        // would claim every charge. Transfers may share a descriptor on purpose
        // (two spouses' Roth IRAs) and still take the key.
        let detach = !matches!(kind, "transfer" | "owner") && crate::recurring::series_for(tx, txn_id)?.is_some();
        let sql = if detach {
            "INSERT INTO recurring(entity_id,name,frequency,kind,expected_amount,account_id,bank_account_id,created_at)
             SELECT ?,?,?,?,?,?, bank_account_id, ? FROM bank_txns WHERE id=?"
        } else {
            "INSERT INTO recurring(entity_id,name,frequency,kind,expected_amount,account_id,bank_account_id,mkey,created_at)
             SELECT ?,?,?,?,?,?, bank_account_id, mkey, ? FROM bank_txns WHERE id=?"
        };
        tx.execute(sql, params![entity_id, name, freq, kind, amount.abs(), category, util::now_str(), txn_id])
            .map_err(|e| anyhow!("Invalid recurring frequency {freq}: {e}"))?;
        return Ok(Some(tx.last_insert_rowid()));
    }
    let id = args.opt_i64("recurring_id");
    if let Some(r) = id {
        crate::recurring::learn_from(tx, r, txn_id, category)?;
    }
    Ok(id)
}

pub fn bump_activity(conn: &Connection, n: i64) -> Result<()> {
    let today = util::today_str();
    conn.execute(
        "INSERT INTO activity(date,labeled) VALUES(?,?) ON CONFLICT(date) DO UPDATE SET labeled=labeled+excluded.labeled",
        params![today, n],
    )?;
    let inbox: i64 = conn.query_row(
        "SELECT COUNT(*) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id JOIN entities e ON e.id=b.entity_id
         WHERE t.status='inbox' AND b.type!='investment' AND t.date>=e.books_start",
        [],
        |r| r.get(0),
    )?;
    if inbox == 0 {
        conn.execute("UPDATE activity SET inbox_zero=1 WHERE date=?", [today])?;
    }
    Ok(())
}

// ---------- manual entries ----------

/// { entity_id, date, memo, source?: manual|opening|payroll, lines:[{account_id, debit?, credit?, memo?}] }
pub fn save_manual_entry(conn: &mut Connection, args: &Value) -> Result<Value> {
    let entity_id = args.req_i64("entity_id")?;
    let date = args.req_str("date")?;
    util::parse_date(&date)?;
    let source = args.opt_str("source").unwrap_or_else(|| "manual".into());
    if !["manual", "opening", "payroll"].contains(&source.as_str()) {
        bail!("Invalid source");
    }
    let lines = args.get("lines").and_then(|v| v.as_array()).ok_or_else(|| anyhow!("Add at least two lines"))?;
    let mut parsed = Vec::new();
    for l in lines {
        let acct = l.req_i64("account_id")?;
        let debit = l.opt_i64("debit").unwrap_or(0);
        let credit = l.opt_i64("credit").unwrap_or(0);
        if debit < 0 || credit < 0 || (debit != 0 && credit != 0) {
            bail!("Each line needs either a debit or a credit");
        }
        if debit == 0 && credit == 0 {
            continue;
        }
        let eid: i64 = conn
            .query_row("SELECT entity_id FROM ledger_accounts WHERE id=?", [acct], |r| r.get(0))
            .optional()?
            .ok_or_else(|| anyhow!("Account {acct} not found"))?;
        if eid != entity_id {
            bail!("All accounts must belong to the same entity");
        }
        parsed.push((acct, debit - credit, l.opt_str("memo")));
    }
    if parsed.len() < 2 {
        bail!("Add at least two lines");
    }
    let total: i64 = parsed.iter().map(|p| p.1).sum();
    if total != 0 {
        bail!("Debits and credits differ by {}", fmt_cents(total.abs()));
    }
    let start: String = conn.query_row("SELECT books_start FROM entities WHERE id=?", [entity_id], |r| r.get(0))?;
    if source != "opening" || date != start {
        check_period(conn, entity_id, &date)?;
    }
    let tx = conn.transaction()?;
    let now = util::now_str();
    let entry_id = if let Some(id) = args.opt_i64("id") {
        let (old_date, old_source): (String, String) =
            tx.query_row("SELECT date, source FROM journal_entries WHERE id=? AND bank_txn_id IS NULL", [id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?
                .ok_or_else(|| anyhow!("Entry {id} can't be edited here"))?;
        if old_source != "opening" {
            check_period(&tx, entity_id, &old_date)?;
        }
        tx.execute(
            "UPDATE journal_entries SET date=?, memo=?, source=?, kind=?, note=?, updated_at=? WHERE id=?",
            params![date, args.opt_str("memo"), source, source, args.opt_str("note"), now, id],
        )?;
        tx.execute("DELETE FROM journal_lines WHERE entry_id=?", [id])?;
        id
    } else {
        tx.execute(
            "INSERT INTO journal_entries(entity_id,date,memo,source,kind,note,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?)",
            params![entity_id, date, args.opt_str("memo"), source, source, args.opt_str("note"), now, now],
        )?;
        tx.last_insert_rowid()
    };
    for (acct, amt, memo) in parsed {
        tx.execute("INSERT INTO journal_lines(entry_id,account_id,amount,memo) VALUES(?,?,?,?)", params![entry_id, acct, amt, memo])?;
    }
    tx.commit()?;
    entry_json(conn, entry_id)
}

pub fn delete_manual_entry(conn: &mut Connection, id: i64) -> Result<Value> {
    let (entity_id, date, bank, source): (i64, String, Option<i64>, String) = conn.query_row(
        "SELECT entity_id, date, bank_txn_id, source FROM journal_entries WHERE id=?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    if bank.is_some() {
        bail!("Bank transactions are unlabeled from the transaction itself");
    }
    if source != "opening" {
        check_period(conn, entity_id, &date)?;
    }
    conn.execute("DELETE FROM journal_entries WHERE id=?", [id])?;
    Ok(json!({"ok": true}))
}

/// Gusto pay run: wages and employer taxes expensed against Payroll Clearing.
/// Gusto's bank debits are then labeled "Payroll" and clear the same account.
pub fn save_payroll_run(conn: &mut Connection, args: &Value) -> Result<Value> {
    let entity_id = args.req_i64("entity_id")?;
    let gross = args.req_i64("gross_wages")?;
    let employer_taxes = args.opt_i64("employer_taxes").unwrap_or(0);
    let officer = args.opt_bool("officer").unwrap_or(true);
    if gross <= 0 {
        bail!("Gross wages must be positive");
    }
    let wage_acct = accounts::account_by_role(conn, entity_id, if officer { "officer_comp" } else { "wages" })?;
    let tax_acct = accounts::account_by_role(conn, entity_id, "payroll_taxes")?;
    let clearing = accounts::account_by_role(conn, entity_id, "payroll_clearing")?;
    let mut lines = vec![json!({"account_id": wage_acct, "debit": gross})];
    if employer_taxes > 0 {
        lines.push(json!({"account_id": tax_acct, "debit": employer_taxes}));
    }
    lines.push(json!({"account_id": clearing, "credit": gross + employer_taxes}));
    let memo = args.opt_str("memo").unwrap_or_else(|| "Gusto payroll".into());
    save_manual_entry(
        conn,
        &json!({"entity_id": entity_id, "date": args.req_str("date")?, "memo": memo, "source": "payroll", "lines": lines, "id": args.get("id")}),
    )
}

// ---------- opening balances ----------

/// Opening balance per bank/card account so that books == bank once every
/// posted transaction since books_start is labeled.
pub fn suggested_opening(conn: &Connection, entity_id: i64) -> Result<Value> {
    let start: String = conn.query_row("SELECT books_start FROM entities WHERE id=?", [entity_id], |r| r.get(0))?;
    let mut stmt = conn.prepare(
        "SELECT b.id, b.type, b.balance_current, b.ledger_account_id,
           (SELECT COALESCE(SUM(amount),0) FROM bank_txns t WHERE t.bank_account_id=b.id AND t.pending=0 AND t.status!='removed' AND t.date>=?2) AS since
         FROM bank_accounts b WHERE b.entity_id=?1 AND b.track_transactions=1 AND b.hidden=0",
    )?;
    let rows: Vec<(i64, String, Option<i64>, Option<i64>, i64)> = stmt
        .query_map(params![entity_id, start], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::new();
    for (bid, typ, current, _lid, since) in rows {
        let lid = accounts::ensure_bank_ledger_account(conn, bid)?;
        let Some(current) = current else { continue };
        let ledger_current = if typ == "credit" || typ == "loan" { -current } else { current };
        out.push(json!({
            "bank_account_id": bid,
            "account_id": lid,
            "name": accounts::display_name(conn, bid)?,
            "opening": ledger_current + since,
        }));
    }
    Ok(json!({"date": start, "accounts": out}))
}

pub fn set_opening_balances(conn: &mut Connection, entity_id: i64) -> Result<Value> {
    let sug = suggested_opening(conn, entity_id)?;
    let date = sug["date"].as_str().unwrap().to_string();
    let equity = accounts::account_by_role(conn, entity_id, "opening_equity")?;
    let existing: Option<i64> = conn
        .query_row("SELECT id FROM journal_entries WHERE entity_id=? AND source='opening' ORDER BY id LIMIT 1", [entity_id], |r| r.get(0))
        .optional()?;
    let mut lines = Vec::new();
    let mut total = 0;
    for a in sug["accounts"].as_array().unwrap() {
        let amt = a["opening"].as_i64().unwrap();
        if amt == 0 {
            continue;
        }
        total += amt;
        let acct = a["account_id"].as_i64().unwrap();
        lines.push(if amt > 0 { json!({"account_id": acct, "debit": amt}) } else { json!({"account_id": acct, "credit": -amt}) });
    }
    if lines.is_empty() {
        if let Some(id) = existing {
            conn.execute("DELETE FROM journal_entries WHERE id=?", [id])?;
        }
        return Ok(json!({"ok": true, "lines": 0}));
    }
    lines.push(if total > 0 { json!({"account_id": equity, "credit": total}) } else { json!({"account_id": equity, "debit": -total}) });
    save_manual_entry(
        conn,
        &json!({"entity_id": entity_id, "date": date, "memo": "Opening balances", "source": "opening", "lines": lines, "id": existing}),
    )
}

// ---------- reads ----------

pub fn entry_json(conn: &Connection, entry_id: i64) -> Result<Value> {
    let mut v = conn.query_row(
        "SELECT e.*, v.name AS vendor_name, r.name AS recurring_name, r.frequency AS recurring_frequency, i.number AS invoice_number
         FROM journal_entries e LEFT JOIN vendors v ON v.id=e.vendor_id LEFT JOIN recurring r ON r.id=e.recurring_id
         LEFT JOIN invoices i ON i.id=e.invoice_id WHERE e.id=?",
        [entry_id],
        |r| {
            Ok(json!({
                "id": r.get::<_, i64>("id")?,
                "entity_id": r.get::<_, i64>("entity_id")?,
                "date": r.get::<_, String>("date")?,
                "memo": r.get::<_, Option<String>>("memo")?,
                "source": r.get::<_, String>("source")?,
                "kind": r.get::<_, String>("kind")?,
                "bank_txn_id": r.get::<_, Option<i64>>("bank_txn_id")?,
                "vendor_id": r.get::<_, Option<i64>>("vendor_id")?,
                "vendor_name": r.get::<_, Option<String>>("vendor_name")?,
                "recurring_id": r.get::<_, Option<i64>>("recurring_id")?,
                "recurring_name": r.get::<_, Option<String>>("recurring_name")?,
                "recurring_frequency": r.get::<_, Option<String>>("recurring_frequency")?,
                "invoice_id": r.get::<_, Option<i64>>("invoice_id")?,
                "invoice_number": r.get::<_, Option<String>>("invoice_number")?,
                "note": r.get::<_, Option<String>>("note")?,
            }))
        },
    )?;
    let mut stmt = conn.prepare(
        "SELECT l.id, l.account_id, a.number, a.name, a.type, l.amount, l.memo, l.client_id, c.name, l.billable, l.is_bank_line, l.recon_id,
           (SELECT i.number FROM invoice_lines il JOIN invoices i ON i.id=il.invoice_id WHERE il.source_line_id=l.id) AS billed_on,
           l.billed_elsewhere
         FROM journal_lines l JOIN ledger_accounts a ON a.id=l.account_id LEFT JOIN clients c ON c.id=l.client_id
         WHERE l.entry_id=? ORDER BY l.is_bank_line DESC, l.id",
    )?;
    let lines: Vec<Value> = stmt
        .query_map([entry_id], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?, "account_id": r.get::<_, i64>(1)?, "account_number": r.get::<_, String>(2)?,
                "account_name": r.get::<_, String>(3)?, "account_type": r.get::<_, String>(4)?, "amount": r.get::<_, i64>(5)?,
                "memo": r.get::<_, Option<String>>(6)?, "client_id": r.get::<_, Option<i64>>(7)?, "client_name": r.get::<_, Option<String>>(8)?,
                "billable": r.get::<_, i64>(9)? != 0, "is_bank_line": r.get::<_, i64>(10)? != 0, "recon_id": r.get::<_, Option<i64>>(11)?,
                "billed_on": r.get::<_, Option<String>>(12)?, "billed_elsewhere": r.get::<_, Option<String>>(13)?,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    v["lines"] = Value::Array(lines);
    Ok(v)
}

pub fn list_manual_entries(conn: &Connection, entity_id: i64) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT id FROM journal_entries WHERE entity_id=? AND bank_txn_id IS NULL ORDER BY date DESC, id DESC LIMIT 500",
    )?;
    let ids: Vec<i64> = stmt.query_map([entity_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(ids.into_iter().map(|id| entry_json(conn, id)).collect::<Result<_>>()?))
}

pub fn fmt_cents(c: i64) -> String {
    let neg = c < 0;
    let c = c.abs();
    let dollars = c / 100;
    let mut s = dollars.to_string();
    let mut i = s.len() as i64 - 3;
    while i > 0 {
        s.insert(i as usize, ',');
        i -= 3;
    }
    format!("{}${}.{:02}", if neg { "-" } else { "" }, s, c % 100)
}
