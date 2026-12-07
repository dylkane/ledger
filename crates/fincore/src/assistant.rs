//! Tax and money assistant: Claude with the household profile, selected
//! documents, and read-only tools over the books.
use crate::accounts::{get_secret, get_setting};
use crate::util::{self, ArgExt};
use crate::{inbox, networth, recurring, reports, Core};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::time::Duration;

const MAX_DOC_CHARS: usize = 400_000;

fn tools() -> Value {
    json!([
        {"name": "list_entities", "description": "List the household and businesses with ids, tax type, ownership, and books start date.", "input_schema": {"type": "object", "properties": {}}},
        {"name": "profit_and_loss", "description": "Profit & loss (cash basis) for one entity over a date range. Amounts in cents.",
         "input_schema": {"type": "object", "properties": {"entity_id": {"type": "integer"}, "start": {"type": "string", "description": "YYYY-MM-DD"}, "end": {"type": "string"}}, "required": ["entity_id", "start", "end"]}},
        {"name": "balance_sheet", "description": "Balance sheet for one entity as of a date. Amounts in cents.",
         "input_schema": {"type": "object", "properties": {"entity_id": {"type": "integer"}, "as_of": {"type": "string"}}, "required": ["entity_id", "as_of"]}},
        {"name": "spending_by_category", "description": "Spending by category (and income) for a date range, optionally limited to entity ids. Amounts in cents.",
         "input_schema": {"type": "object", "properties": {"start": {"type": "string"}, "end": {"type": "string"}, "entity_ids": {"type": "array", "items": {"type": "integer"}}}, "required": ["start", "end"]}},
        {"name": "search_transactions", "description": "Search bank/card transactions. amount is in cents, positive = money out. Returns up to 100 rows.",
         "input_schema": {"type": "object", "properties": {"search": {"type": "string"}, "start": {"type": "string"}, "end": {"type": "string"}, "entity_id": {"type": "integer"}, "view": {"type": "string", "enum": ["all", "inbox", "labeled"]}}}},
        {"name": "net_worth", "description": "Current net worth with every account and manual asset. Amounts in cents.", "input_schema": {"type": "object", "properties": {}}},
        {"name": "recurring_expenses", "description": "Tracked recurring expenses/transfers with frequency, amount, and next due date. Amounts in cents.", "input_schema": {"type": "object", "properties": {}}},
        {"name": "tax_summary", "description": "Household tax-relevant totals and each business's net income for a year. Amounts in cents.",
         "input_schema": {"type": "object", "properties": {"year": {"type": "integer"}}, "required": ["year"]}},
        {"name": "monthly_trend", "description": "Income vs spending per month for the last N months. Amounts in cents.",
         "input_schema": {"type": "object", "properties": {"months": {"type": "integer"}, "entity_id": {"type": "integer"}}}}
    ])
}

fn run_tool(conn: &Connection, name: &str, input: &Value) -> Result<Value> {
    Ok(match name {
        "list_entities" => crate::accounts::list_entities(conn)?,
        "profit_and_loss" => slim_pnl(reports::pnl(conn, input)?),
        "balance_sheet" => reports::balance_sheet(conn, input)?,
        "spending_by_category" => {
            let mut v = reports::spending(conn, input)?;
            v.as_object_mut().map(|o| o.remove("groups"));
            v
        }
        "search_transactions" => {
            let mut a = input.clone();
            a["limit"] = json!(100);
            if a.get("view").is_none() {
                a["view"] = json!("all");
            }
            let v = inbox::list_txns(conn, &a)?;
            let rows: Vec<Value> = v["rows"].as_array().unwrap().iter().map(|r| json!({
                "date": r["date"], "amount": r["amount"], "name": r["merchant_name"].as_str().or(r["name"].as_str()), "account": r["account_name"],
                "entity": r["entity_short"], "status": r["status"], "type": r["kind"], "category": r["categories"], "note": r["note"],
            })).collect();
            json!({"total_matches": v["total"], "rows": rows})
        }
        "net_worth" => {
            let mut v = networth::summary(conn)?;
            v.as_object_mut().map(|o| o.remove("history"));
            v
        }
        "recurring_expenses" => recurring::list(conn)?,
        "tax_summary" => reports::tax_summary(conn, input.req_i64("year")? as i32)?,
        "monthly_trend" => reports::monthly_trend(conn, input)?,
        _ => bail!("Unknown tool {name}"),
    })
}

fn slim_pnl(mut v: Value) -> Value {
    for k in ["income", "cogs", "expenses", "other_income"] {
        if let Some(arr) = v[k].as_array_mut() {
            for r in arr {
                if let Some(o) = r.as_object_mut() {
                    o.remove("months");
                    o.remove("prior");
                }
            }
        }
    }
    v
}

fn system_prompt(conn: &Connection, doc_ids: Option<Vec<i64>>) -> Result<(String, Vec<String>)> {
    let profile = get_setting(conn, "profile")?.as_str().unwrap_or("").to_string();
    let ents = crate::accounts::list_entities(conn)?;
    let mut s = format!(
        "You are a sharp, practical financial and tax assistant for one family. Today is {}.\n\
         Money in tool results is in integer cents; present dollars. Books are cash-basis double-entry. \
         Use the tools to look up real numbers instead of guessing, and say when data is unlabeled or missing. \
         For tax questions, cite the relevant form/line and rule, flag uncertainty, and note when a CPA should confirm. \
         Be concise; use short tables when comparing numbers.\n\n## Family profile\n{}\n\n## Entities in the books\n",
        util::today_str(),
        if profile.trim().is_empty() { "(No profile written yet.)" } else { profile.trim() }
    );
    for e in ents.as_array().unwrap() {
        s.push_str(&format!("- id {}: {} ({}), ownership {}%, books start {}\n", e["id"], e["name"].as_str().unwrap_or(""), e["kind"].as_str().unwrap_or(""), e["ownership_pct"], e["books_start"].as_str().unwrap_or("")));
    }
    let mut used = Vec::new();
    let mut stmt = conn.prepare("SELECT id, title, year, kind, text, include_default FROM documents ORDER BY year DESC, id")?;
    let docs: Vec<(i64, String, Option<i64>, Option<String>, Option<String>, i64)> =
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut budget = MAX_DOC_CHARS;
    let mut doc_text = String::new();
    for (id, title, year, kind, text, inc) in docs {
        let selected = match &doc_ids {
            Some(ids) => ids.contains(&id),
            None => inc != 0,
        };
        let Some(text) = text.filter(|t| !t.trim().is_empty()) else { continue };
        if !selected || budget == 0 {
            continue;
        }
        let take: String = text.chars().take(budget).collect();
        budget = budget.saturating_sub(take.len());
        doc_text.push_str(&format!("\n<document title=\"{}\" year=\"{}\" kind=\"{}\">\n{}\n</document>\n", title, year.map(|y| y.to_string()).unwrap_or_default(), kind.unwrap_or_default(), take));
        used.push(title);
    }
    if !doc_text.is_empty() {
        s.push_str("\n## Documents provided by the family\n");
        s.push_str(&doc_text);
    }
    Ok((s, used))
}

pub fn list_threads(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT id, title, created_at FROM chat_threads ORDER BY id DESC")?;
    let rows: Vec<Value> = stmt
        .query_map([], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "created_at": r.get::<_, String>(2)?})))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}

pub fn get_thread(conn: &Connection, id: i64) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT role, content, created_at FROM chat_messages WHERE thread_id=? ORDER BY id")?;
    let rows: Vec<Value> = stmt
        .query_map([id], |r| {
            let content: String = r.get(1)?;
            Ok(json!({"role": r.get::<_, String>(0)?, "content": serde_json::from_str::<Value>(&content).unwrap_or(json!(content)), "created_at": r.get::<_, String>(2)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let display: Vec<Value> = rows
        .iter()
        .filter_map(|m| {
            let role = m["role"].as_str()?;
            let c = &m["content"];
            let text = match c {
                Value::String(s) => s.clone(),
                Value::Array(blocks) => blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
                _ => String::new(),
            };
            let tools: Vec<String> = match c {
                Value::Array(blocks) => blocks.iter().filter(|b| b["type"] == "tool_use").filter_map(|b| b["name"].as_str().map(String::from)).collect(),
                _ => vec![],
            };
            if text.trim().is_empty() && tools.is_empty() {
                return None;
            }
            Some(json!({"role": role, "text": text, "tools": tools, "created_at": m["created_at"]}))
        })
        .collect();
    Ok(json!({"id": id, "messages": display}))
}

pub fn delete_thread(conn: &Connection, id: i64) -> Result<Value> {
    conn.execute("DELETE FROM chat_threads WHERE id=?", [id])?;
    list_threads(conn)
}

/// { thread_id?, message, doc_ids? } → runs the tool loop and returns the thread.
pub fn ask(core: &Core, args: &Value) -> Result<Value> {
    let conn = core.conn()?;
    let key = get_secret(&conn, "anthropic_api_key")?.filter(|k| !k.is_empty()).ok_or_else(|| anyhow!("Add your Anthropic API key in Settings"))?;
    let model = get_setting(&conn, "ai_model")?.as_str().unwrap_or("claude-opus-5-5").to_string();
    let message = args.req_str("message")?;
    if message.trim().is_empty() {
        bail!("Ask something");
    }
    let thread_id = match args.opt_i64("thread_id") {
        Some(id) => id,
        None => {
            let title: String = message.chars().take(60).collect();
            conn.execute("INSERT INTO chat_threads(title,created_at) VALUES(?,?)", params![title, util::now_str()])?;
            conn.last_insert_rowid()
        }
    };
    let save = |role: &str, content: &Value| -> Result<()> {
        conn.execute("INSERT INTO chat_messages(thread_id,role,content,created_at) VALUES(?,?,?,?)", params![thread_id, role, content.to_string(), util::now_str()])?;
        Ok(())
    };
    save("user", &json!([{"type": "text", "text": message}]))?;
    let mut stmt = conn.prepare("SELECT role, content FROM chat_messages WHERE thread_id=? ORDER BY id")?;
    let mut messages: Vec<Value> = stmt
        .query_map([thread_id], |r| {
            let c: String = r.get(1)?;
            Ok(json!({"role": r.get::<_, String>(0)?, "content": serde_json::from_str::<Value>(&c).unwrap_or(json!(c))}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    drop(stmt);
    let doc_ids: Option<Vec<i64>> = args.get("doc_ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_i64()).collect());
    let (system, used_docs) = system_prompt(&conn, doc_ids)?;
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(300))).build().into();
    let base = std::env::var("LEDGER_ANTHROPIC_BASE").unwrap_or_else(|_| "https://api.anthropic.com".into());
    let mut tool_calls = Vec::new();
    for _round in 0..8 {
        let body = json!({
            "model": model, "max_tokens": 8000,
            "system": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}],
            "tools": tools(), "messages": messages,
        });
        let mut resp = agent
            .post(&format!("{base}/v1/messages"))
            .header("x-api-key", &key)
            .header("anthropic-version", "2023-06-01")
            .header("content-type", "application/json")
            .send_json(&body)
            .map_err(|e| anyhow!("Couldn't reach Anthropic: {e}"))?;
        let status = resp.status().as_u16();
        let v: Value = resp.body_mut().with_config().limit(32 * 1024 * 1024).read_json()?;
        if status >= 400 {
            bail!("Anthropic error: {}", v["error"]["message"].as_str().unwrap_or(&v.to_string()));
        }
        let content = v["content"].clone();
        save("assistant", &content)?;
        messages.push(json!({"role": "assistant", "content": content}));
        if v["stop_reason"] != "tool_use" {
            break;
        }
        let mut results = Vec::new();
        for b in content.as_array().unwrap() {
            if b["type"] != "tool_use" {
                continue;
            }
            let name = b["name"].as_str().unwrap_or("");
            tool_calls.push(name.to_string());
            let out = match run_tool(&conn, name, &b["input"]) {
                Ok(v) => json!({"type": "tool_result", "tool_use_id": b["id"], "content": v.to_string()}),
                Err(e) => json!({"type": "tool_result", "tool_use_id": b["id"], "content": e.to_string(), "is_error": true}),
            };
            results.push(out);
        }
        let user = json!(results);
        save("user", &user)?;
        messages.push(json!({"role": "user", "content": user}));
    }
    let mut t = get_thread(&conn, thread_id)?;
    t["used_documents"] = json!(used_docs);
    t["tool_calls"] = json!(tool_calls);
    Ok(t)
}

pub fn models(conn: &Connection) -> Result<Value> {
    let key = get_secret(conn, "anthropic_api_key")?.filter(|k| !k.is_empty()).ok_or_else(|| anyhow!("Add your Anthropic API key first"))?;
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(30))).build().into();
    let mut resp = agent.get("https://api.anthropic.com/v1/models?limit=50").header("x-api-key", &key).header("anthropic-version", "2023-06-01").call()?;
    let v: Value = resp.body_mut().read_json()?;
    let list: Vec<Value> = v["data"].as_array().cloned().unwrap_or_default().iter().map(|m| json!({"id": m["id"], "name": m["display_name"]})).collect();
    Ok(Value::Array(list))
}
