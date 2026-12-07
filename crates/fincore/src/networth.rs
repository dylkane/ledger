use crate::util::{self, ArgExt};
use anyhow::{bail, Result};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn bucket(typ: &str, subtype: Option<&str>) -> &'static str {
    match (typ, subtype.unwrap_or("")) {
        ("depository", _) => "Cash",
        ("credit", _) => "Credit cards",
        ("loan", _) => "Loans",
        ("investment", s) if s.contains("ira") || s.contains("roth") || s.contains("401") || s.contains("retirement") => "Retirement",
        ("investment", s) if s.contains("crypto") => "Crypto",
        ("investment", _) => "Investments",
        _ => "Other",
    }
}

fn asset_bucket(kind: &str) -> &'static str {
    match kind {
        "vehicle" => "Vehicles",
        "boat" => "Boat",
        "property" => "Real estate",
        "cash" => "Cash",
        "liability" => "Loans",
        _ => "Other assets",
    }
}

pub fn summary(conn: &Connection) -> Result<Value> {
    let mut items = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT b.id, b.institution, COALESCE(NULLIF(b.nickname,''), b.name), b.mask, b.type, b.subtype, b.balance_current, b.balance_updated_at,
           e.short_name, e.color, COALESCE(e.ownership_pct, 100), e.id
         FROM bank_accounts b LEFT JOIN entities e ON e.id=b.entity_id
         WHERE b.in_net_worth=1 AND b.hidden=0 AND b.balance_current IS NOT NULL",
    )?;
    for r in stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, String>(4)?,
            r.get::<_, Option<String>>(5)?, r.get::<_, i64>(6)?, r.get::<_, Option<String>>(7)?, r.get::<_, Option<String>>(8)?,
            r.get::<_, Option<String>>(9)?, r.get::<_, f64>(10)?, r.get::<_, Option<i64>>(11)?,
        ))
    })? {
        let (id, inst, name, mask, typ, sub, bal, updated, ent, color, pct, eid) = r?;
        let liability = typ == "credit" || typ == "loan";
        let signed = if liability { -bal } else { bal };
        let share = (signed as f64 * pct / 100.0).round() as i64;
        items.push(json!({
            "source": "plaid", "id": id, "name": crate::accounts::account_label(&inst, &name, mask.as_deref()),
            "bucket": bucket(&typ, sub.as_deref()), "balance": signed, "value": share, "ownership_pct": pct,
            "entity_short": ent.unwrap_or_else(|| "Personal".into()), "entity_color": color, "entity_id": eid, "updated": updated,
        }));
    }
    let mut stmt = conn.prepare(
        "SELECT a.id, a.name, a.kind, a.is_liability, a.note, v.value, v.date FROM manual_assets a
         JOIN asset_values v ON v.id=(SELECT id FROM asset_values WHERE asset_id=a.id ORDER BY date DESC, id DESC LIMIT 1)
         WHERE a.active=1",
    )?;
    for r in stmt.query_map([], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, i64>(5)?, r.get::<_, String>(6)?))
    })? {
        let (id, name, kind, liab, note, value, date) = r?;
        let v = if liab != 0 { -value } else { value };
        items.push(json!({"source": "manual", "id": id, "name": name, "kind": kind, "bucket": if liab != 0 { "Loans" } else { asset_bucket(&kind) },
                          "balance": v, "value": v, "ownership_pct": 100.0, "entity_short": "Personal", "updated": date, "note": note}));
    }
    let assets: i64 = items.iter().map(|i| i["value"].as_i64().unwrap()).filter(|v| *v > 0).sum();
    let liabilities: i64 = items.iter().map(|i| i["value"].as_i64().unwrap()).filter(|v| *v < 0).sum();
    let mut by_bucket: BTreeMap<String, i64> = BTreeMap::new();
    for i in &items {
        *by_bucket.entry(i["bucket"].as_str().unwrap().to_string()).or_default() += i["value"].as_i64().unwrap();
    }
    Ok(json!({
        "net_worth": assets + liabilities, "assets": assets, "liabilities": -liabilities, "items": items,
        "buckets": by_bucket.into_iter().map(|(k, v)| json!({"name": k, "value": v})).collect::<Vec<_>>(),
        "history": history(conn)?,
    }))
}

/// Net worth on each day we have balance snapshots, carrying forward the
/// latest known balance of every account and manual asset.
pub fn history(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT h.date, h.bank_account_id, h.current, b.type, COALESCE(e.ownership_pct,100) FROM balance_history h
         JOIN bank_accounts b ON b.id=h.bank_account_id LEFT JOIN entities e ON e.id=b.entity_id
         WHERE b.in_net_worth=1 AND b.hidden=0 ORDER BY h.date",
    )?;
    let rows: Vec<(String, i64, i64, String, f64)> =
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut stmt = conn.prepare("SELECT v.date, v.asset_id, v.value, a.is_liability FROM asset_values v JOIN manual_assets a ON a.id=v.asset_id WHERE a.active=1 ORDER BY v.date")?;
    let assets: Vec<(String, i64, i64, i64)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut dates: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
    dates.dedup();
    let mut latest_acct: BTreeMap<i64, i64> = BTreeMap::new();
    let mut latest_asset: BTreeMap<i64, i64> = BTreeMap::new();
    let (mut ri, mut ai) = (0, 0);
    let mut out = Vec::new();
    for d in dates {
        while ri < rows.len() && rows[ri].0 <= d {
            let (_, id, cur, typ, pct) = &rows[ri];
            let signed = if typ == "credit" || typ == "loan" { -cur } else { *cur };
            latest_acct.insert(*id, (signed as f64 * pct / 100.0).round() as i64);
            ri += 1;
        }
        while ai < assets.len() && assets[ai].0 <= d {
            let (_, id, v, liab) = &assets[ai];
            latest_asset.insert(*id, if *liab != 0 { -v } else { *v });
            ai += 1;
        }
        out.push(json!({"date": d, "value": latest_acct.values().sum::<i64>() + latest_asset.values().sum::<i64>()}));
    }
    Ok(Value::Array(out))
}

pub fn list_assets(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT id, name, kind, is_liability, note, active FROM manual_assets ORDER BY active DESC, name")?;
    let mut out = Vec::new();
    for r in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, i64>(5)?)))? {
        let (id, name, kind, liab, note, active) = r?;
        let mut vs = conn.prepare("SELECT id, date, value FROM asset_values WHERE asset_id=? ORDER BY date DESC, id DESC")?;
        let values: Vec<Value> = vs
            .query_map([id], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "date": r.get::<_, String>(1)?, "value": r.get::<_, i64>(2)?})))?
            .collect::<rusqlite::Result<_>>()?;
        out.push(json!({"id": id, "name": name, "kind": kind, "is_liability": liab != 0, "note": note, "active": active != 0, "values": values}));
    }
    Ok(Value::Array(out))
}

/// { id?, name, kind, is_liability?, note?, value?, date? }
pub fn save_asset(conn: &Connection, args: &Value) -> Result<Value> {
    let name = args.req_str("name")?;
    if name.trim().is_empty() {
        bail!("Name is required");
    }
    let kind = args.opt_str("kind").unwrap_or_else(|| "other".into());
    let id = if let Some(id) = args.opt_i64("id") {
        conn.execute(
            "UPDATE manual_assets SET name=?, kind=?, is_liability=?, note=?, active=COALESCE(?,active) WHERE id=?",
            params![name, kind, args.opt_bool("is_liability").unwrap_or(false) as i64, args.opt_str("note"), args.opt_bool("active").map(|b| b as i64), id],
        )?;
        id
    } else {
        conn.execute(
            "INSERT INTO manual_assets(name,kind,is_liability,note) VALUES(?,?,?,?)",
            params![name, kind, args.opt_bool("is_liability").unwrap_or(false) as i64, args.opt_str("note")],
        )?;
        conn.last_insert_rowid()
    };
    if let Some(v) = args.opt_i64("value") {
        let date = args.opt_str("date").unwrap_or_else(util::today_str);
        util::parse_date(&date)?;
        conn.execute("INSERT INTO asset_values(asset_id,date,value) VALUES(?,?,?)", params![id, date, v])?;
    }
    list_assets(conn)
}

pub fn delete_asset(conn: &Connection, id: i64) -> Result<Value> {
    conn.execute("DELETE FROM manual_assets WHERE id=?", [id])?;
    list_assets(conn)
}

pub fn delete_asset_value(conn: &Connection, id: i64) -> Result<Value> {
    conn.execute("DELETE FROM asset_values WHERE id=?", [id])?;
    list_assets(conn)
}
