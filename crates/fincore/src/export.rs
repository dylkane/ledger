use crate::invoices::sanitize;
use crate::util::{self, ArgExt};
use crate::{reports, Core};
use anyhow::{anyhow, bail, Result};
use rust_xlsxwriter::{Format, FormatAlign, Workbook, Worksheet};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

struct Sheet<'a> {
    ws: &'a mut Worksheet,
    row: u32,
    money: Format,
    bold: Format,
    bold_money: Format,
    title: Format,
}

impl<'a> Sheet<'a> {
    fn new(ws: &'a mut Worksheet, name: &str, title: &str, subtitle: &str, widths: &[f64]) -> Result<Self> {
        ws.set_name(name)?;
        for (i, w) in widths.iter().enumerate() {
            ws.set_column_width(i as u16, *w)?;
        }
        let money = Format::new().set_num_format("$#,##0.00;[Red]-$#,##0.00");
        let bold = Format::new().set_bold();
        let bold_money = Format::new().set_bold().set_num_format("$#,##0.00;[Red]-$#,##0.00").set_border_top(rust_xlsxwriter::FormatBorder::Thin);
        let title_f = Format::new().set_bold().set_font_size(14);
        let mut s = Sheet { ws, row: 0, money, bold, bold_money, title: title_f };
        s.ws.write_string_with_format(0, 0, title, &s.title)?;
        s.ws.write_string(1, 0, subtitle)?;
        s.row = 3;
        Ok(s)
    }
    fn header(&mut self, cols: &[&str]) -> Result<()> {
        let f = Format::new().set_bold().set_background_color("#E5E7EB").set_align(FormatAlign::Left);
        for (i, c) in cols.iter().enumerate() {
            self.ws.write_string_with_format(self.row, i as u16, *c, &f)?;
        }
        self.row += 1;
        Ok(())
    }
    fn cells(&mut self, cells: &[Cell]) -> Result<()> {
        for (i, c) in cells.iter().enumerate() {
            let col = i as u16;
            match c {
                Cell::S(s) => {
                    self.ws.write_string(self.row, col, s)?;
                }
                Cell::B(s) => {
                    self.ws.write_string_with_format(self.row, col, s, &self.bold)?;
                }
                Cell::M(v) => {
                    self.ws.write_number_with_format(self.row, col, *v as f64 / 100.0, &self.money)?;
                }
                Cell::BM(v) => {
                    self.ws.write_number_with_format(self.row, col, *v as f64 / 100.0, &self.bold_money)?;
                }
                Cell::N(v) => {
                    self.ws.write_number(self.row, col, *v)?;
                }
                Cell::E => {}
            }
        }
        self.row += 1;
        Ok(())
    }
    fn blank(&mut self) {
        self.row += 1;
    }
}

enum Cell {
    S(String),
    B(String),
    M(i64),
    BM(i64),
    N(f64),
    E,
}
use Cell::*;

fn s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}
fn m(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0)
}

/// Writes the XLSX workbook + CSVs + receipts for one business-year.
/// The frontend adds PDFs to the same folder afterward.
pub fn accountant_package(core: &Core, args: &Value) -> Result<Value> {
    let entity_id = args.req_i64("entity_id")?;
    let year = args.req_i64("year")? as i32;
    let conn = core.conn()?;
    let ent = crate::accounts::get_entity(&conn, entity_id)?;
    let (start, end) = (format!("{year}-01-01"), format!("{year}-12-31"));
    let base = core.export_dir()?.join("Accountant Packages");
    let folder = base.join(format!("{} {year}", sanitize(ent["name"].as_str().unwrap_or("Entity"))));
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    std::fs::create_dir_all(&folder)?;
    let ename = ent["name"].as_str().unwrap_or("").to_string();
    let sub = |what: &str| format!("{ename} · {what} · Cash basis · Generated {}", util::today_str());

    let pnl = reports::pnl(&conn, &json!({"entity_id": entity_id, "start": start, "end": end, "monthly": true, "compare": true}))?;
    let bs = reports::balance_sheet(&conn, &json!({"entity_id": entity_id, "as_of": end}))?;
    let tb = reports::trial_balance(&conn, &json!({"entity_id": entity_id, "as_of": end}))?;
    let gl = reports::general_ledger(&conn, &json!({"entity_id": entity_id, "start": start, "end": end}))?;
    let rec = reports::recon_summary(&conn, entity_id, year)?;
    let eq = reports::equity_activity(&conn, entity_id, &start, &end)?;
    let v1099 = reports::vendor_1099(&conn, entity_id, year)?;
    let fa = reports::fixed_assets(&conn, entity_id, year)?;
    let invs = reports::invoice_register(&conn, entity_id, &start, &end)?;
    let pay = reports::payroll_summary(&conn, entity_id, year)?;

    let mut wb = Workbook::new();
    {
        let mut sh = Sheet::new(wb.add_worksheet(), "Profit & Loss", "Profit & Loss", &sub(&format!("Jan 1 – Dec 31, {year}")), &[10.0, 38.0, 40.0, 16.0, 16.0])?;
        sh.header(&["Account #", "Account", "Tax line", &year.to_string(), &(year - 1).to_string()])?;
        for (key, label, total) in [("income", "Income", "income"), ("cogs", "Cost of Goods Sold", "cogs"), ("expenses", "Expenses", "expenses"), ("other_income", "Other Income", "other_income")] {
            let rows = pnl[key].as_array().cloned().unwrap_or_default();
            if rows.is_empty() {
                continue;
            }
            sh.cells(&[E, B(label.into())])?;
            for r in rows {
                sh.cells(&[S(s(&r["number"])), S(s(&r["name"])), S(s(&r["tax_line"])), M(m(&r["amount"])), M(m(&r["prior"]))])?;
            }
            sh.cells(&[E, B(format!("Total {label}")), E, BM(m(&pnl["totals"][total]["amount"])), BM(m(&pnl["totals"][total]["prior"]))])?;
            sh.blank();
        }
        sh.cells(&[E, B("Net Income".into()), E, BM(m(&pnl["totals"]["net_income"]["amount"])), BM(m(&pnl["totals"]["net_income"]["prior"]))])?;
    }
    {
        let months: Vec<String> = pnl["months"].as_array().cloned().unwrap_or_default().iter().map(s).collect();
        let mut widths = vec![38.0];
        widths.extend(std::iter::repeat(13.0).take(months.len() + 1));
        let mut sh = Sheet::new(wb.add_worksheet(), "P&L by Month", "Profit & Loss by Month", &sub(&year.to_string()), &widths)?;
        let mut hdr: Vec<&str> = vec!["Account"];
        hdr.extend(months.iter().map(|x| x.as_str()));
        hdr.push("Total");
        sh.header(&hdr)?;
        for key in ["income", "cogs", "expenses", "other_income"] {
            for r in pnl[key].as_array().cloned().unwrap_or_default() {
                let mut cells = vec![S(format!("{} {}", s(&r["number"]), s(&r["name"])))];
                cells.extend(r["months"].as_array().cloned().unwrap_or_default().iter().map(|v| M(m(v))));
                cells.push(BM(m(&r["amount"])));
                sh.cells(&cells)?;
            }
        }
        let mut cells = vec![B("Net Income".into())];
        cells.extend(pnl["totals"]["net_income"]["months"].as_array().cloned().unwrap_or_default().iter().map(|v| BM(m(v))));
        cells.push(BM(m(&pnl["totals"]["net_income"]["amount"])));
        sh.cells(&cells)?;
    }
    {
        let mut sh = Sheet::new(wb.add_worksheet(), "Balance Sheet", "Balance Sheet", &sub(&format!("As of {end}")), &[10.0, 40.0, 40.0, 16.0])?;
        sh.header(&["Account #", "Account", "Tax line", "Balance"])?;
        for (key, label) in [("assets", "Assets"), ("liabilities", "Liabilities"), ("equity", "Equity")] {
            sh.cells(&[E, B(label.into())])?;
            for r in bs[key].as_array().cloned().unwrap_or_default() {
                sh.cells(&[S(s(&r["number"])), S(s(&r["name"])), S(s(&r["tax_line"])), M(m(&r["amount"]))])?;
            }
            sh.cells(&[E, B(format!("Total {label}")), E, BM(m(&bs["totals"][key]))])?;
            sh.blank();
        }
        sh.cells(&[E, B("Total Liabilities & Equity".into()), E, BM(m(&bs["totals"]["liabilities_and_equity"]))])?;
    }
    {
        let mut sh = Sheet::new(wb.add_worksheet(), "Trial Balance", "Trial Balance", &sub(&format!("As of {end}")), &[10.0, 40.0, 12.0, 44.0, 16.0, 16.0])?;
        sh.header(&["Account #", "Account", "Type", "Tax line", "Debit", "Credit"])?;
        for r in tb["rows"].as_array().cloned().unwrap_or_default() {
            sh.cells(&[S(s(&r["number"])), S(s(&r["name"])), S(s(&r["type"])), S(s(&r["tax_line"])), M(m(&r["debit"])), M(m(&r["credit"]))])?;
        }
        sh.cells(&[E, B("Total".into()), E, E, BM(m(&tb["totals"]["debit"])), BM(m(&tb["totals"]["credit"]))])?;
    }
    {
        let mut sh = Sheet::new(wb.add_worksheet(), "General Ledger", "General Ledger", &sub(&year.to_string()), &[11.0, 30.0, 30.0, 32.0, 14.0, 14.0, 15.0, 18.0])?;
        sh.header(&["Date", "Payee", "Memo", "Split / other side", "Debit", "Credit", "Balance", "Client"])?;
        for a in gl["accounts"].as_array().cloned().unwrap_or_default() {
            sh.cells(&[B(format!("{} {}", s(&a["number"]), s(&a["name"])))])?;
            sh.cells(&[S("Opening".into()), E, E, E, E, E, M(m(&a["opening"]))])?;
            for l in a["lines"].as_array().cloned().unwrap_or_default() {
                sh.cells(&[S(s(&l["date"])), S(s(&l["payee"])), S(s(&l["memo"])), S(s(&l["split"])), M(m(&l["debit"])), M(m(&l["credit"])), M(m(&l["balance"])), S(s(&l["client"]))])?;
            }
            sh.cells(&[E, B("Closing".into()), E, E, E, E, BM(m(&a["closing"]))])?;
            sh.blank();
        }
    }
    {
        let mut sh = Sheet::new(wb.add_worksheet(), "Reconciliations", "Bank & Card Reconciliations", &sub(&year.to_string()), &[40.0, 10.0, 15.0, 15.0, 15.0, 22.0])?;
        sh.header(&["Account", "Month", "Book balance", "Statement", "Difference", "Reconciled"])?;
        for a in rec.as_array().cloned().unwrap_or_default() {
            for mo in a["months"].as_array().cloned().unwrap_or_default() {
                let st = mo["statement_balance"].as_i64();
                sh.cells(&[
                    S(s(&a["name"])),
                    S(s(&mo["month"])),
                    M(m(&mo["book_balance"])),
                    st.map(M).unwrap_or(S("not reconciled".into())),
                    st.map(|v| M(v - m(&mo["book_balance"]))).unwrap_or(E),
                    S(s(&mo["reconciled_at"])),
                ])?;
            }
        }
    }
    {
        let mut sh = Sheet::new(wb.add_worksheet(), "Owner Equity", "Owner Contributions & Distributions", &sub(&year.to_string()), &[11.0, 38.0, 36.0, 16.0])?;
        sh.header(&["Date", "Account", "Memo", "Amount (credit +)"])?;
        for r in eq["rows"].as_array().cloned().unwrap_or_default() {
            sh.cells(&[S(s(&r["date"])), S(s(&r["account"])), S(s(&r["memo"])), M(m(&r["amount"]))])?;
        }
        sh.blank();
        for (k, v) in eq["totals"].as_object().cloned().unwrap_or_default() {
            sh.cells(&[E, B(format!("Total {k}")), E, BM(m(&v))])?;
        }
    }
    {
        let th = m(&v1099["threshold"]);
        let mut sh = Sheet::new(wb.add_worksheet(), "1099 Vendors", "Vendor Payments for 1099-NEC", &sub(&format!("{year} · threshold {}", crate::ledger::fmt_cents(th))), &[30.0, 10.0, 14.0, 30.0, 10.0, 16.0, 16.0, 12.0])?;
        sh.header(&["Vendor", "1099?", "TIN", "Address", "W-9", "Paid by bank/check", "Paid total", "File 1099"])?;
        for r in v1099["rows"].as_array().cloned().unwrap_or_default() {
            let yn = |b: &Value| if b.as_bool().unwrap_or(false) { "Yes".to_string() } else { "No".to_string() };
            sh.cells(&[S(s(&r["name"])), S(yn(&r["is_1099"])), S(s(&r["tin"])), S(s(&r["address"])), S(yn(&r["w9_on_file"])), M(m(&r["paid_by_bank"])), M(m(&r["paid_total"])), S(yn(&r["requires_1099"]))])?;
        }
        sh.blank();
        sh.cells(&[S("Card payments are excluded from 1099-NEC (reported by the card processor on 1099-K).".into())])?;
    }
    {
        let mut sh = Sheet::new(wb.add_worksheet(), "Fixed Assets", "Fixed Asset Additions", &sub(&year.to_string()), &[11.0, 28.0, 40.0, 24.0, 15.0, 10.0])?;
        sh.header(&["Date", "Account", "Description", "Vendor", "Cost", "Receipts"])?;
        for r in fa.as_array().cloned().unwrap_or_default() {
            sh.cells(&[S(s(&r["date"])), S(s(&r["account"])), S(s(&r["description"])), S(s(&r["vendor"])), M(m(&r["cost"])), N(r["receipts"].as_f64().unwrap_or(0.0))])?;
        }
    }
    {
        let mut sh = Sheet::new(wb.add_worksheet(), "Invoices", "Invoice Register", &sub(&year.to_string()), &[12.0, 30.0, 12.0, 12.0, 10.0, 12.0, 15.0])?;
        sh.header(&["Number", "Client", "Issued", "Due", "Status", "Paid", "Total"])?;
        for r in invs["issued"].as_array().cloned().unwrap_or_default() {
            sh.cells(&[S(s(&r["number"])), S(s(&r["client_name"])), S(s(&r["issue_date"])), S(s(&r["due_date"])), S(s(&r["status"])), S(s(&r["paid_at"])), M(m(&r["total"]))])?;
        }
        sh.blank();
        sh.cells(&[B(format!("Open (unpaid) at {end}"))])?;
        for r in invs["open_at_end"].as_array().cloned().unwrap_or_default() {
            sh.cells(&[S(s(&r["number"])), S(s(&r["client_name"])), S(s(&r["issue_date"])), S(s(&r["due_date"])), S(s(&r["status"])), E, M(m(&r["total"]))])?;
        }
    }
    if ent["kind"] == "s_corp" {
        let mut sh = Sheet::new(wb.add_worksheet(), "Payroll", "Payroll Summary (from Gusto runs)", &sub(&year.to_string()), &[10.0, 18.0, 18.0, 18.0])?;
        sh.header(&["Quarter", "Officer comp", "Wages", "Employer payroll taxes"])?;
        for q in pay["quarters"].as_array().cloned().unwrap_or_default() {
            sh.cells(&[S(s(&q["quarter"])), M(m(&q["officer_comp"])), M(m(&q["wages"])), M(m(&q["payroll_taxes"]))])?;
        }
        sh.blank();
        sh.cells(&[S("Payroll clearing balance at year end (should be 0):".into()), M(m(&pay["clearing_balance"]))])?;
    }
    let xlsx = folder.join(format!("{} {year} - Accountant Workbook.xlsx", sanitize(&ename)));
    wb.save(&xlsx)?;

    write_csv(&folder.join("Trial Balance.csv"), &["Account Number", "Account Name", "Type", "Tax Line", "Debit", "Credit"], tb["rows"].as_array().cloned().unwrap_or_default().iter().map(|r| {
        vec![s(&r["number"]), s(&r["name"]), s(&r["type"]), s(&r["tax_line"]), dollars(m(&r["debit"])), dollars(m(&r["credit"]))]
    }))?;
    let mut gl_rows = Vec::new();
    for a in gl["accounts"].as_array().cloned().unwrap_or_default() {
        for l in a["lines"].as_array().cloned().unwrap_or_default() {
            gl_rows.push(vec![s(&a["number"]), s(&a["name"]), s(&l["date"]), s(&l["payee"]), s(&l["memo"]), s(&l["split"]), dollars(m(&l["debit"])), dollars(m(&l["credit"])), dollars(m(&l["balance"])), s(&l["client"]), s(&l["vendor"]), s(&l["entry_id"])]);
        }
    }
    write_csv(&folder.join("General Ledger.csv"), &["Account Number", "Account Name", "Date", "Payee", "Memo", "Split", "Debit", "Credit", "Balance", "Client", "Vendor", "Entry ID"], gl_rows.into_iter())?;
    let mut pl_rows = Vec::new();
    for key in ["income", "cogs", "expenses", "other_income"] {
        for r in pnl[key].as_array().cloned().unwrap_or_default() {
            pl_rows.push(vec![key.to_string(), s(&r["number"]), s(&r["name"]), s(&r["tax_line"]), dollars(m(&r["amount"]))]);
        }
    }
    pl_rows.push(vec!["net_income".into(), String::new(), "Net Income".into(), String::new(), dollars(m(&pnl["totals"]["net_income"]["amount"]))]);
    write_csv(&folder.join("Profit and Loss.csv"), &["Section", "Account Number", "Account Name", "Tax Line", "Amount"], pl_rows.into_iter())?;

    let receipts = copy_receipts(&conn, entity_id, &start, &end, &folder.join("Receipts"))?;

    let mut notes = vec![format!("{ename} — {year} accountant package (cash basis)."), String::new()];
    if pnl["unlabeled"].as_i64().unwrap_or(0) > 0 {
        notes.push(format!("WARNING: {} transactions in {year} are still unlabeled and are NOT included.", pnl["unlabeled"]));
    }
    if !tb["balanced"].as_bool().unwrap_or(false) {
        notes.push("WARNING: trial balance does not balance.".into());
    }
    let unrec: usize = rec.as_array().unwrap().iter().map(|a| a["months"].as_array().unwrap().iter().filter(|mo| mo["statement_balance"].is_null()).count()).sum();
    if unrec > 0 {
        notes.push(format!("{unrec} account-months are not reconciled to statements yet."));
    }
    notes.push(format!("Receipts attached: {receipts}"));
    std::fs::write(folder.join("README.txt"), notes.join("\n"))?;

    Ok(json!({"folder": folder.to_string_lossy(), "xlsx": xlsx.to_string_lossy(), "receipts": receipts, "notes": notes,
              "balanced": tb["balanced"], "unlabeled": pnl["unlabeled"]}))
}

fn dollars(c: i64) -> String {
    format!("{}{}.{:02}", if c < 0 { "-" } else { "" }, c.abs() / 100, c.abs() % 100)
}

fn write_csv(path: &Path, header: &[&str], rows: impl Iterator<Item = Vec<String>>) -> Result<()> {
    let mut w = csv::Writer::from_path(path)?;
    w.write_record(header)?;
    for r in rows {
        w.write_record(&r)?;
    }
    w.flush()?;
    Ok(())
}

fn copy_receipts(conn: &rusqlite::Connection, entity_id: i64, start: &str, end: &str, dir: &Path) -> Result<usize> {
    let mut stmt = conn.prepare(
        "SELECT x.path, x.filename, je.date, COALESCE(t.merchant_name, t.name, je.memo), ABS(COALESCE(t.amount,0))
         FROM attachments x JOIN journal_entries je ON je.bank_txn_id=x.bank_txn_id OR je.id=x.entry_id
         LEFT JOIN bank_txns t ON t.id=je.bank_txn_id WHERE je.entity_id=? AND je.date BETWEEN ? AND ?",
    )?;
    let rows: Vec<(String, String, String, Option<String>, i64)> =
        stmt.query_map(rusqlite::params![entity_id, start, end], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<_>>()?;
    if rows.is_empty() {
        return Ok(0);
    }
    std::fs::create_dir_all(dir)?;
    let mut n = 0;
    for (path, filename, date, payee, amt) in rows {
        let ext = Path::new(&filename).extension().and_then(|e| e.to_str()).unwrap_or("bin");
        let name = format!("{date} {} {}.{ext}", sanitize(&payee.unwrap_or_default()), dollars(amt));
        if std::fs::copy(&path, dir.join(name)).is_ok() {
            n += 1;
        }
    }
    Ok(n)
}

/// Saves a base64 file (a PDF made by the UI) into an export folder.
pub fn write_export_file(core: &Core, args: &Value) -> Result<Value> {
    use base64::Engine;
    let folder = PathBuf::from(args.req_str("folder")?);
    let root = core.export_dir()?;
    if !folder.starts_with(&root) {
        bail!("Exports must stay inside {}", root.display());
    }
    std::fs::create_dir_all(&folder)?;
    let name = sanitize(&args.req_str("filename")?);
    let bytes = base64::engine::general_purpose::STANDARD.decode(args.req_str("data_base64")?)?;
    let path = folder.join(name);
    std::fs::write(&path, bytes)?;
    Ok(json!({"path": path.to_string_lossy()}))
}

pub fn zip_folder(folder: &str) -> Result<Value> {
    let p = Path::new(folder);
    let zip = p.with_extension("zip");
    let _ = std::fs::remove_file(&zip);
    let out = std::process::Command::new("/usr/bin/ditto").args(["-c", "-k", "--keepParent"]).arg(p).arg(&zip).output()?;
    if !out.status.success() {
        bail!("Zip failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(json!({"zip": zip.to_string_lossy()}))
}

/// Full backup: a consistent copy of the database plus attachments and documents, zipped.
pub fn backup(core: &Core) -> Result<Value> {
    let stamp = chrono::Local::now().format("%Y-%m-%d %H%M").to_string();
    let dir = core.export_dir()?.join("Backups").join(format!("Ledger backup {stamp}"));
    std::fs::create_dir_all(&dir)?;
    let conn = core.conn()?;
    let dest = dir.join("ledger.sqlite");
    conn.execute("VACUUM INTO ?", [dest.to_string_lossy().to_string()])?;
    for sub in ["attachments", "documents"] {
        let src = core.data_dir.join(sub);
        if src.exists() {
            let out = std::process::Command::new("/bin/cp").arg("-R").arg(&src).arg(dir.join(sub)).output()?;
            if !out.status.success() {
                bail!("Copying {sub} failed");
            }
        }
    }
    std::fs::write(
        dir.join("README.txt"),
        "Ledger backup. To restore: quit Ledger, then replace ledger.sqlite, attachments/ and documents/ in\n~/Library/Application Support/com.kane.ledger/ with these copies.\nContains Plaid access tokens; keep it private.\n",
    )?;
    let z = zip_folder(&dir.to_string_lossy())?;
    std::fs::remove_dir_all(&dir)?;
    Ok(json!({"zip": z["zip"]}))
}

pub fn export_transactions_csv(core: &Core) -> Result<Value> {
    let conn = core.conn()?;
    let path = core.export_dir()?.join(format!("Ledger transactions {}.csv", util::today_str()));
    let mut stmt = conn.prepare(
        "SELECT t.date, en.short_name, b.institution || ' ' || COALESCE(NULLIF(b.nickname,''), b.name) || ' ' || COALESCE(b.mask,''), t.name, t.merchant_name, t.amount,
           t.status, e.kind, (SELECT GROUP_CONCAT(a.name, ' + ') FROM journal_lines l JOIN ledger_accounts a ON a.id=l.account_id WHERE l.entry_id=e.id AND l.is_bank_line=0),
           (SELECT GROUP_CONCAT(DISTINCT c.name) FROM journal_lines l JOIN clients c ON c.id=l.client_id WHERE l.entry_id=e.id), e.note, t.plaid_txn_id
         FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id LEFT JOIN entities en ON en.id=b.entity_id LEFT JOIN journal_entries e ON e.bank_txn_id=t.id
         WHERE t.status!='removed' ORDER BY t.date",
    )?;
    let rows: Vec<Vec<String>> = stmt
        .query_map([], |r| {
            Ok(vec![
                r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get::<_, String>(2)?, r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?.unwrap_or_default(), dollars(-r.get::<_, i64>(5)?), r.get::<_, String>(6)?,
                r.get::<_, Option<String>>(7)?.unwrap_or_default(), r.get::<_, Option<String>>(8)?.unwrap_or_default(),
                r.get::<_, Option<String>>(9)?.unwrap_or_default(), r.get::<_, Option<String>>(10)?.unwrap_or_default(), r.get::<_, Option<String>>(11)?.unwrap_or_default(),
            ])
        })?
        .collect::<rusqlite::Result<_>>()?;
    let n = rows.len();
    write_csv(&path, &["Date", "Entity", "Account", "Description", "Merchant", "Amount (+ in / - out)", "Status", "Type", "Category", "Client", "Note", "Plaid ID"], rows.into_iter())?;
    Ok(json!({"path": path.to_string_lossy(), "rows": n}))
}

pub fn reveal(path: &str) -> Result<Value> {
    if !Path::new(path).exists() {
        return Err(anyhow!("{path} doesn't exist"));
    }
    let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
    Ok(json!({"ok": true}))
}

pub fn open_path(path: &str) -> Result<Value> {
    if !Path::new(path).exists() {
        return Err(anyhow!("{path} doesn't exist"));
    }
    let _ = std::process::Command::new("open").arg(path).spawn();
    Ok(json!({"ok": true}))
}
