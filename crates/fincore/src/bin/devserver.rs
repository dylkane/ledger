//! Serves the same API as the Tauri app over HTTP so the UI can run in a
//! regular browser (Playwright, quick iteration). Binds to localhost only.
use fincore::{api, Core};
use serde_json::{json, Value};
use std::sync::Arc;

fn main() -> anyhow::Result<()> {
    let data_dir = std::env::args().nth(1).or_else(|| std::env::var("LEDGER_DATA_DIR").ok()).expect("usage: devserver <data_dir>");
    let port = std::env::var("LEDGER_DEV_PORT").unwrap_or_else(|_| "4317".into());
    let core = Arc::new(Core::open(std::path::Path::new(&data_dir))?);
    let server = tiny_http::Server::http(format!("127.0.0.1:{port}")).map_err(|e| anyhow::anyhow!("{e}"))?;
    eprintln!("ledger devserver on http://127.0.0.1:{port} (data: {data_dir})");
    for mut req in server.incoming_requests() {
        let core = core.clone();
        std::thread::spawn(move || {
            let url = req.url().to_string();
            let Some(cmd) = url.strip_prefix("/api/").map(|s| s.split('?').next().unwrap_or("").to_string()) else {
                let _ = req.respond(tiny_http::Response::from_string("not found").with_status_code(404));
                return;
            };
            let mut body = String::new();
            let _ = req.as_reader().read_to_string(&mut body);
            let args: Value = if body.trim().is_empty() { json!({}) } else { serde_json::from_str(&body).unwrap_or(json!({})) };
            let started = std::time::Instant::now();
            let out = match api::dispatch(&core, &cmd, args) {
                Ok(v) => json!({"ok": true, "data": v}),
                Err(e) => json!({"ok": false, "error": e.to_string()}),
            };
            eprintln!("{cmd} {}ms{}", started.elapsed().as_millis(), if out["ok"] == false { format!(" ERROR {}", out["error"]) } else { String::new() });
            let header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
            let _ = req.respond(tiny_http::Response::from_string(out.to_string()).with_header(header));
        });
    }
    Ok(())
}
