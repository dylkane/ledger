use crate::util::{self, ArgExt};
use crate::{accounts, calendar, inbox, invoices, networth, recurring};
use anyhow::Result;
use chrono::Datelike;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone)]
struct Acct {
    id: i64,
    number: String,
    name: String,
    typ: String,
    role: Option<String>,
    tax_line: Option<String>,
    group: Option<String>,
}

fn chart(conn: &Connection, entity_id: i64) -> Result<Vec<Acct>> {
    let mut stmt = conn.prepare("SELECT id, number, name, type, role, tax_line, group_name FROM ledger_accounts WHERE entity_id=? ORDER BY number")?;
    let rows = stmt
        .query_map([entity_id], |r| Ok(Acct { id: r.get(0)?, number: r.get(1)?, name: r.get(2)?, typ: r.get(3)?, role: r.get(4)?, tax_line: r.get(5)?, group: r.get(6)? }))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn sums(conn: &Connection, entity_id: i64, start: Option<&str>, end: &str) -> Result<BTreeMap<i64, i64>> {
    let mut stmt = conn.prepare(
        "SELECT l.account_id, SUM(l.amount) FROM journal_lines l JOIN journal_entries e ON e.id=l.entry_id
         WHERE e.entity_id=?1 AND e.date<=?3 AND (?2 IS NULL OR e.date>=?2) GROUP BY l.account_id",
    )?;
    let rows = stmt.query_map(params![entity_id, start, end], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn monthly_sums(conn: &Connection, entity_id: i64, start: &str, end: &str) -> Result<BTreeMap<(i64, String), i64>> {
    let mut stmt = conn.prepare(
        "SELECT l.account_id, substr(e.date,1,7), SUM(l.amount) FROM journal_lines l JOIN journal_entries e ON e.id=l.entry_id
         WHERE e.entity_id=? AND e.date BETWEEN ? AND ? GROUP BY l.account_id, substr(e.date,1,7)",
    )?;
    let rows = stmt
        .query_map(params![entity_id, start, end], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn months_between(start: &str, end: &str) -> Result<Vec<String>> {
    let (s, e) = (util::parse_date(start)?, util::parse_date(end)?);
    let mut m = chrono::NaiveDate::from_ymd_opt(s.year(), s.month(), 1).unwrap();
    let mut out = Vec::new();
    while m <= e && out.len() < 60 {
        out.push(m.format("%Y-%m").to_string());
        m = util::add_months(m, 1);
    }
    Ok(out)
}

fn entity_meta(conn: &Connection, entity_id: i64) -> Result<Value> {
    let e = accounts::get_entity(conn, entity_id)?;
    Ok(json!({"id": e["id"], "name": e["name"], "short_name": e["short_name"], "kind": e["kind"], "color": e["color"], "ein": e["ein"], "address": e["address"]}))
}

fn unlabeled_count(conn: &Connection, entity_id: i64, start: &str, end: &str) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id JOIN entities e ON e.id=b.entity_id
         WHERE b.entity_id=? AND t.status='inbox' AND b.type!='investment' AND t.date BETWEEN max(?, e.books_start) AND ?",
        params![entity_id, start, end],
        |r| r.get(0),
    )?)
}

// ---------- Profit & Loss ----------

pub fn pnl(conn: &Connection, args: &Value) -> Result<Value> {
    let entity_id = args.req_i64("entity_id")?;
    let start = args.req_str("start")?;
    let end = args.req_str("end")?;
    let monthly = args.opt_bool("monthly").unwrap_or(false);
    let compare = args.opt_bool("compare").unwrap_or(false);
    let accts = chart(conn, entity_id)?;
    let cur = sums(conn, entity_id, Some(&start), &end)?;
    let prior = if compare {
        let ps = util::fmt_date(util::add_months(util::parse_date(&start)?, -12));
        let pe = util::fmt_date(util::add_months(util::parse_date(&end)?, -12));
        Some((sums(conn, entity_id, Some(&ps), &pe)?, ps, pe))
    } else {
        None
    };
    let months = if monthly { months_between(&start, &end)? } else { vec![] };
    let msums = if monthly { monthly_sums(conn, entity_id, &start, &end)? } else { BTreeMap::new() };
    let section_of = |a: &Acct| -> Option<&'static str> {
        match a.typ.as_str() {
            "income" if a.group.as_deref() == Some("Other income") => Some("other_income"),
            "income" => Some("income"),
            "expense" if a.role.as_deref() == Some("cogs") => Some("cogs"),
            "expense" => Some("expenses"),
            _ => None,
        }
    };
    let mut sections: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    let mut totals: BTreeMap<&str, (i64, i64, Vec<i64>)> = BTreeMap::new();
    for a in &accts {
        let Some(sec) = section_of(a) else { continue };
        let sign = if a.typ == "income" { -1 } else { 1 };
        let amt = cur.get(&a.id).copied().unwrap_or(0) * sign;
        let p = prior.as_ref().map(|(m, ..)| m.get(&a.id).copied().unwrap_or(0) * sign).unwrap_or(0);
        if amt == 0 && p == 0 {
            continue;
        }
        let mcols: Vec<i64> = months.iter().map(|m| msums.get(&(a.id, m.clone())).copied().unwrap_or(0) * sign).collect();
        let t = totals.entry(sec).or_insert((0, 0, vec![0; months.len()]));
        t.0 += amt;
        t.1 += p;
        for (i, v) in mcols.iter().enumerate() {
            t.2[i] += v;
        }
        sections.entry(sec).or_default().push(json!({
            "account_id": a.id, "number": a.number, "name": a.name, "tax_line": a.tax_line, "group": a.group,
            "amount": amt, "prior": p, "months": mcols,
        }));
    }
    let get = |k: &str| totals.get(k).cloned().unwrap_or((0, 0, vec![0; months.len()]));
    let (inc, cogs, exp, oth) = (get("income"), get("cogs"), get("expenses"), get("other_income"));
    let combine = |f: &dyn Fn(i64, i64, i64, i64) -> i64| -> (i64, i64, Vec<i64>) {
        (
            f(inc.0, cogs.0, exp.0, oth.0),
            f(inc.1, cogs.1, exp.1, oth.1),
            (0..months.len()).map(|i| f(inc.2[i], cogs.2[i], exp.2[i], oth.2[i])).collect(),
        )
    };
    let gross = combine(&|i, c, _, _| i - c);
    let net = combine(&|i, c, e, o| i - c - e + o);
    let t = |x: &(i64, i64, Vec<i64>)| json!({"amount": x.0, "prior": x.1, "months": x.2});
    let sec = |k: &str| json!(sections.get(k).cloned().unwrap_or_default());
    Ok(json!({
        "entity": entity_meta(conn, entity_id)?, "start": start, "end": end, "months": months, "compare": compare,
        "prior_range": prior.as_ref().map(|(_, s, e)| json!([s, e])),
        "income": sec("income"), "cogs": sec("cogs"), "expenses": sec("expenses"), "other_income": sec("other_income"),
        "totals": {"income": t(&inc), "cogs": t(&cogs), "gross_profit": t(&gross), "expenses": t(&exp), "other_income": t(&oth), "net_income": t(&net)},
        "unlabeled": unlabeled_count(conn, entity_id, &start, &end)?,
    }))
}

// ---------- Balance Sheet ----------

pub fn balance_sheet(conn: &Connection, args: &Value) -> Result<Value> {
    let entity_id = args.req_i64("entity_id")?;
    let as_of = args.req_str("as_of")?;
    let fy_start = format!("{}-01-01", &as_of[..4]);
    let accts = chart(conn, entity_id)?;
    let all = sums(conn, entity_id, None, &as_of)?;
    let ytd = sums(conn, entity_id, Some(&fy_start), &as_of)?;
    let mut assets = Vec::new();
    let mut liabilities = Vec::new();
    let mut equity = Vec::new();
    let mut prior_pl = 0i64;
    let mut ytd_pl = 0i64;
    for a in &accts {
        let bal = all.get(&a.id).copied().unwrap_or(0);
        match a.typ.as_str() {
            "income" | "expense" => {
                let y = ytd.get(&a.id).copied().unwrap_or(0);
                ytd_pl += y;
                prior_pl += bal - y;
            }
            _ => {
                if bal == 0 && a.role.as_deref() != Some("retained") {
                    continue;
                }
                let row = |amt: i64| json!({"account_id": a.id, "number": a.number, "name": a.name, "tax_line": a.tax_line, "amount": amt, "role": a.role});
                match a.typ.as_str() {
                    "asset" => assets.push(row(bal)),
                    "liability" => liabilities.push(row(-bal)),
                    _ => equity.push(row(-bal)),
                }
            }
        }
    }
    // Prior years' profit closes into Retained Earnings.
    if let Some(re) = equity.iter_mut().find(|r| r["role"] == "retained") {
        let v = re["amount"].as_i64().unwrap_or(0) - prior_pl;
        re["amount"] = json!(v);
    }
    equity.retain(|r| r["amount"].as_i64() != Some(0));
    equity.push(json!({"account_id": null, "number": "", "name": "Net Income (year to date)", "amount": -ytd_pl, "tax_line": null}));
    let sum = |v: &Vec<Value>| v.iter().map(|r| r["amount"].as_i64().unwrap_or(0)).sum::<i64>();
    let (ta, tl, te) = (sum(&assets), sum(&liabilities), sum(&equity));
    Ok(json!({
        "entity": entity_meta(conn, entity_id)?, "as_of": as_of, "assets": assets, "liabilities": liabilities, "equity": equity,
        "totals": {"assets": ta, "liabilities": tl, "equity": te, "liabilities_and_equity": tl + te},
        "balanced": ta == tl + te,
        "unlabeled": unlabeled_count(conn, entity_id, &fy_start, &as_of)?,
    }))
}

// ---------- Trial Balance ----------

pub fn trial_balance(conn: &Connection, args: &Value) -> Result<Value> {
    let entity_id = args.req_i64("entity_id")?;
    let as_of = args.req_str("as_of")?;
    let fy_start = format!("{}-01-01", &as_of[..4]);
    let accts = chart(conn, entity_id)?;
    let all = sums(conn, entity_id, None, &as_of)?;
    let ytd = sums(conn, entity_id, Some(&fy_start), &as_of)?;
    let prior_pl: i64 = accts.iter().filter(|a| a.typ == "income" || a.typ == "expense").map(|a| all.get(&a.id).copied().unwrap_or(0) - ytd.get(&a.id).copied().unwrap_or(0)).sum();
    let mut rows = Vec::new();
    let (mut td, mut tc) = (0i64, 0i64);
    for a in &accts {
        let mut bal = match a.typ.as_str() {
            "income" | "expense" => ytd.get(&a.id).copied().unwrap_or(0),
            _ => all.get(&a.id).copied().unwrap_or(0),
        };
        if a.role.as_deref() == Some("retained") {
            bal += prior_pl;
        }
        if bal == 0 {
            continue;
        }
        let (d, c) = if bal > 0 { (bal, 0) } else { (0, -bal) };
        td += d;
        tc += c;
        rows.push(json!({"account_id": a.id, "number": a.number, "name": a.name, "type": a.typ, "tax_line": a.tax_line, "debit": d, "credit": c}));
    }
    Ok(json!({"entity": entity_meta(conn, entity_id)?, "as_of": as_of, "rows": rows, "totals": {"debit": td, "credit": tc}, "balanced": td == tc}))
}

// ---------- General Ledger ----------

pub fn general_ledger(conn: &Connection, args: &Value) -> Result<Value> {
    let entity_id = args.req_i64("entity_id")?;
    let start = args.req_str("start")?;
    let end = args.req_str("end")?;
    let only = args.opt_i64("account_id");
    let accts = chart(conn, entity_id)?;
    let fy_start = format!("{}-01-01", &start[..4]);
    let before_all = sums(conn, entity_id, None, &util::fmt_date(util::parse_date(&start)? - chrono::Duration::days(1)))?;
    let before_fy = sums(conn, entity_id, Some(&fy_start), &util::fmt_date(util::parse_date(&start)? - chrono::Duration::days(1)))?;
    let mut stmt = conn.prepare(
        "SELECT l.account_id, e.id, e.date, e.source, e.kind, COALESCE(t.merchant_name, t.name, e.memo) AS payee, COALESCE(l.memo, e.note, '') AS memo, l.amount,
           (SELECT GROUP_CONCAT(a2.name, ', ') FROM journal_lines l2 JOIN ledger_accounts a2 ON a2.id=l2.account_id WHERE l2.entry_id=e.id AND l2.id!=l.id) AS split,
           c.name AS client, v.name AS vendor
         FROM journal_lines l JOIN journal_entries e ON e.id=l.entry_id LEFT JOIN bank_txns t ON t.id=e.bank_txn_id
         LEFT JOIN clients c ON c.id=l.client_id LEFT JOIN vendors v ON v.id=e.vendor_id
         WHERE e.entity_id=? AND e.date BETWEEN ? AND ? ORDER BY l.account_id, e.date, e.id, l.id",
    )?;
    let mut by: BTreeMap<i64, Vec<Value>> = BTreeMap::new();
    for r in stmt.query_map(params![entity_id, start, end], |r| {
        Ok((r.get::<_, i64>(0)?, json!({
            "entry_id": r.get::<_, i64>(1)?, "date": r.get::<_, String>(2)?, "source": r.get::<_, String>(3)?, "kind": r.get::<_, String>(4)?,
            "payee": r.get::<_, Option<String>>(5)?, "memo": r.get::<_, String>(6)?, "amount": r.get::<_, i64>(7)?,
            "split": r.get::<_, Option<String>>(8)?, "client": r.get::<_, Option<String>>(9)?, "vendor": r.get::<_, Option<String>>(10)?,
        })))
    })? {
        let (aid, v) = r?;
        by.entry(aid).or_default().push(v);
    }
    let mut out = Vec::new();
    for a in &accts {
        if only.is_some() && only != Some(a.id) {
            continue;
        }
        let opening = match a.typ.as_str() {
            "income" | "expense" => before_fy.get(&a.id).copied().unwrap_or(0),
            _ => before_all.get(&a.id).copied().unwrap_or(0),
        };
        let lines = by.remove(&a.id).unwrap_or_default();
        if lines.is_empty() && opening == 0 {
            continue;
        }
        let mut running = opening;
        let lines: Vec<Value> = lines
            .into_iter()
            .map(|mut l| {
                let amt = l["amount"].as_i64().unwrap();
                running += amt;
                l["debit"] = json!(amt.max(0));
                l["credit"] = json!((-amt).max(0));
                l["balance"] = json!(running);
                l
            })
            .collect();
        out.push(json!({"account_id": a.id, "number": a.number, "name": a.name, "type": a.typ, "opening": opening, "closing": running, "lines": lines}));
    }
    Ok(json!({"entity": entity_meta(conn, entity_id)?, "start": start, "end": end, "accounts": out}))
}

// ---------- supporting schedules ----------

pub fn recon_summary(conn: &Connection, entity_id: i64, year: i32) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT id, name, type FROM ledger_accounts WHERE entity_id=? AND role IN ('bank','card') ORDER BY number")?;
    let accts: Vec<(i64, String, String)> = stmt.query_map([entity_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::new();
    for (id, name, typ) in accts {
        let sign = if typ == "liability" { -1 } else { 1 };
        let mut months = Vec::new();
        for m in 1..=12u32 {
            let end = util::month_end(year, m);
            let end_s = util::fmt_date(end);
            let book: i64 = conn.query_row(
                "SELECT COALESCE(SUM(l.amount),0) FROM journal_lines l JOIN journal_entries e ON e.id=l.entry_id WHERE l.account_id=? AND e.date<=?",
                params![id, end_s],
                |r| r.get(0),
            )?;
            let rec: Option<(String, i64, Option<String>)> = conn
                .query_row(
                    "SELECT statement_date, statement_balance, completed_at FROM reconciliations WHERE account_id=? AND status='done' AND substr(statement_date,1,7)=? ORDER BY statement_date DESC LIMIT 1",
                    params![id, format!("{year}-{m:02}")],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .ok();
            months.push(json!({
                "month": format!("{year}-{m:02}"), "book_balance": book * sign,
                "statement_date": rec.as_ref().map(|r| r.0.clone()), "statement_balance": rec.as_ref().map(|r| r.1 * sign),
                "reconciled_at": rec.as_ref().and_then(|r| r.2.clone()),
            }));
        }
        out.push(json!({"account_id": id, "name": name, "months": months}));
    }
    Ok(Value::Array(out))
}

pub fn equity_activity(conn: &Connection, entity_id: i64, start: &str, end: &str) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT e.date, a.name, a.role, COALESCE(t.merchant_name, t.name, e.memo), l.amount, e.source FROM journal_lines l
         JOIN journal_entries e ON e.id=l.entry_id JOIN ledger_accounts a ON a.id=l.account_id LEFT JOIN bank_txns t ON t.id=e.bank_txn_id
         WHERE e.entity_id=? AND a.type='equity' AND e.date BETWEEN ? AND ? ORDER BY e.date",
    )?;
    let rows: Vec<Value> = stmt
        .query_map(params![entity_id, start, end], |r| {
            let amt: i64 = r.get(4)?;
            Ok(json!({"date": r.get::<_, String>(0)?, "account": r.get::<_, String>(1)?, "role": r.get::<_, Option<String>>(2)?, "memo": r.get::<_, Option<String>>(3)?,
                      "amount": -amt, "source": r.get::<_, String>(5)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut totals: BTreeMap<String, i64> = BTreeMap::new();
    for r in &rows {
        *totals.entry(r["account"].as_str().unwrap().to_string()).or_default() += r["amount"].as_i64().unwrap();
    }
    Ok(json!({"rows": rows, "totals": totals}))
}

pub fn threshold_1099(year: i32) -> i64 {
    if year >= 2026 { 200_000 } else { 60_000 }
}

pub fn vendor_1099(conn: &Connection, entity_id: i64, year: i32) -> Result<Value> {
    let (s, e) = (format!("{year}-01-01"), format!("{year}-12-31"));
    let mut stmt = conn.prepare(
        "SELECT v.id, v.name, v.is_1099, v.tin, v.address, v.w9_on_file,
           SUM(CASE WHEN ba.role='bank' THEN -bl.amount ELSE 0 END) AS non_card,
           SUM(-bl.amount) AS total, COUNT(*)
         FROM journal_entries je JOIN vendors v ON v.id=je.vendor_id
         JOIN journal_lines bl ON bl.entry_id=je.id AND bl.is_bank_line=1 JOIN ledger_accounts ba ON ba.id=bl.account_id
         WHERE je.entity_id=? AND je.date BETWEEN ? AND ? AND bl.amount<0 AND je.kind IN ('expense','asset')
         GROUP BY v.id ORDER BY non_card DESC",
    )?;
    let th = threshold_1099(year);
    let rows: Vec<Value> = stmt
        .query_map(params![entity_id, s, e], |r| {
            let non_card: i64 = r.get(6)?;
            let is1099 = r.get::<_, i64>(2)? != 0;
            Ok(json!({"vendor_id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "is_1099": is1099, "tin": r.get::<_, Option<String>>(3)?,
                      "address": r.get::<_, Option<String>>(4)?, "w9_on_file": r.get::<_, i64>(5)? != 0, "paid_by_bank": non_card,
                      "paid_total": r.get::<_, i64>(7)?, "payments": r.get::<_, i64>(8)?, "requires_1099": is1099 && non_card >= th}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(json!({"year": year, "threshold": th, "rows": rows}))
}

pub fn fixed_assets(conn: &Connection, entity_id: i64, year: i32) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT e.date, a.name, COALESCE(l.memo, t.merchant_name, t.name, e.memo), l.amount, v.name,
           (SELECT COUNT(*) FROM attachments x WHERE x.bank_txn_id=e.bank_txn_id OR x.entry_id=e.id)
         FROM journal_lines l JOIN journal_entries e ON e.id=l.entry_id JOIN ledger_accounts a ON a.id=l.account_id
         LEFT JOIN bank_txns t ON t.id=e.bank_txn_id LEFT JOIN vendors v ON v.id=e.vendor_id
         WHERE e.entity_id=? AND a.role='fixed_asset' AND l.amount>0 AND e.date BETWEEN ? AND ? ORDER BY e.date",
    )?;
    let rows: Vec<Value> = stmt
        .query_map(params![entity_id, format!("{year}-01-01"), format!("{year}-12-31")], |r| {
            Ok(json!({"date": r.get::<_, String>(0)?, "account": r.get::<_, String>(1)?, "description": r.get::<_, Option<String>>(2)?,
                      "cost": r.get::<_, i64>(3)?, "vendor": r.get::<_, Option<String>>(4)?, "receipts": r.get::<_, i64>(5)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}

pub fn invoice_register(conn: &Connection, entity_id: i64, start: &str, end: &str) -> Result<Value> {
    let all = invoices::list_invoices(conn, Some(entity_id))?;
    let issued: Vec<Value> = all.as_array().unwrap().iter().filter(|i| {
        let d = i["issue_date"].as_str().unwrap_or("");
        d >= start && d <= end && i["status"] != "draft"
    }).cloned().collect();
    let open_at_end: Vec<Value> = all.as_array().unwrap().iter().filter(|i| {
        let issued = i["issue_date"].as_str().unwrap_or("") <= end;
        let sent = i["status"] == "sent" || (i["status"] == "paid" && i["paid_at"].as_str().unwrap_or("") > end);
        issued && sent
    }).cloned().collect();
    Ok(json!({"issued": issued, "open_at_end": open_at_end}))
}

pub fn payroll_summary(conn: &Connection, entity_id: i64, year: i32) -> Result<Value> {
    let mut quarters = Vec::new();
    for q in 0..4u32 {
        let s = format!("{year}-{:02}-01", q * 3 + 1);
        let e = util::fmt_date(util::month_end(year, q * 3 + 3));
        let get = |role: &str| -> Result<i64> {
            Ok(conn.query_row(
                "SELECT COALESCE(SUM(l.amount),0) FROM journal_lines l JOIN journal_entries je ON je.id=l.entry_id JOIN ledger_accounts a ON a.id=l.account_id
                 WHERE je.entity_id=? AND a.role=? AND je.date BETWEEN ? AND ?",
                params![entity_id, role, s, e],
                |r| r.get(0),
            )?)
        };
        quarters.push(json!({"quarter": format!("Q{}", q + 1), "officer_comp": get("officer_comp")?, "wages": get("wages")?, "payroll_taxes": get("payroll_taxes")?}));
    }
    let clearing: i64 = conn.query_row(
        "SELECT COALESCE(SUM(l.amount),0) FROM journal_lines l JOIN journal_entries je ON je.id=l.entry_id JOIN ledger_accounts a ON a.id=l.account_id
         WHERE je.entity_id=? AND a.role='payroll_clearing' AND je.date<=?",
        params![entity_id, format!("{year}-12-31")],
        |r| r.get(0),
    )?;
    Ok(json!({"quarters": quarters, "clearing_balance": -clearing}))
}

// ---------- spending (pie charts) ----------

/// { entity_ids?: [..], start, end } → expense categories grouped, plus income.
pub fn spending(conn: &Connection, args: &Value) -> Result<Value> {
    let start = args.req_str("start")?;
    let end = args.req_str("end")?;
    let ids: Vec<i64> = match args.get("entity_ids").and_then(|v| v.as_array()) {
        Some(a) if !a.is_empty() => a.iter().filter_map(|v| v.as_i64()).collect(),
        _ => conn.prepare("SELECT id FROM entities")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?,
    };
    let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    let sql = format!(
        "SELECT a.id, a.name, a.group_name, a.type, en.id, en.short_name, en.color, en.kind, SUM(l.amount), COUNT(DISTINCT e.id)
         FROM journal_lines l JOIN journal_entries e ON e.id=l.entry_id JOIN ledger_accounts a ON a.id=l.account_id JOIN entities en ON en.id=e.entity_id
         WHERE e.date BETWEEN ? AND ? AND a.type IN ('expense','income') AND e.source!='opening' AND en.id IN ({placeholders})
         GROUP BY a.id"
    );
    let mut p: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(start.clone()), Box::new(end.clone())];
    for i in &ids {
        p.push(Box::new(*i));
    }
    let refs: Vec<&dyn rusqlite::ToSql> = p.iter().map(|b| b.as_ref()).collect();
    let mut stmt = conn.prepare(&sql)?;
    let mut categories = Vec::new();
    let mut income = Vec::new();
    for r in stmt.query_map(refs.as_slice(), |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, String>(5)?,
            r.get::<_, String>(6)?, r.get::<_, String>(7)?, r.get::<_, i64>(8)?, r.get::<_, i64>(9)?))
    })? {
        let (aid, name, group, typ, eid, short, color, kind, sum, n) = r?;
        let row = json!({"account_id": aid, "name": name, "group": group.unwrap_or_else(|| "Other".into()), "entity_id": eid, "entity_short": short,
                         "entity_color": color, "is_business": kind != "household", "amount": if typ == "income" { -sum } else { sum }, "count": n});
        if typ == "income" {
            income.push(row);
        } else if sum != 0 {
            categories.push(row);
        }
    }
    categories.sort_by(|a, b| b["amount"].as_i64().cmp(&a["amount"].as_i64()));
    let mut groups: BTreeMap<(i64, String), (i64, String, String, bool)> = BTreeMap::new();
    for c in &categories {
        let k = (c["entity_id"].as_i64().unwrap(), c["group"].as_str().unwrap().to_string());
        let g = groups.entry(k).or_insert((0, c["entity_short"].as_str().unwrap().into(), c["entity_color"].as_str().unwrap().into(), c["is_business"].as_bool().unwrap()));
        g.0 += c["amount"].as_i64().unwrap();
    }
    let mut groups: Vec<Value> = groups
        .into_iter()
        .map(|((eid, g), (amt, short, color, biz))| json!({"entity_id": eid, "group": g, "amount": amt, "entity_short": short, "entity_color": color, "is_business": biz}))
        .collect();
    groups.sort_by(|a, b| b["amount"].as_i64().cmp(&a["amount"].as_i64()));
    let total: i64 = categories.iter().map(|c| c["amount"].as_i64().unwrap()).sum();
    let total_income: i64 = income.iter().map(|c| c["amount"].as_i64().unwrap()).sum();
    let unlabeled: i64 = {
        let sql = format!(
            "SELECT COUNT(*), COALESCE(SUM(CASE WHEN t.amount>0 THEN t.amount ELSE 0 END),0) FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id
             WHERE t.status='inbox' AND b.type!='investment' AND t.date BETWEEN ? AND ? AND b.entity_id IN ({placeholders})"
        );
        conn.query_row(&sql, refs.as_slice(), |r| r.get::<_, i64>(0))?
    };
    Ok(json!({"start": start, "end": end, "categories": categories, "groups": groups, "income": income, "total": total, "total_income": total_income, "unlabeled": unlabeled}))
}

pub fn monthly_trend(conn: &Connection, args: &Value) -> Result<Value> {
    let months = args.opt_i64("months").unwrap_or(12).clamp(1, 36) as i32;
    let entity = args.opt_i64("entity_id");
    let today = util::today();
    let first = util::add_months(chrono::NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap(), -(months - 1));
    let mut stmt = conn.prepare(
        "SELECT substr(e.date,1,7), a.type, en.kind!='household', SUM(l.amount) FROM journal_lines l JOIN journal_entries e ON e.id=l.entry_id
         JOIN ledger_accounts a ON a.id=l.account_id JOIN entities en ON en.id=e.entity_id
         WHERE e.date>=? AND a.type IN ('income','expense') AND (?2 IS NULL OR e.entity_id=?2) GROUP BY 1,2,3",
    )?;
    let mut map: BTreeMap<String, Value> = BTreeMap::new();
    for i in 0..months {
        let m = util::add_months(first, i).format("%Y-%m").to_string();
        map.insert(m.clone(), json!({"month": m, "income": 0, "spending": 0, "business_spending": 0, "household_spending": 0}));
    }
    for r in stmt.query_map(params![util::fmt_date(first), entity], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?, r.get::<_, i64>(3)?)))? {
        let (m, typ, biz, sum) = r?;
        if let Some(v) = map.get_mut(&m) {
            if typ == "income" {
                v["income"] = json!(v["income"].as_i64().unwrap() - sum);
            } else {
                v["spending"] = json!(v["spending"].as_i64().unwrap() + sum);
                let k = if biz { "business_spending" } else { "household_spending" };
                v[k] = json!(v[k].as_i64().unwrap() + sum);
            }
        }
    }
    Ok(Value::Array(map.into_values().collect()))
}

// ---------- household tax summary ----------

pub fn tax_summary(conn: &Connection, year: i32) -> Result<Value> {
    let (s, e) = (format!("{year}-01-01"), format!("{year}-12-31"));
    let mut stmt = conn.prepare(
        "SELECT a.tax_line, a.name, SUM(l.amount), COUNT(*) FROM journal_lines l JOIN journal_entries je ON je.id=l.entry_id
         JOIN ledger_accounts a ON a.id=l.account_id JOIN entities en ON en.id=je.entity_id
         WHERE en.kind='household' AND a.tax_line IS NOT NULL AND je.date BETWEEN ? AND ? AND l.is_bank_line=0 GROUP BY a.id ORDER BY a.tax_line",
    )?;
    let household: Vec<Value> = stmt
        .query_map(params![s, e], |r| {
            let sum: i64 = r.get(2)?;
            Ok(json!({"tax_line": r.get::<_, String>(0)?, "account": r.get::<_, String>(1)?, "amount": sum.abs(), "count": r.get::<_, i64>(3)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut businesses = Vec::new();
    let ents: Vec<(i64, String, String, f64, String)> = conn
        .prepare("SELECT id, name, kind, ownership_pct, owners FROM entities WHERE kind!='household' ORDER BY sort")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, name, kind, pct, owners) in ents {
        let p = pnl(conn, &json!({"entity_id": id, "start": s, "end": e}))?;
        let ni = p["totals"]["net_income"]["amount"].as_i64().unwrap_or(0);
        let eq = equity_activity(conn, id, &s, &e)?;
        let dist: i64 = eq["rows"].as_array().unwrap().iter().filter(|r| r["role"] == "distributions").map(|r| -r["amount"].as_i64().unwrap()).sum();
        businesses.push(json!({
            "entity_id": id, "name": name, "kind": kind, "net_income": ni, "our_share_pct": pct, "our_share": (ni as f64 * pct / 100.0).round() as i64,
            "distributions": dist, "owners": serde_json::from_str::<Value>(&owners).unwrap_or(json!([])),
            "form": match kind.as_str() { "s_corp" => "Form 1120-S → K-1 (Schedule E)", "partnership" => "Form 1065 → K-1 (Schedule E)", _ => "Schedule C on Form 1040" },
            "unlabeled": p["unlabeled"],
        }));
    }
    Ok(json!({"year": year, "household": household, "businesses": businesses, "retirement": retirement_contributions(conn, year)?}))
}

/// IRA + Roth IRA contribution limit (under 50), shared across both account types per person.
pub fn ira_limit(year: i32) -> i64 {
    if year >= 2026 { 750_000 } else { 700_000 }
}

/// Money moved from one of your brokerage accounts to another ("Contribution
/// from Robinhood Traditional IRA account ending in 1234") rather than new cash.
const INTERNAL_MOVE: &str = "(lower(t.name) LIKE '% from %' AND lower(t.name) LIKE '%account ending%')";

/// New money deposited into each IRA/Roth account as the brokerage reports it,
/// with a year-end projection at the current cadence. Conversions and rollovers
/// between your own accounts don't count toward the limit and are shown apart.
pub fn retirement_contributions(conn: &Connection, year: i32) -> Result<Value> {
    let sql = format!(
        "SELECT b.id, COALESCE(NULLIF(b.nickname,''), b.name), b.institution, b.mask, b.owner,
           SUM(CASE WHEN NOT {INTERNAL_MOVE} THEN -t.amount ELSE 0 END),
           SUM(CASE WHEN NOT {INTERNAL_MOVE} THEN 1 ELSE 0 END),
           MIN(CASE WHEN NOT {INTERNAL_MOVE} THEN t.date END), MAX(CASE WHEN NOT {INTERNAL_MOVE} THEN t.date END),
           SUM(CASE WHEN {INTERNAL_MOVE} THEN -t.amount ELSE 0 END)
         FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id
         WHERE b.type='investment' AND (lower(b.subtype) LIKE '%ira%' OR lower(b.subtype) LIKE '%roth%') AND b.hidden=0
           AND t.source='plaid_inv' AND t.amount<0 AND t.date BETWEEN ? AND ?
         GROUP BY b.id ORDER BY b.owner, b.name"
    );
    let mut stmt = conn.prepare(&sql)?;
    let today = util::today();
    let year_end = chrono::NaiveDate::from_ymd_opt(year, 12, 31).unwrap();
    let limit = ira_limit(year);
    let rows: Vec<Value> = stmt
        .query_map(params![format!("{year}-01-01"), format!("{year}-12-31")], |r| {
            let (total, n, first, last, moved_in): (i64, i64, Option<String>, Option<String>, i64) = (r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?);
            let mut projected = total;
            if let (true, true, Some(first), Some(last)) = (year == today.year(), n >= 3, &first, &last) {
                let (f, l) = (util::parse_date(first).unwrap(), util::parse_date(last).unwrap());
                let interval = ((l - f).num_days() as f64 / (n - 1) as f64).max(1.0);
                let remaining = ((year_end - l).num_days() as f64 / interval).floor() as i64;
                projected = total + remaining * (total / n);
            }
            Ok(json!({
                "bank_account_id": r.get::<_, i64>(0)?, "name": accounts::account_label(&r.get::<_, String>(2)?, &r.get::<_, String>(1)?, r.get::<_, Option<String>>(3)?.as_deref()),
                "owner": r.get::<_, Option<String>>(4)?, "total": total, "deposits": n, "first": first, "last": last,
                "projected": projected, "limit": limit, "over": projected > limit || total > limit, "moved_in": moved_in,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}

// ---------- consistency checks ----------

pub fn bank_check(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT b.id, b.type, b.balance_current, b.ledger_account_id, b.entity_id, e.books_start, e.short_name,
           (SELECT COALESCE(SUM(amount),0) FROM journal_lines WHERE account_id=b.ledger_account_id) AS books,
           (SELECT COALESCE(SUM(t.amount),0) FROM bank_txns t WHERE t.bank_account_id=b.id AND t.status='inbox' AND t.pending=0 AND t.date>=e.books_start) AS unlabeled,
           (SELECT COUNT(*) FROM bank_txns t WHERE t.bank_account_id=b.id AND t.status='inbox' AND t.pending=0 AND t.date>=e.books_start) AS unlabeled_n,
           (SELECT COALESCE(SUM(t.amount),0) FROM bank_txns t WHERE t.bank_account_id=b.id AND t.status='labeled' AND t.pending=1) AS labeled_pending,
           (SELECT COUNT(*) FROM journal_entries je WHERE je.entity_id=b.entity_id AND je.source='opening') AS has_opening
         FROM bank_accounts b JOIN entities e ON e.id=b.entity_id
         WHERE b.track_transactions=1 AND b.hidden=0 AND b.balance_current IS NOT NULL",
    )?;
    let rows: Vec<Value> = stmt
        .query_map([], |r| {
            let typ: String = r.get(1)?;
            let cur: i64 = r.get(2)?;
            let bank_ledger = if typ == "credit" || typ == "loan" { -cur } else { cur };
            let books: i64 = r.get(7)?;
            let unl: i64 = r.get(8)?;
            let lp: i64 = r.get(10)?;
            // books + effect of unlabeled posted − effect of labeled pending should equal the bank.
            let expected = books - unl + lp;
            Ok(json!({"bank_account_id": r.get::<_, i64>(0)?, "entity_short": r.get::<_, String>(6)?, "bank_balance": bank_ledger, "books_balance": books,
                      "unlabeled_count": r.get::<_, i64>(9)?, "unlabeled_effect": -unl, "labeled_pending_effect": -lp,
                      "difference": bank_ledger - expected, "has_opening": r.get::<_, i64>(11)? > 0}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let since = util::fmt_date(util::today() - chrono::Duration::days(7));
    let mut out = Vec::new();
    for mut v in rows {
        let bid = v["bank_account_id"].as_i64().unwrap();
        v["name"] = json!(accounts::display_name(conn, bid).unwrap_or_default());
        let diff = v["difference"].as_i64().unwrap_or(0);
        let settling = diff != 0 && {
            let recent: Vec<i64> = conn
                .prepare("SELECT amount FROM bank_txns WHERE bank_account_id=? AND date>=? ORDER BY date DESC, id DESC LIMIT 12")?
                .query_map(params![bid, since], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            explained_by(diff, &recent)
        };
        v["settling"] = json!(settling);
        out.push(v);
    }
    Ok(Value::Array(out))
}

/// Plaid's balance and its transaction list update at slightly different
/// times, so a gap made up entirely of the last week's charges (counted or
/// not yet counted on either side) is in-flight, not a real discrepancy.
fn explained_by(diff: i64, recent: &[i64]) -> bool {
    let mut reachable: std::collections::HashSet<i64> = [0].into_iter().collect();
    for a in recent {
        let mut next = reachable.clone();
        for s in &reachable {
            next.insert(s + a);
            next.insert(s - a);
        }
        reachable = next;
        if reachable.contains(&diff) {
            return true;
        }
    }
    reachable.contains(&diff)
}

pub fn unmatched_transfers(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT t.id FROM bank_txns t JOIN journal_entries e ON e.bank_txn_id=t.id WHERE e.kind='transfer' AND t.match_group IS NULL ORDER BY t.date DESC LIMIT 200",
    )?;
    let ids: Vec<i64> = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(ids.into_iter().filter_map(|id| inbox::txn_row(conn, id).ok()).collect()))
}

pub fn dashboard(conn: &Connection) -> Result<Value> {
    let today = util::today();
    let month_start = chrono::NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();
    let last_start = util::add_months(month_start, -1);
    let last_end = month_start - chrono::Duration::days(1);
    let this_month = spending(conn, &json!({"start": util::fmt_date(month_start), "end": util::fmt_date(today)}))?;
    let last_month = spending(conn, &json!({"start": util::fmt_date(last_start), "end": util::fmt_date(last_end)}))?;
    let nw = networth::summary(conn)?;
    let recurring = recurring::list(conn)?;
    let due: Vec<Value> = recurring.as_array().unwrap().iter().filter(|r| r["active"] == true && (r["status"] == "due_soon" || r["status"] == "late")).cloned().collect();
    let unbilled: i64 = conn.query_row(
        "SELECT COALESCE(SUM(l.amount),0) FROM journal_lines l WHERE l.billable=1 AND l.billed_elsewhere IS NULL AND NOT EXISTS (SELECT 1 FROM invoice_lines il WHERE il.source_line_id=l.id)",
        [],
        |r| r.get(0),
    )?;
    let open_inv: (i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM((SELECT SUM(amount) FROM invoice_lines il WHERE il.invoice_id=i.id)),0) FROM invoices i WHERE status='sent'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let items: Vec<Value> = crate::plaid::list_items(conn)?.as_array().unwrap().iter().filter(|i| !i["error_code"].is_null()).cloned().collect();
    let checks: Vec<Value> = bank_check(conn)?
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["has_opening"] == true && c["difference"].as_i64() != Some(0) && c["settling"] != true)
        .cloned()
        .collect();
    Ok(json!({
        "inbox": inbox::inbox_counts(conn)?, "streak": inbox::streak(conn)?,
        "this_month": {"total": this_month["total"], "income": this_month["total_income"], "groups": this_month["groups"]},
        "last_month": {"total": last_month["total"], "income": last_month["total_income"]},
        "net_worth": nw["net_worth"], "net_worth_history": nw["history"],
        "upcoming": calendar::upcoming(conn, 30)?, "recurring_due": due,
        "unbilled_total": unbilled, "open_invoices": {"count": open_inv.0, "total": open_inv.1},
        "connection_errors": items, "bank_mismatches": checks,
        "last_sync": accounts::get_setting(conn, "last_sync")?,
        "unassigned_accounts": accounts::unassigned(conn)?,
        "retirement_alerts": retirement_contributions(conn, today.year())?.as_array().unwrap().iter().filter(|r| r["over"] == true).cloned().collect::<Vec<_>>(),
        "trend": monthly_trend(conn, &json!({"months": 6}))?,
    }))
}
