//! Free-form tags ("Side project", "Wedding", "Boat rebuild") for tracking money
//! across categories and entities. Separate from the books; they never affect
//! accounting reports.
use crate::util::{self, ArgExt};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection};
use serde_json::{json, Value};

const COLORS: &[&str] = &["#6366f1", "#0ea5e9", "#10b981", "#f59e0b", "#ef4444", "#8b5cf6", "#ec4899", "#14b8a6", "#f97316", "#64748b"];

pub fn list(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT t.id, t.name, t.color, (SELECT COUNT(*) FROM txn_tags x WHERE x.tag_id=t.id) FROM tags t ORDER BY t.name COLLATE NOCASE")?;
    let rows: Vec<Value> = stmt
        .query_map([], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "color": r.get::<_, String>(2)?, "count": r.get::<_, i64>(3)?})))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}

pub fn ensure(conn: &Connection, name: &str) -> Result<i64> {
    let name = name.trim();
    if name.is_empty() {
        bail!("Tag name is empty");
    }
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM tags", [], |r| r.get(0))?;
    conn.execute("INSERT OR IGNORE INTO tags(name,color) VALUES(?,?)", params![name, COLORS[n as usize % COLORS.len()]])?;
    Ok(conn.query_row("SELECT id FROM tags WHERE name=? COLLATE NOCASE", [name], |r| r.get(0))?)
}

/// Replaces a transaction's tags with these names.
pub fn set_for_txn(conn: &Connection, txn_id: i64, names: &[String]) -> Result<()> {
    conn.execute("DELETE FROM txn_tags WHERE bank_txn_id=?", [txn_id])?;
    for n in names {
        if n.trim().is_empty() {
            continue;
        }
        let id = ensure(conn, n)?;
        conn.execute("INSERT OR IGNORE INTO txn_tags(bank_txn_id,tag_id) VALUES(?,?)", params![txn_id, id])?;
    }
    Ok(())
}

pub fn names_for(conn: &Connection, txn_id: i64) -> Result<Vec<String>> {
    Ok(conn
        .prepare("SELECT t.name FROM txn_tags x JOIN tags t ON t.id=x.tag_id WHERE x.bank_txn_id=? ORDER BY t.name")?
        .query_map([txn_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn parse_names(v: Option<&Value>) -> Option<Vec<String>> {
    v.and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
}

pub fn update(conn: &Connection, args: &Value) -> Result<Value> {
    let id = args.req_i64("id")?;
    if let Some(n) = args.opt_str("name").filter(|s| !s.trim().is_empty()) {
        conn.execute("UPDATE tags SET name=? WHERE id=?", params![n.trim(), id]).map_err(|_| anyhow!("A tag named {n} already exists"))?;
    }
    if let Some(c) = args.opt_str("color") {
        conn.execute("UPDATE tags SET color=? WHERE id=?", params![c, id])?;
    }
    list(conn)
}

pub fn delete(conn: &Connection, id: i64) -> Result<Value> {
    conn.execute("DELETE FROM tags WHERE id=?", [id])?;
    list(conn)
}

/// Money out and in per tag for a period, plus the last 12 months for one tag.
/// Uses the transaction amounts as the bank reports them.
pub fn report(conn: &Connection, args: &Value) -> Result<Value> {
    let start = args.req_str("start")?;
    let end = args.req_str("end")?;
    let mut stmt = conn.prepare(
        "SELECT g.id, g.name, g.color,
           COALESCE(SUM(CASE WHEN t.amount>0 THEN t.amount END),0), COALESCE(SUM(CASE WHEN t.amount<0 THEN -t.amount END),0), COUNT(t.id)
         FROM tags g LEFT JOIN txn_tags x ON x.tag_id=g.id
         LEFT JOIN bank_txns t ON t.id=x.bank_txn_id AND t.status IN ('inbox','labeled') AND t.date BETWEEN ? AND ?
         GROUP BY g.id ORDER BY 4 DESC, g.name",
    )?;
    let tags: Vec<Value> = stmt
        .query_map(params![start, end], |r| {
            let (out, inn): (i64, i64) = (r.get(3)?, r.get(4)?);
            Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "color": r.get::<_, String>(2)?, "spent": out, "received": inn, "net": inn - out, "count": r.get::<_, i64>(5)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut months = Vec::new();
    if let Some(tag) = args.opt_i64("tag_id") {
        let today = util::today();
        let first = util::add_months(chrono::NaiveDate::from_ymd_opt(chrono::Datelike::year(&today), chrono::Datelike::month(&today), 1).unwrap(), -11);
        for i in 0..12 {
            let m = util::add_months(first, i);
            let (ms, me) = (util::fmt_date(m), util::fmt_date(util::add_months(m, 1) - chrono::Duration::days(1)));
            let (out, inn): (i64, i64) = conn.query_row(
                "SELECT COALESCE(SUM(CASE WHEN t.amount>0 THEN t.amount END),0), COALESCE(SUM(CASE WHEN t.amount<0 THEN -t.amount END),0)
                 FROM txn_tags x JOIN bank_txns t ON t.id=x.bank_txn_id WHERE x.tag_id=? AND t.status IN ('inbox','labeled') AND t.date BETWEEN ? AND ?",
                params![tag, ms, me],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            months.push(json!({"month": m.format("%Y-%m").to_string(), "spending": out, "income": inn}));
        }
    }
    Ok(json!({"tags": tags, "months": months}))
}
