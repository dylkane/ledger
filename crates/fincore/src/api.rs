//! One entry point for the UI. The Tauri command and the dev HTTP server both
//! call `dispatch(cmd, args)`.
use crate::util::{self, ArgExt};
use crate::*;
use anyhow::{anyhow, Result};
use rusqlite::params;
use serde_json::{json, Value};

pub fn dispatch(core: &Core, cmd: &str, args: Value) -> Result<Value> {
    let a = &args;
    let mut conn = core.conn()?;
    let c = &mut conn;
    Ok(match cmd {
        // app
        "bootstrap" => json!({
            "entities": accounts::list_entities(c)?,
            "settings": accounts::settings_all(c)?,
            "accounts": accounts::list_ledger_accounts(c, None)?,
            "inbox": inbox::inbox_counts(c)?,
            "today": util::today_str(),
            "data_dir": core.data_dir.to_string_lossy(),
            "export_dir": core.export_dir()?.to_string_lossy(),
        }),
        "dashboard" => reports::dashboard(c)?,
        "settings.get" => accounts::settings_all(c)?,
        "settings.set" => {
            let key = a.req_str("key")?;
            if key.starts_with("has_") || key == "plaid_env" {
                return Err(anyhow!("Read-only setting"));
            }
            accounts::set_setting(c, &key, a.get("value").unwrap_or(&Value::Null))?;
            accounts::settings_all(c)?
        }
        "settings.set_anthropic_key" => {
            accounts::set_secret(c, "anthropic_api_key", a.req_str("key")?.trim())?;
            accounts::settings_all(c)?
        }

        // entities & chart
        "entities.list" => accounts::list_entities(c)?,
        "entities.create" => accounts::create_entity(c, a)?,
        "entities.update" => accounts::update_entity(c, a)?,
        "entities.delete" => accounts::delete_entity(c, a.req_i64("id")?)?,
        "ledger_accounts.list" => accounts::list_ledger_accounts(c, a.opt_i64("entity_id"))?,
        "ledger_accounts.save" => accounts::upsert_ledger_account(c, a)?,

        // bank accounts & Plaid
        "bank_accounts.list" => accounts::list_bank_accounts(c)?,
        "bank_accounts.update" => accounts::update_bank_account(c, a)?,
        "bank_accounts.unassigned" => accounts::unassigned(c)?,
        "bank_accounts.create_manual" => import::create_manual_account(c, a)?,
        "txns.import" => import::import_txns(c, a)?,
        "plaid.save_keys" => plaid::save_keys(c, a)?,
        "plaid.items" => plaid::list_items(c)?,
        "plaid.sync" => {
            drop(conn);
            return plaid::sync_all(core);
        }
        "plaid.link" => plaid::create_link(core, c, a.opt_str("item_id"))?,
        "plaid.link_status" => {
            drop(conn);
            return plaid::link_status(core, a);
        }
        "plaid.remove_item" => {
            drop(conn);
            return plaid::remove_item(core, &a.req_str("item_id")?);
        }

        // transactions & labeling
        "txns.list" => inbox::list_txns(c, a)?,
        "txns.detail" => inbox::txn_detail(c, a.req_i64("id")?)?,
        "txns.label" => {
            ledger::label_txn(c, a)?;
            inbox::txn_detail(c, a.req_i64("txn_id")?)?
        }
        "txns.unlabel" => {
            ledger::unlabel_txn(c, a.req_i64("id")?)?;
            inbox::txn_detail(c, a.req_i64("id")?)?
        }
        "txns.ignore" => {
            ledger::ignore_txn(c, a.req_i64("id")?, a.opt_str("note"))?;
            inbox::txn_detail(c, a.req_i64("id")?)?
        }
        "txns.match" => {
            let (x, y) = (a.req_i64("id")?, a.req_i64("other_id")?);
            ledger::match_txns(c, x, y)?;
            inbox::txn_detail(c, x)?
        }
        "txns.unmatch" => {
            ledger::unmatch(c, a.req_i64("id")?)?;
            inbox::txn_detail(c, a.req_i64("id")?)?
        }
        "txns.label_bulk" => inbox::label_bulk(c, a)?,
        "txns.similar" => similar::similar(c, a.req_i64("id")?)?,
        "txns.set_tags" => {
            let names = tags::parse_names(a.get("tags")).unwrap_or_default();
            tags::set_for_txn(c, a.req_i64("id")?, &names)?;
            inbox::txn_detail(c, a.req_i64("id")?)?
        }
        "tags.list" => tags::list(c)?,
        "tags.update" => tags::update(c, a)?,
        "tags.delete" => tags::delete(c, a.req_i64("id")?)?,
        "tags.report" => tags::report(c, a)?,
        "txns.apply_similar" => similar::apply(c, a)?,
        "txns.accept_suggestions" => inbox::accept_suggestions(c, a)?,
        "txns.counts" => inbox::inbox_counts(c)?,
        "txns.unmatched_transfers" => reports::unmatched_transfers(c)?,
        "attachments.add" => inbox::add_attachment(core, c, a)?,
        "attachments.delete" => inbox::delete_attachment(c, a.req_i64("id")?)?,
        "vendors.list" => {
            let mut stmt = c.prepare("SELECT id, name, is_1099, tin, address, email, w9_on_file, note FROM vendors ORDER BY name")?;
            let rows: Vec<Value> = stmt
                .query_map([], |r| {
                    Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "is_1099": r.get::<_, i64>(2)? != 0, "tin": r.get::<_, Option<String>>(3)?,
                              "address": r.get::<_, Option<String>>(4)?, "email": r.get::<_, Option<String>>(5)?, "w9_on_file": r.get::<_, i64>(6)? != 0, "note": r.get::<_, Option<String>>(7)?}))
                })?
                .collect::<rusqlite::Result<_>>()?;
            Value::Array(rows)
        }
        "vendors.save" => {
            let id = a.req_i64("id")?;
            c.execute(
                "UPDATE vendors SET name=COALESCE(?,name), is_1099=COALESCE(?,is_1099), tin=?, address=?, email=?, w9_on_file=COALESCE(?,w9_on_file), note=? WHERE id=?",
                params![a.opt_str("name"), a.opt_bool("is_1099").map(|b| b as i64), a.opt_str("tin"), a.opt_str("address"), a.opt_str("email"), a.opt_bool("w9_on_file").map(|b| b as i64), a.opt_str("note"), id],
            )?;
            json!({"ok": true})
        }

        // journal entries
        "entries.list_manual" => ledger::list_manual_entries(c, a.req_i64("entity_id")?)?,
        "entries.save" => ledger::save_manual_entry(c, a)?,
        "entries.delete" => ledger::delete_manual_entry(c, a.req_i64("id")?)?,
        "entries.payroll" => ledger::save_payroll_run(c, a)?,
        "entries.opening_suggest" => ledger::suggested_opening(c, a.req_i64("entity_id")?)?,
        "entries.opening_set" => ledger::set_opening_balances(c, a.req_i64("entity_id")?)?,

        // invoices
        "clients.list" => invoices::list_clients(c, a.opt_i64("entity_id"))?,
        "clients.save" => invoices::save_client(c, a)?,
        "clients.unbilled" => invoices::unbilled(c, a.req_i64("client_id")?)?,
        "clients.billed_elsewhere" => invoices::billed_elsewhere(c, a.req_i64("client_id")?)?,
        "clients.set_billed_elsewhere" => invoices::set_billed_elsewhere(c, a)?,
        "invoices.list" => invoices::list_invoices(c, a.opt_i64("entity_id"))?,
        "invoices.get" => invoices::get_invoice(c, a.req_i64("id")?)?,
        "invoices.save" => invoices::save_invoice(c, a)?,
        "invoices.set_status" => invoices::set_status(c, a.req_i64("id")?, &a.req_str("status")?, a.opt_str("date"))?,
        "invoices.delete" => invoices::delete_invoice(c, a.req_i64("id")?)?,
        "invoices.save_pdf" => invoices::save_pdf(core, c, a.req_i64("id")?, &a.req_str("data_base64")?)?,
        "invoices.email" => invoices::email_draft(c, a.req_i64("id")?)?,

        // reports
        "reports.pnl" => reports::pnl(c, a)?,
        "reports.balance_sheet" => reports::balance_sheet(c, a)?,
        "reports.trial_balance" => reports::trial_balance(c, a)?,
        "reports.general_ledger" => reports::general_ledger(c, a)?,
        "reports.recon_summary" => reports::recon_summary(c, a.req_i64("entity_id")?, a.req_i64("year")? as i32)?,
        "reports.equity" => reports::equity_activity(c, a.req_i64("entity_id")?, &a.req_str("start")?, &a.req_str("end")?)?,
        "reports.vendor_1099" => reports::vendor_1099(c, a.req_i64("entity_id")?, a.req_i64("year")? as i32)?,
        "reports.fixed_assets" => reports::fixed_assets(c, a.req_i64("entity_id")?, a.req_i64("year")? as i32)?,
        "reports.invoices" => reports::invoice_register(c, a.req_i64("entity_id")?, &a.req_str("start")?, &a.req_str("end")?)?,
        "reports.payroll" => reports::payroll_summary(c, a.req_i64("entity_id")?, a.req_i64("year")? as i32)?,
        "reports.spending" => reports::spending(c, a)?,
        "reports.trend" => reports::monthly_trend(c, a)?,
        "reports.tax_summary" => reports::tax_summary(c, a.req_i64("year")? as i32)?,
        "reports.bank_check" => reports::bank_check(c)?,

        // reconciliation
        "recon.accounts" => recon::accounts_overview(c, a.opt_i64("entity_id"))?,
        "recon.start" => recon::start(c, a)?,
        "recon.detail" => recon::detail(c, a.req_i64("id")?)?,
        "recon.toggle" => recon::toggle(c, a)?,
        "recon.finish" => recon::finish(c, a.req_i64("id")?)?,
        "recon.reopen" => recon::reopen(c, a.req_i64("id")?)?,
        "recon.discard" => recon::discard(c, a.req_i64("id")?)?,
        "recon.history" => recon::history(c, a.req_i64("account_id")?)?,

        // recurring
        "recurring.list" => recurring::list(c)?,
        "recurring.save" => recurring::save(c, a)?,
        "recurring.delete" => recurring::delete(c, a.req_i64("id")?)?,
        "recurring.candidates" => recurring::candidates(c)?,
        "recurring.unlabeled" => recurring::unlabeled(c, a.req_i64("id")?)?,
        "recurring.label_series" => recurring::label_series(c, a)?,
        "recurring.accept" => recurring::accept_candidate(c, a)?,
        "recurring.dismiss" => recurring::dismiss_candidate(c, &a.req_str("key")?)?,

        // net worth
        "networth.summary" => networth::summary(c)?,
        "assets.list" => networth::list_assets(c)?,
        "assets.save" => networth::save_asset(c, a)?,
        "assets.delete" => networth::delete_asset(c, a.req_i64("id")?)?,
        "assets.delete_value" => networth::delete_asset_value(c, a.req_i64("id")?)?,

        // calendar
        "calendar.occurrences" => calendar::occurrences(c, &a.req_str("start")?, &a.req_str("end")?)?,
        "calendar.upcoming" => calendar::upcoming(c, a.opt_i64("days").unwrap_or(60))?,
        "calendar.events" => calendar::list_events(c)?,
        "calendar.save" => calendar::save_event(c, a)?,
        "calendar.delete" => calendar::delete_event(c, a.req_i64("id")?)?,
        "calendar.done" => calendar::set_done(c, a.req_i64("event_id")?, &a.req_str("occurrence")?, a.opt_bool("done").unwrap_or(true))?,

        // documents & assistant
        "docs.list" => docs::list(c)?,
        "docs.add" => docs::add(core, c, a)?,
        "docs.update" => docs::update(c, a)?,
        "docs.delete" => docs::delete(c, a.req_i64("id")?)?,
        "ai.threads" => assistant::list_threads(c)?,
        "ai.thread" => assistant::get_thread(c, a.req_i64("id")?)?,
        "ai.delete_thread" => assistant::delete_thread(c, a.req_i64("id")?)?,
        "ai.models" => assistant::models(c)?,
        "ai.ask" => {
            drop(conn);
            return assistant::ask(core, a);
        }

        // files
        "export.package" => {
            drop(conn);
            return export::accountant_package(core, a);
        }
        "export.write_file" => export::write_export_file(core, a)?,
        "export.zip" => export::zip_folder(&a.req_str("folder")?)?,
        "export.backup" => export::backup(core)?,
        "export.transactions_csv" => export::export_transactions_csv(core)?,
        "files.reveal" => export::reveal(&a.req_str("path")?)?,
        "files.open" => export::open_path(&a.req_str("path")?)?,
        "files.read_base64" => {
            use base64::Engine;
            let p = a.req_str("path")?;
            let allowed = p.starts_with(&*core.data_dir.to_string_lossy()) || p.starts_with(&*core.export_dir()?.to_string_lossy());
            if !allowed {
                return Err(anyhow!("Not allowed"));
            }
            json!({"data_base64": base64::engine::general_purpose::STANDARD.encode(std::fs::read(&p)?)})
        }

        _ => return Err(anyhow!("Unknown command {cmd}")),
    })
}

/// New inbox transactions that haven't been announced. Marks them announced.
pub fn take_new_txn_notifications(core: &Core) -> Result<Vec<(String, String)>> {
    let conn = core.conn()?;
    let enabled = accounts::get_setting(&conn, "notifications_enabled")?.as_bool().unwrap_or(true);
    let mut stmt = conn.prepare(
        "SELECT t.id, t.amount, COALESCE(t.merchant_name, t.name), b.institution, b.mask, e.short_name, t.pending FROM bank_txns t
         JOIN bank_accounts b ON b.id=t.bank_account_id LEFT JOIN entities e ON e.id=b.entity_id
         WHERE t.notified_at IS NULL AND t.status='inbox' AND b.type!='investment' ORDER BY t.date",
    )?;
    let rows: Vec<(i64, i64, String, String, Option<String>, Option<String>, i64)> =
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?.collect::<rusqlite::Result<_>>()?;
    conn.execute("UPDATE bank_txns SET notified_at=? WHERE notified_at IS NULL", [util::now_str()])?;
    if !enabled || rows.is_empty() {
        return Ok(vec![]);
    }
    let fmt = |amt: i64| if amt < 0 { format!("+{}", ledger::fmt_cents(-amt)) } else { ledger::fmt_cents(amt) };
    if rows.len() > 3 {
        let total: i64 = rows.iter().map(|r| r.1.max(0)).sum();
        return Ok(vec![(format!("{} new transactions to label", rows.len()), format!("{} spent across your accounts. Open Ledger to label them.", ledger::fmt_cents(total)))]);
    }
    Ok(rows
        .into_iter()
        .map(|(_, amt, name, inst, mask, ent, pending)| {
            (
                format!("{} · {}", fmt(amt), name),
                format!("{} {}{}{}", ent.unwrap_or_default(), inst, mask.map(|m| format!(" ••{m}")).unwrap_or_default(), if pending != 0 { " · pending" } else { "" }),
            )
        })
        .collect())
}
