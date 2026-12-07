use fincore::{accounts, api, calendar, Core};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_notification::NotificationExt;

struct AppState {
    core: Arc<Core>,
    syncing: Arc<AtomicBool>,
}

#[tauri::command]
async fn api(state: tauri::State<'_, AppState>, cmd: String, args: Value) -> Result<Value, String> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || api::dispatch(&core, &cmd, args).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn sync_now(app: AppHandle, state: tauri::State<'_, AppState>) -> Result<Value, String> {
    let core = state.core.clone();
    let flag = state.syncing.clone();
    tauri::async_runtime::spawn_blocking(move || run_sync(&app, &core, &flag)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn set_autostart(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let al = app.autolaunch();
    if enabled { al.enable() } else { al.disable() }.map_err(|e| e.to_string())?;
    al.is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_autostart(app: AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
async fn selftest_sleep(ms: u64) {
    let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(Duration::from_millis(ms.min(10_000)))).await;
}

#[tauri::command]
fn selftest_log(msg: String) {
    eprintln!("[selftest] {msg}");
}

#[tauri::command]
fn selftest_report(app: AppHandle, report: Value) {
    let steps = report["steps"].as_array().cloned().unwrap_or_default();
    let failed = steps.iter().filter(|s| s["ok"] != true).count();
    for s in &steps {
        eprintln!(
            "[selftest] {} {}{}",
            if s["ok"] == true { "PASS" } else { "FAIL" },
            s["name"].as_str().unwrap_or(""),
            if s["ok"] == true { format!(" ({}ms) {}", s["ms"], s["detail"].as_str().unwrap_or("")) } else { format!(" — {}", s["error"].as_str().unwrap_or("")) }
        );
    }
    for e in report["errors"].as_array().cloned().unwrap_or_default() {
        eprintln!("[selftest] JS ERROR {e}");
    }
    eprintln!("[selftest] {} passed, {} failed", steps.len() - failed, failed);
    if std::env::var("LEDGER_SELFTEST_EXIT").is_ok() {
        app.exit(if failed == 0 { 0 } else { 1 });
    }
}

fn run_sync(app: &AppHandle, core: &Core, flag: &AtomicBool) -> Result<Value, String> {
    if flag.swap(true, Ordering::SeqCst) {
        return Err("A sync is already running".into());
    }
    let _ = app.emit("sync-started", ());
    let r = fincore::plaid::sync_all(core).map_err(|e| e.to_string());
    flag.store(false, Ordering::SeqCst);
    notify_pending(app, core);
    let _ = app.emit("synced", r.clone().unwrap_or_else(|e| json!({"error": e})));
    r
}

fn notify_pending(app: &AppHandle, core: &Core) {
    if let Ok(list) = api::take_new_txn_notifications(core) {
        for (title, body) in list {
            let _ = app.notification().builder().title(&title).body(&body).show();
        }
    }
    if let Ok(conn) = core.conn() {
        let enabled = accounts::get_setting(&conn, "notifications_enabled").ok().and_then(|v| v.as_bool()).unwrap_or(true);
        if let Ok(list) = calendar::due_reminders(&conn) {
            if enabled {
                for (title, body) in list {
                    let _ = app.notification().builder().title(&title).body(&body).show();
                }
            }
        }
    }
}

fn background_loop(app: AppHandle, core: Arc<Core>, flag: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(8));
        let mut last_sync: Option<Instant> = None;
        loop {
            let (interval, has_plaid) = match core.conn() {
                Ok(conn) => {
                    let i = accounts::get_setting(&conn, "sync_interval_minutes").ok().and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(60);
                    let p = accounts::get_secret(&conn, "plaid_secret").ok().flatten().is_some();
                    (i.max(5) as u64, p)
                }
                Err(_) => (60, false),
            };
            let due = last_sync.map(|t| t.elapsed() >= Duration::from_secs(interval * 60)).unwrap_or(true);
            if has_plaid && due && interval > 0 {
                let _ = run_sync(&app, &core, &flag);
                last_sync = Some(Instant::now());
            } else {
                notify_pending(&app, &core);
            }
            std::thread::sleep(Duration::from_secs(60));
        }
    });
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--background"])))
        .setup(|app| {
            let dir = std::env::var("LEDGER_DATA_DIR").map(std::path::PathBuf::from).unwrap_or(app.path().app_data_dir()?);
            let core = Arc::new(Core::open(&dir).map_err(|e| e.to_string())?);
            let flag = Arc::new(AtomicBool::new(false));
            app.manage(AppState { core: core.clone(), syncing: flag.clone() });

            let open = MenuItem::with_id(app, "open", "Open Ledger", true, None::<&str>)?;
            let sync = MenuItem::with_id(app, "sync", "Sync now", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Ledger", true, Some("Cmd+Q"))?;
            let menu = Menu::with_items(app, &[&open, &sync, &PredefinedMenuItem::separator(app)?, &quit])?;
            let tray_core = core.clone();
            let tray_flag = flag.clone();
            TrayIconBuilder::with_id("ledger")
                .icon(tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?)
                .icon_as_template(true)
                .tooltip("Ledger")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "open" => show_main(app),
                    "sync" => {
                        let (app, core, flag) = (app.clone(), tray_core.clone(), tray_flag.clone());
                        std::thread::spawn(move || {
                            let _ = run_sync(&app, &core, &flag);
                        });
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, .. } = event {
                        show_main(tray.app_handle());
                    }
                })
                .build(app)?;

            if std::env::args().any(|a| a == "--background") {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            }
            if std::env::var("LEDGER_SELFTEST").is_ok() {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(3));
                    match handle.get_webview_window("main") {
                        Some(w) => {
                            // Hidden windows get their timers throttled by macOS.
                            let _ = w.set_always_on_top(true);
                            let _ = w.set_focus();
                            let r = w.eval(include_str!("selftest.js"));
                            eprintln!("[selftest] injected: {r:?}");
                        }
                        None => eprintln!("[selftest] no main window"),
                    }
                });
            } else {
                background_loop(app.handle().clone(), core, flag);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps Ledger syncing in the menu bar.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![api, sync_now, set_autostart, get_autostart, selftest_sleep, selftest_log, selftest_report])
        .build(tauri::generate_context!())
        .expect("error while building Ledger")
        .run(|app, event| {
            if let RunEvent::Reopen { .. } = event {
                show_main(app);
            }
        });
}
