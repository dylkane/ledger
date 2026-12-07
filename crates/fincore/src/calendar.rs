use crate::util::{self, ArgExt};
use anyhow::{bail, Result};
use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{params, Connection};
use serde_json::{json, Value};

struct Event {
    id: i64,
    title: String,
    note: Option<String>,
    entity_id: Option<i64>,
    rule: String,
    date: Option<String>,
    dates: Vec<String>,
    day: Option<i64>,
    remind_days: i64,
}

fn load(conn: &Connection) -> Result<Vec<Event>> {
    let mut stmt = conn.prepare("SELECT id, title, note, entity_id, rule, date, dates, day, remind_days FROM calendar_events WHERE active=1")?;
    let rows = stmt
        .query_map([], |r| {
            let dates: Option<String> = r.get(6)?;
            Ok(Event {
                id: r.get(0)?,
                title: r.get(1)?,
                note: r.get(2)?,
                entity_id: r.get(3)?,
                rule: r.get(4)?,
                date: r.get(5)?,
                dates: dates.and_then(|d| serde_json::from_str(&d).ok()).unwrap_or_default(),
                day: r.get(7)?,
                remind_days: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn expand(e: &Event, start: NaiveDate, end: NaiveDate) -> Vec<NaiveDate> {
    let mut out = Vec::new();
    match e.rule.as_str() {
        "once" => {
            if let Some(d) = e.date.as_deref().and_then(|d| util::parse_date(d).ok()) {
                if d >= start && d <= end {
                    out.push(d);
                }
            }
        }
        "monthly" => {
            let day = e.day.unwrap_or(1).clamp(1, 28) as u32;
            let mut m = NaiveDate::from_ymd_opt(start.year(), start.month(), 1).unwrap();
            while m <= end {
                let d = util::roll_weekend(NaiveDate::from_ymd_opt(m.year(), m.month(), day).unwrap());
                if d >= start && d <= end {
                    out.push(d);
                }
                m = util::add_months(m, 1);
            }
        }
        _ => {
            for y in start.year()..=end.year() {
                for md in &e.dates {
                    let full = format!("{y}-{md}");
                    if let Ok(d) = util::parse_date(&full) {
                        let d = util::roll_weekend(d);
                        if d >= start && d <= end {
                            out.push(d);
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn occurrences(conn: &Connection, start: &str, end: &str) -> Result<Value> {
    let (s, e) = (util::parse_date(start)?, util::parse_date(end)?);
    let today = util::today();
    let mut out = Vec::new();
    let ents: std::collections::HashMap<i64, (String, String)> = conn
        .prepare("SELECT id, short_name, color FROM entities")?
        .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
        .collect::<rusqlite::Result<_>>()?;
    for ev in load(conn)? {
        for d in expand(&ev, s, e) {
            let occ = util::fmt_date(d);
            let done: Option<String> = conn
                .query_row("SELECT done_at FROM calendar_done WHERE event_id=? AND occurrence=?", params![ev.id, occ], |r| r.get(0))
                .ok();
            let ent = ev.entity_id.and_then(|id| ents.get(&id));
            out.push(json!({
                "event_id": ev.id, "date": occ, "title": ev.title, "note": ev.note, "entity_id": ev.entity_id,
                "entity_short": ent.map(|e| e.0.clone()), "entity_color": ent.map(|e| e.1.clone()),
                "done": done.is_some(), "done_at": done, "overdue": done.is_none() && d < today, "days_away": (d - today).num_days(),
                "rule": ev.rule, "kind": "event",
            }));
        }
    }
    for mut b in crate::recurring::calendar_items(conn, s, e)? {
        if b["kind"] == "paid" {
            b["days_away"] = json!((util::parse_date(b["date"].as_str().unwrap_or(""))? - today).num_days());
        }
        out.push(b);
    }
    out.sort_by(|a, b| a["date"].as_str().cmp(&b["date"].as_str()));
    Ok(Value::Array(out))
}

pub fn upcoming(conn: &Connection, days: i64) -> Result<Value> {
    let today = util::today();
    let items = occurrences(conn, &util::fmt_date(today - Duration::days(45)), &util::fmt_date(today + Duration::days(days)))?;
    let filtered: Vec<Value> = items.as_array().unwrap().iter().filter(|o| !o["done"].as_bool().unwrap() && (o["days_away"].as_i64().unwrap() >= 0 || o["overdue"].as_bool().unwrap())).cloned().collect();
    Ok(Value::Array(filtered))
}

pub fn list_events(conn: &Connection) -> Result<Value> {
    let rows: Vec<Value> = load(conn)?
        .into_iter()
        .map(|e| json!({"id": e.id, "title": e.title, "note": e.note, "entity_id": e.entity_id, "rule": e.rule, "date": e.date, "dates": e.dates, "day": e.day, "remind_days": e.remind_days}))
        .collect();
    Ok(Value::Array(rows))
}

/// { id?, title, note?, entity_id?, rule: once|monthly|yearly, date?, dates?:["MM-DD"], day?, remind_days? }
pub fn save_event(conn: &Connection, args: &Value) -> Result<Value> {
    let title = args.req_str("title")?;
    let rule = args.req_str("rule")?;
    match rule.as_str() {
        "once" => {
            util::parse_date(&args.req_str("date")?)?;
        }
        "monthly" => {
            let d = args.req_i64("day")?;
            if !(1..=28).contains(&d) {
                bail!("Day must be 1–28");
            }
        }
        "yearly" => {
            let ds = args.get("dates").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            if ds.is_empty() {
                bail!("Add at least one date");
            }
            for d in ds {
                util::parse_date(&format!("2024-{}", d.as_str().unwrap_or("")))?;
            }
        }
        _ => bail!("Unknown repeat rule"),
    }
    let dates = args.get("dates").map(|v| v.to_string());
    let remind = args.opt_i64("remind_days").unwrap_or(7);
    if let Some(id) = args.opt_i64("id") {
        conn.execute(
            "UPDATE calendar_events SET title=?, note=?, entity_id=?, rule=?, date=?, dates=?, day=?, remind_days=? WHERE id=?",
            params![title, args.opt_str("note"), args.opt_i64("entity_id"), rule, args.opt_str("date"), dates, args.opt_i64("day"), remind, id],
        )?;
    } else {
        conn.execute(
            "INSERT INTO calendar_events(title,note,entity_id,rule,date,dates,day,remind_days) VALUES(?,?,?,?,?,?,?,?)",
            params![title, args.opt_str("note"), args.opt_i64("entity_id"), rule, args.opt_str("date"), dates, args.opt_i64("day"), remind],
        )?;
    }
    list_events(conn)
}

pub fn delete_event(conn: &Connection, id: i64) -> Result<Value> {
    conn.execute("UPDATE calendar_events SET active=0 WHERE id=?", [id])?;
    list_events(conn)
}

pub fn set_done(conn: &Connection, event_id: i64, occurrence: &str, done: bool) -> Result<Value> {
    if done {
        conn.execute(
            "INSERT OR REPLACE INTO calendar_done(event_id,occurrence,done_at) VALUES(?,?,?)",
            params![event_id, occurrence, util::now_str()],
        )?;
    } else {
        conn.execute("DELETE FROM calendar_done WHERE event_id=? AND occurrence=?", params![event_id, occurrence])?;
    }
    Ok(json!({"ok": true}))
}

/// Reminders that should fire now; each fires once.
pub fn due_reminders(conn: &Connection) -> Result<Vec<(String, String)>> {
    let today = util::today();
    let mut out = Vec::new();
    for ev in load(conn)? {
        for d in expand(&ev, today, today + Duration::days(ev.remind_days.max(0))) {
            let occ = util::fmt_date(d);
            let done: bool = conn.query_row("SELECT COUNT(*) FROM calendar_done WHERE event_id=? AND occurrence=?", params![ev.id, occ], |r| r.get::<_, i64>(0))? > 0;
            if done {
                continue;
            }
            let kind = if d == today { "due" } else { "reminder" };
            let fresh = conn.execute("INSERT OR IGNORE INTO calendar_notified(event_id,occurrence,kind) VALUES(?,?,?)", params![ev.id, occ, kind])?;
            if fresh == 1 {
                let when = if d == today { "today".to_string() } else { format!("in {} days ({})", (d - today).num_days(), d.format("%b %-d")) };
                out.push((ev.title.clone(), format!("Due {when}")));
            }
        }
    }
    Ok(out)
}
