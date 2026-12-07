use crate::accounts;
use crate::ledger::Split;
use crate::util::{self, ArgExt};
use crate::Core;
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

// ---------- clients ----------

pub fn list_clients(conn: &Connection, entity_id: Option<i64>) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT c.*,
           (SELECT COUNT(*) FROM journal_lines l WHERE l.client_id=c.id AND l.billable=1 AND l.billed_elsewhere IS NULL
              AND NOT EXISTS (SELECT 1 FROM invoice_lines il WHERE il.source_line_id=l.id)) AS unbilled_count,
           (SELECT COALESCE(SUM(l.amount),0) FROM journal_lines l WHERE l.client_id=c.id AND l.billable=1 AND l.billed_elsewhere IS NULL
              AND NOT EXISTS (SELECT 1 FROM invoice_lines il WHERE il.source_line_id=l.id)) AS unbilled_total
         FROM clients c WHERE (?1 IS NULL OR c.entity_id=?1) ORDER BY c.active DESC, c.name",
    )?;
    let rows: Vec<Value> = stmt
        .query_map([entity_id], |r| {
            Ok(json!({
                "id": r.get::<_, i64>("id")?, "entity_id": r.get::<_, i64>("entity_id")?, "name": r.get::<_, String>("name")?,
                "contact_name": r.get::<_, Option<String>>("contact_name")?, "email": r.get::<_, Option<String>>("email")?,
                "address": r.get::<_, Option<String>>("address")?, "terms_days": r.get::<_, i64>("terms_days")?,
                "note": r.get::<_, Option<String>>("note")?, "active": r.get::<_, i64>("active")? != 0,
                "unbilled_count": r.get::<_, i64>("unbilled_count")?, "unbilled_total": r.get::<_, i64>("unbilled_total")?,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}

pub fn save_client(conn: &Connection, args: &Value) -> Result<Value> {
    let name = args.req_str("name")?.trim().to_string();
    if name.is_empty() {
        bail!("Client name is required");
    }
    let terms = args.opt_i64("terms_days").unwrap_or(15);
    let entity_for_check = match args.opt_i64("id") {
        Some(id) => conn.query_row("SELECT entity_id FROM clients WHERE id=?", [id], |r| r.get(0))?,
        None => args.req_i64("entity_id")?,
    };
    let dup: Option<i64> = conn
        .query_row(
            "SELECT id FROM clients WHERE entity_id=? AND lower(name)=lower(?) AND id IS NOT ?",
            params![entity_for_check, name, args.opt_i64("id")],
            |r| r.get(0),
        )
        .optional()?;
    if dup.is_some() {
        bail!("A client named {name} already exists for this business");
    }
    let id = if let Some(id) = args.opt_i64("id") {
        conn.execute(
            "UPDATE clients SET name=?, contact_name=?, email=?, address=?, terms_days=?, note=?, active=COALESCE(?,active) WHERE id=?",
            params![name, args.opt_str("contact_name"), args.opt_str("email"), args.opt_str("address"), terms, args.opt_str("note"), args.opt_bool("active").map(|b| b as i64), id],
        )?;
        id
    } else {
        conn.execute(
            "INSERT INTO clients(entity_id,name,contact_name,email,address,terms_days,note) VALUES(?,?,?,?,?,?,?)",
            params![args.req_i64("entity_id")?, name, args.opt_str("contact_name"), args.opt_str("email"), args.opt_str("address"), terms, args.opt_str("note")],
        )?;
        conn.last_insert_rowid()
    };
    let all = list_clients(conn, None)?;
    Ok(all.as_array().unwrap().iter().find(|c| c["id"] == json!(id)).cloned().unwrap_or(Value::Null))
}

// ---------- invoices ----------

fn billable_lines(conn: &Connection, client_id: i64, elsewhere: bool) -> Result<Value> {
    let mut stmt = conn.prepare(&format!(
        "SELECT l.id, e.date, COALESCE(l.memo, e.memo) AS memo, a.name AS account_name, l.amount, t.name AS bank_name, l.billed_elsewhere
         FROM journal_lines l JOIN journal_entries e ON e.id=l.entry_id JOIN ledger_accounts a ON a.id=l.account_id
         LEFT JOIN bank_txns t ON t.id=e.bank_txn_id
         WHERE l.client_id=? AND l.billable=1 AND l.billed_elsewhere IS {} NULL
           AND NOT EXISTS (SELECT 1 FROM invoice_lines il WHERE il.source_line_id=l.id)
         ORDER BY e.date, l.id",
        if elsewhere { "NOT" } else { "" }
    ))?;
    let rows: Vec<Value> = stmt
        .query_map([client_id], |r| {
            Ok(json!({"line_id": r.get::<_, i64>(0)?, "date": r.get::<_, String>(1)?, "memo": r.get::<_, Option<String>>(2)?,
                      "account_name": r.get::<_, String>(3)?, "amount": r.get::<_, i64>(4)?, "bank_name": r.get::<_, Option<String>>(5)?,
                      "billed_elsewhere": r.get::<_, Option<String>>(6)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}

pub fn unbilled(conn: &Connection, client_id: i64) -> Result<Value> {
    billable_lines(conn, client_id, false)
}

/// Pass-through costs marked as already billed on an invoice outside Ledger.
pub fn billed_elsewhere(conn: &Connection, client_id: i64) -> Result<Value> {
    billable_lines(conn, client_id, true)
}

/// { line_ids, note } marks unbilled pass-through costs as billed outside Ledger
/// (e.g. on a QuickBooks invoice); { line_ids, note: null } puts them back on the unbilled list.
pub fn set_billed_elsewhere(conn: &mut Connection, args: &Value) -> Result<Value> {
    let ids: Vec<i64> = args.get("line_ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_i64()).collect()).unwrap_or_default();
    if ids.is_empty() {
        bail!("Pick at least one cost");
    }
    let note = match args.get("note") {
        Some(Value::Null) | None => None,
        Some(_) => {
            let n = args.req_str("note")?.trim().to_string();
            if n.is_empty() {
                bail!("Say where these were billed (for example \"QuickBooks\")");
            }
            Some(n)
        }
    };
    let tx = conn.transaction()?;
    for id in &ids {
        let (billable, invoiced): (i64, Option<String>) = tx
            .query_row(
                "SELECT l.billable, (SELECT i.number FROM invoice_lines il JOIN invoices i ON i.id=il.invoice_id WHERE il.source_line_id=l.id)
                 FROM journal_lines l WHERE l.id=?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| anyhow!("Pass-through cost {id} no longer exists"))?;
        if billable == 0 {
            bail!("That cost isn't marked billable");
        }
        if let Some(n) = invoiced {
            bail!("That cost is on invoice {n}. Remove it from the invoice first.");
        }
        tx.execute("UPDATE journal_lines SET billed_elsewhere=? WHERE id=?", params![note, id])?;
    }
    tx.commit()?;
    Ok(json!({"ok": true, "count": ids.len()}))
}

pub fn list_invoices(conn: &Connection, entity_id: Option<i64>) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT i.id, i.entity_id, i.client_id, c.name, i.number, i.issue_date, i.due_date, i.status, i.sent_at, i.paid_at, i.pdf_path,
           (SELECT COALESCE(SUM(amount),0) FROM invoice_lines WHERE invoice_id=i.id) AS total, e.short_name, e.color
         FROM invoices i JOIN clients c ON c.id=i.client_id JOIN entities e ON e.id=i.entity_id
         WHERE (?1 IS NULL OR i.entity_id=?1) ORDER BY i.issue_date DESC, i.id DESC",
    )?;
    let today = util::today_str();
    let rows: Vec<Value> = stmt
        .query_map([entity_id], |r| {
            let status: String = r.get(7)?;
            let due: String = r.get(6)?;
            let overdue = status == "sent" && due < today;
            Ok(json!({"id": r.get::<_, i64>(0)?, "entity_id": r.get::<_, i64>(1)?, "client_id": r.get::<_, i64>(2)?, "client_name": r.get::<_, String>(3)?,
                      "number": r.get::<_, String>(4)?, "issue_date": r.get::<_, String>(5)?, "due_date": due, "status": status, "overdue": overdue,
                      "sent_at": r.get::<_, Option<String>>(8)?, "paid_at": r.get::<_, Option<String>>(9)?, "pdf_path": r.get::<_, Option<String>>(10)?,
                      "total": r.get::<_, i64>(11)?, "entity_short": r.get::<_, String>(12)?, "entity_color": r.get::<_, String>(13)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}

pub fn get_invoice(conn: &Connection, id: i64) -> Result<Value> {
    let mut inv = conn
        .query_row(
            "SELECT i.*, c.name AS client_name, c.email AS client_email, c.address AS client_address, c.contact_name AS client_contact
             FROM invoices i JOIN clients c ON c.id=i.client_id WHERE i.id=?",
            [id],
            |r| {
                Ok(json!({
                    "id": r.get::<_, i64>("id")?, "entity_id": r.get::<_, i64>("entity_id")?, "client_id": r.get::<_, i64>("client_id")?,
                    "number": r.get::<_, String>("number")?, "issue_date": r.get::<_, String>("issue_date")?, "due_date": r.get::<_, String>("due_date")?,
                    "status": r.get::<_, String>("status")?, "memo": r.get::<_, Option<String>>("memo")?, "sent_at": r.get::<_, Option<String>>("sent_at")?,
                    "paid_at": r.get::<_, Option<String>>("paid_at")?, "pdf_path": r.get::<_, Option<String>>("pdf_path")?,
                    "client_name": r.get::<_, String>("client_name")?, "client_email": r.get::<_, Option<String>>("client_email")?,
                    "client_address": r.get::<_, Option<String>>("client_address")?, "client_contact": r.get::<_, Option<String>>("client_contact")?,
                }))
            },
        )
        .optional()?
        .ok_or_else(|| anyhow!("Invoice {id} not found"))?;
    let mut stmt = conn.prepare("SELECT * FROM invoice_lines WHERE invoice_id=? ORDER BY kind DESC, sort, id")?;
    let lines: Vec<Value> = stmt
        .query_map([id], |r| {
            Ok(json!({
                "id": r.get::<_, i64>("id")?, "kind": r.get::<_, String>("kind")?, "description": r.get::<_, String>("description")?,
                "date": r.get::<_, Option<String>>("date")?, "quantity": r.get::<_, f64>("quantity")?, "unit_price": r.get::<_, i64>("unit_price")?,
                "markup_pct": r.get::<_, f64>("markup_pct")?, "amount": r.get::<_, i64>("amount")?, "source_line_id": r.get::<_, Option<i64>>("source_line_id")?,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let total: i64 = lines.iter().map(|l| l["amount"].as_i64().unwrap_or(0)).sum();
    let services: i64 = lines.iter().filter(|l| l["kind"] == "service").map(|l| l["amount"].as_i64().unwrap_or(0)).sum();
    inv["lines"] = Value::Array(lines);
    inv["total"] = json!(total);
    inv["services_total"] = json!(services);
    inv["passthrough_total"] = json!(total - services);
    let payment: Option<(i64, i64, String)> = conn
        .query_row("SELECT id, bank_txn_id, date FROM journal_entries WHERE invoice_id=? LIMIT 1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    inv["payment"] = payment.map(|(e, t, d)| json!({"entry_id": e, "txn_id": t, "date": d})).unwrap_or(Value::Null);
    let ent = accounts::get_entity(conn, inv["entity_id"].as_i64().unwrap())?;
    inv["entity"] = ent;
    Ok(inv)
}

/// Creates or updates an invoice with its full line list.
/// { id?, entity_id, client_id, issue_date, due_date?, memo?, number?,
///   lines:[{kind:'service', description, quantity, unit_price} | {kind:'passthrough', source_line_id, description?, markup_pct?}] }
pub fn save_invoice(conn: &mut Connection, args: &Value) -> Result<Value> {
    let entity_id = args.req_i64("entity_id")?;
    let client_id = args.req_i64("client_id")?;
    let (client_entity, terms): (i64, i64) = conn
        .query_row("SELECT entity_id, terms_days FROM clients WHERE id=?", [client_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .ok_or_else(|| anyhow!("Pick a client"))?;
    if client_entity != entity_id {
        bail!("That client belongs to a different business");
    }
    let issue = args.opt_str("issue_date").unwrap_or_else(util::today_str);
    let issue_d = util::parse_date(&issue)?;
    let due = match args.opt_str("due_date").filter(|s| !s.is_empty()) {
        Some(d) => {
            util::parse_date(&d)?;
            d
        }
        None => util::fmt_date(issue_d + chrono::Duration::days(terms)),
    };
    let lines = args.get("lines").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let tx = conn.transaction()?;
    let id = if let Some(id) = args.opt_i64("id") {
        let status: String = tx.query_row("SELECT status FROM invoices WHERE id=?", [id], |r| r.get(0))?;
        if status == "paid" || status == "void" {
            bail!("A {status} invoice can't be edited");
        }
        if let Some(n) = args.opt_str("number").filter(|s| !s.is_empty()) {
            tx.execute("UPDATE invoices SET number=? WHERE id=?", params![n, id])
                .map_err(|_| anyhow!("Invoice number {n} is already used"))?;
        }
        tx.execute(
            "UPDATE invoices SET client_id=?, issue_date=?, due_date=?, memo=? WHERE id=?",
            params![client_id, issue, due, args.opt_str("memo"), id],
        )?;
        tx.execute("DELETE FROM invoice_lines WHERE invoice_id=?", [id])?;
        id
    } else {
        let (prefix, next): (String, i64) =
            tx.query_row("SELECT invoice_prefix, next_invoice_number FROM entities WHERE id=?", [entity_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let number = args.opt_str("number").filter(|s| !s.is_empty()).unwrap_or_else(|| format!("{prefix}{next}"));
        tx.execute(
            "INSERT INTO invoices(entity_id,client_id,number,issue_date,due_date,status,memo,created_at) VALUES(?,?,?,?,?,'draft',?,?)",
            params![entity_id, client_id, number, issue, due, args.opt_str("memo"), util::now_str()],
        )
        .map_err(|_| anyhow!("Invoice number {number} is already used"))?;
        tx.execute("UPDATE entities SET next_invoice_number=next_invoice_number+1 WHERE id=?", [entity_id])?;
        tx.last_insert_rowid()
    };
    for (i, l) in lines.iter().enumerate() {
        let kind = l.opt_str("kind").unwrap_or_else(|| "service".into());
        if kind == "passthrough" {
            let src = l.req_i64("source_line_id")?;
            let (amt, lclient, billable, date, memo, elsewhere): (i64, Option<i64>, i64, String, Option<String>, Option<String>) = tx
                .query_row(
                    "SELECT l.amount, l.client_id, l.billable, e.date, COALESCE(l.memo, e.memo), l.billed_elsewhere FROM journal_lines l JOIN journal_entries e ON e.id=l.entry_id WHERE l.id=?",
                    [src],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .optional()?
                .ok_or_else(|| anyhow!("Pass-through cost {src} no longer exists"))?;
            if billable == 0 || lclient != Some(client_id) {
                bail!("That cost isn't marked billable to this client");
            }
            if let Some(n) = elsewhere {
                bail!("The {} cost on {date} was already billed ({n}). Undo that first to put it on this invoice.", crate::ledger::fmt_cents(amt));
            }
            let markup = l.get("markup_pct").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let amount = (amt as f64 * (1.0 + markup / 100.0)).round() as i64;
            let desc = l.opt_str("description").filter(|s| !s.trim().is_empty()).unwrap_or_else(|| memo.unwrap_or_else(|| "Pass-through cost".into()));
            tx.execute(
                "INSERT INTO invoice_lines(invoice_id,kind,description,date,quantity,unit_price,markup_pct,amount,source_line_id,sort) VALUES(?,?,?,?,1,?,?,?,?,?)",
                params![id, "passthrough", desc, date, amt, markup, amount, src, i as i64],
            )
            .map_err(|_| anyhow!("That pass-through cost is already on another invoice"))?;
        } else {
            let desc = l.req_str("description")?;
            if desc.trim().is_empty() {
                bail!("Each line needs a description");
            }
            let qty = l.get("quantity").and_then(|v| v.as_f64()).unwrap_or(1.0);
            let unit = l.req_i64("unit_price")?;
            let amount = (qty * unit as f64).round() as i64;
            tx.execute(
                "INSERT INTO invoice_lines(invoice_id,kind,description,date,quantity,unit_price,amount,sort) VALUES(?,?,?,?,?,?,?,?)",
                params![id, "service", desc, l.opt_str("date"), qty, unit, amount, i as i64],
            )?;
        }
    }
    tx.commit()?;
    get_invoice(conn, id)
}

pub fn set_status(conn: &Connection, id: i64, status: &str, date: Option<String>) -> Result<Value> {
    let cur: String = conn.query_row("SELECT status FROM invoices WHERE id=?", [id], |r| r.get(0))?;
    let has_payment: bool = conn
        .query_row("SELECT 1 FROM journal_entries WHERE invoice_id=?", [id], |r| r.get::<_, i64>(0))
        .optional()?
        .is_some();
    match status {
        "sent" => {
            if cur == "void" {
                bail!("This invoice is void");
            }
            if has_payment {
                bail!("This invoice has a matched payment. Unlabel the deposit first.");
            }
            let lines: i64 = conn.query_row("SELECT COUNT(*) FROM invoice_lines WHERE invoice_id=?", [id], |r| r.get(0))?;
            if lines == 0 {
                bail!("Add at least one line before sending");
            }
            conn.execute(
                "UPDATE invoices SET status='sent', sent_at=COALESCE(sent_at, ?), paid_at=NULL WHERE id=?",
                params![date.unwrap_or_else(util::today_str), id],
            )?;
        }
        "paid" => {
            if cur == "void" {
                bail!("This invoice is void");
            }
            conn.execute(
                "UPDATE invoices SET status='paid', paid_at=?, sent_at=COALESCE(sent_at, ?) WHERE id=?",
                params![date.clone().unwrap_or_else(util::today_str), date.unwrap_or_else(util::today_str), id],
            )?;
        }
        "void" => {
            if has_payment {
                bail!("This invoice has a matched payment. Unlabel the deposit first.");
            }
            conn.execute("UPDATE invoice_lines SET source_line_id=NULL WHERE invoice_id=?", [id])?;
            conn.execute("UPDATE invoices SET status='void' WHERE id=?", [id])?;
        }
        "draft" => {
            if has_payment {
                bail!("This invoice has a matched payment. Unlabel the deposit first.");
            }
            conn.execute("UPDATE invoices SET status='draft', sent_at=NULL, paid_at=NULL WHERE id=?", [id])?;
        }
        _ => bail!("Unknown status {status}"),
    }
    get_invoice(conn, id)
}

pub fn delete_invoice(conn: &Connection, id: i64) -> Result<Value> {
    let status: String = conn.query_row("SELECT status FROM invoices WHERE id=?", [id], |r| r.get(0))?;
    if status != "draft" && status != "void" {
        bail!("Only draft or void invoices can be deleted. Void it first.");
    }
    conn.execute("DELETE FROM invoices WHERE id=?", [id])?;
    Ok(json!({"ok": true}))
}

pub fn reopen_after_payment_removed(conn: &Connection, inv: i64) -> Result<()> {
    conn.execute(
        "UPDATE invoices SET status=CASE WHEN sent_at IS NULL THEN 'draft' ELSE 'sent' END, paid_at=NULL WHERE id=? AND status='paid'",
        [inv],
    )?;
    Ok(())
}

/// Income splits for a deposit that pays an invoice (cash basis: income is
/// recognized when the money arrives).
pub fn payment_splits(conn: &Connection, entity_id: i64, inv: i64, txn_amount: i64) -> Result<Vec<Split>> {
    let v = get_invoice(conn, inv)?;
    if v["entity_id"].as_i64() != Some(entity_id) {
        bail!("That invoice belongs to a different business");
    }
    if v["status"] == "void" {
        bail!("That invoice is void");
    }
    let total = v["total"].as_i64().unwrap_or(0);
    if txn_amount >= 0 {
        bail!("Invoice payments must be deposits");
    }
    if -txn_amount != total {
        bail!(
            "This deposit is {} but invoice {} totals {}. Label it as Income with splits instead, then mark the invoice paid.",
            crate::ledger::fmt_cents(-txn_amount),
            v["number"].as_str().unwrap_or(""),
            crate::ledger::fmt_cents(total)
        );
    }
    let services = v["services_total"].as_i64().unwrap_or(0);
    let pass = v["passthrough_total"].as_i64().unwrap_or(0);
    let client = v["client_id"].as_i64();
    let number = v["number"].as_str().unwrap_or("").to_string();
    let mut out = Vec::new();
    if services != 0 {
        out.push(Split { account_id: accounts::account_by_role(conn, entity_id, "services_income")?, amount: -services, memo: Some(format!("Invoice {number}")), client_id: client, billable: false });
    }
    if pass != 0 {
        out.push(Split { account_id: accounts::account_by_role(conn, entity_id, "billable_income")?, amount: -pass, memo: Some(format!("Invoice {number} pass-through")), client_id: client, billable: false });
    }
    Ok(out)
}

pub fn open_invoices_for_amount(conn: &Connection, entity_id: i64, amount: i64) -> Result<Value> {
    let all = list_invoices(conn, Some(entity_id))?;
    let rows: Vec<Value> = all
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["status"] == "sent" || i["status"] == "draft")
        .map(|i| {
            let mut i = i.clone();
            i["exact"] = json!(i["total"].as_i64() == Some(-amount));
            i
        })
        .collect();
    Ok(Value::Array(rows))
}

pub fn save_pdf(core: &Core, conn: &Connection, id: i64, b64: &str) -> Result<Value> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64)?;
    if !bytes.starts_with(b"%PDF") {
        bail!("Not a PDF");
    }
    let inv = get_invoice(conn, id)?;
    let ent = inv["entity"]["short_name"].as_str().unwrap_or("Business");
    let dir = core.export_dir()?.join("Invoices").join(sanitize(ent));
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(format!("Invoice {} - {}.pdf", sanitize(inv["number"].as_str().unwrap_or("")), sanitize(inv["client_name"].as_str().unwrap_or(""))));
    std::fs::write(&file, bytes)?;
    let path = file.to_string_lossy().to_string();
    conn.execute("UPDATE invoices SET pdf_path=? WHERE id=?", params![path, id])?;
    Ok(json!({"path": path}))
}

pub fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() || " -_.&()".contains(c) { c } else { '-' }).collect::<String>().trim().to_string()
}

/// Opens a Mail.app draft with the PDF attached.
pub fn email_draft(conn: &Connection, id: i64) -> Result<Value> {
    let inv = get_invoice(conn, id)?;
    let path = inv["pdf_path"].as_str().filter(|p| std::path::Path::new(p).exists()).ok_or_else(|| anyhow!("Save the PDF first"))?;
    let to = inv["client_email"].as_str().unwrap_or("");
    let ent = &inv["entity"];
    let subject = format!("Invoice {} from {}", inv["number"].as_str().unwrap_or(""), ent["name"].as_str().unwrap_or(""));
    let body = format!(
        "Hi,\n\nAttached is invoice {} for {} due {}.\n\n{}\n\nThank you!",
        inv["number"].as_str().unwrap_or(""),
        crate::ledger::fmt_cents(inv["total"].as_i64().unwrap_or(0)),
        inv["due_date"].as_str().unwrap_or(""),
        ent["payment_instructions"].as_str().unwrap_or("")
    );
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!(
        r#"tell application "Mail"
  set m to make new outgoing message with properties {{subject:"{}", content:"{}", visible:true}}
  tell m
    if "{}" is not "" then make new to recipient at end of to recipients with properties {{address:"{}"}}
    make new attachment with properties {{file name:(POSIX file "{}")}} at after the last paragraph of content
  end tell
  activate
end tell"#,
        esc(&subject),
        esc(&body),
        esc(to),
        esc(to),
        esc(path)
    );
    let out = std::process::Command::new("osascript").arg("-e").arg(script).output()?;
    if !out.status.success() {
        bail!("Mail couldn't open a draft: {}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(json!({"ok": true}))
}
