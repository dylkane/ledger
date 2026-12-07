use crate::util::{self, ArgExt};
use crate::Core;
use anyhow::{bail, Result};
use rusqlite::{params, Connection};
use serde_json::{json, Value};

pub fn list(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT id, title, filename, path, mime, year, kind, size, include_default, added_at, length(COALESCE(text,'')) FROM documents ORDER BY year DESC, added_at DESC")?;
    let rows: Vec<Value> = stmt
        .query_map([], |r| {
            Ok(json!({"id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "filename": r.get::<_, String>(2)?, "path": r.get::<_, String>(3)?,
                      "mime": r.get::<_, Option<String>>(4)?, "year": r.get::<_, Option<i64>>(5)?, "kind": r.get::<_, Option<String>>(6)?,
                      "size": r.get::<_, i64>(7)?, "include": r.get::<_, i64>(8)? != 0, "added_at": r.get::<_, String>(9)?, "text_chars": r.get::<_, i64>(10)?}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Value::Array(rows))
}

pub fn extract_text(path: &std::path::Path, bytes: &[u8]) -> String {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let text = match ext.as_str() {
        "pdf" => std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes).unwrap_or_default()).unwrap_or_default(),
        "txt" | "md" | "csv" | "json" | "tsv" => String::from_utf8_lossy(bytes).to_string(),
        _ => String::new(),
    };
    let collapsed: Vec<&str> = text.lines().map(|l| l.trim_end()).filter(|l| !l.trim().is_empty()).collect();
    collapsed.join("\n")
}

/// { filename, data_base64, title?, year?, kind? }
pub fn add(core: &Core, conn: &Connection, args: &Value) -> Result<Value> {
    use base64::Engine;
    let filename = args.req_str("filename")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(args.req_str("data_base64")?)?;
    if bytes.len() > 100 * 1024 * 1024 {
        bail!("File is larger than 100 MB");
    }
    let dir = core.files_dir("documents")?;
    let stored = dir.join(format!("{}-{}", uuid::Uuid::new_v4(), crate::invoices::sanitize(&filename)));
    std::fs::write(&stored, &bytes)?;
    let text = extract_text(&stored, &bytes);
    let year = args.opt_i64("year").or_else(|| guess_year(&filename));
    let title = args.opt_str("title").filter(|s| !s.is_empty()).unwrap_or_else(|| filename.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or(filename.clone()));
    conn.execute(
        "INSERT INTO documents(title,filename,path,mime,year,kind,text,size,added_at) VALUES(?,?,?,?,?,?,?,?,?)",
        params![title, filename, stored.to_string_lossy(), args.opt_str("mime"), year, args.opt_str("kind"), text, bytes.len() as i64, util::now_str()],
    )?;
    Ok(json!({"id": conn.last_insert_rowid(), "text_chars": text.len()}))
}

fn guess_year(name: &str) -> Option<i64> {
    let chars: Vec<char> = name.chars().collect();
    for w in chars.windows(4) {
        let s: String = w.iter().collect();
        if let Ok(y) = s.parse::<i64>() {
            if (2000..=2100).contains(&y) {
                return Some(y);
            }
        }
    }
    None
}

pub fn update(conn: &Connection, args: &Value) -> Result<Value> {
    let id = args.req_i64("id")?;
    if let Some(t) = args.opt_str("title") {
        conn.execute("UPDATE documents SET title=? WHERE id=?", params![t, id])?;
    }
    if args.get("year").is_some() {
        conn.execute("UPDATE documents SET year=? WHERE id=?", params![args.opt_i64("year"), id])?;
    }
    if let Some(k) = args.opt_str("kind") {
        conn.execute("UPDATE documents SET kind=? WHERE id=?", params![k, id])?;
    }
    if let Some(b) = args.opt_bool("include") {
        conn.execute("UPDATE documents SET include_default=? WHERE id=?", params![b as i64, id])?;
    }
    list(conn)
}

pub fn delete(conn: &Connection, id: i64) -> Result<Value> {
    let path: Option<String> = conn.query_row("SELECT path FROM documents WHERE id=?", [id], |r| r.get(0)).ok();
    conn.execute("DELETE FROM documents WHERE id=?", [id])?;
    if let Some(p) = path {
        let _ = std::fs::remove_file(p);
    }
    list(conn)
}
