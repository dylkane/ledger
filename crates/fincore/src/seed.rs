use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

pub struct EntitySeed {
    pub slug: &'static str,
    pub name: &'static str,
    pub short: &'static str,
    pub kind: &'static str,
    pub color: &'static str,
    pub ownership_pct: f64,
    pub owners: serde_json::Value,
}

pub fn default_entities() -> Vec<EntitySeed> {
    vec![EntitySeed { slug: "household", name: "Household", short: "Household", kind: "household", color: "#0d9488", ownership_pct: 100.0, owners: json!([]) }]
}

/// Colors handed to businesses as they're added, in order.
pub const ENTITY_COLORS: &[&str] = &["#2563eb", "#7c3aed", "#e11d48", "#d97706", "#059669", "#0891b2", "#9333ea", "#dc2626"];

/// Tax-form line for a tax category key, by entity kind.
pub fn tax_line(kind: &str, key: &str) -> Option<String> {
    let (form, other) = match kind {
        "s_corp" => ("1120-S", "1120-S: Other deductions"),
        "partnership" => ("1065", "1065: Other deductions"),
        "sole_prop" => ("Sch C", "Sch C: Other expenses"),
        _ => return household_tax_line(key),
    };
    let named = |n: &str| Some(format!("{form}: {n}"));
    match key {
        "gross_receipts" => named("Gross receipts or sales"),
        "returns" => named("Returns and allowances"),
        "cogs" => named("Cost of goods sold"),
        "officer_comp" if kind == "s_corp" => named("Compensation of officers"),
        "wages" => named("Salaries and wages"),
        "guaranteed_payments" if kind == "partnership" => named("Guaranteed payments to partners"),
        "repairs" => named("Repairs and maintenance"),
        "rent" => named(if kind == "sole_prop" { "Rent or lease (other business property)" } else { "Rents" }),
        "taxes_licenses" => named("Taxes and licenses"),
        "interest_expense" => named("Interest"),
        "depreciation" => named("Depreciation (Form 4562)"),
        "advertising" if kind != "partnership" => named("Advertising"),
        "retirement" => named(if kind == "sole_prop" { "Pension and profit-sharing plans" } else { "Pension, profit-sharing, etc. plans" }),
        "benefits" => named("Employee benefit programs"),
        "contract_labor" if kind == "sole_prop" => named("Contract labor"),
        "legal_professional" if kind == "sole_prop" => named("Legal and professional services"),
        "office" if kind == "sole_prop" => named("Office expense"),
        "supplies" if kind == "sole_prop" => named("Supplies"),
        "insurance" if kind == "sole_prop" => named("Insurance (other than health)"),
        "meals" if kind == "sole_prop" => named("Deductible meals (50%)"),
        "travel" if kind == "sole_prop" => named("Travel"),
        "utilities" if kind == "sole_prop" => named("Utilities"),
        "commissions_fees" if kind == "sole_prop" => named("Commissions and fees"),
        "car_truck" if kind == "sole_prop" => named("Car and truck expenses"),
        "meals" => Some(format!("{other} (meals, 50% limit)")),
        "contract_labor" | "legal_professional" | "office" | "supplies" | "insurance" | "travel" | "utilities"
        | "commissions_fees" | "car_truck" | "advertising" | "other" => Some(other.to_string()),
        "interest_income" => Some(match kind {
            "sole_prop" => "Sch B: Interest income".into(),
            _ => format!("{form} Sch K: Interest income"),
        }),
        "other_income" => named("Other income"),
        "distributions" => Some(match kind {
            "s_corp" => "1120-S Sch K/M-2: Distributions".into(),
            "partnership" => "1065 Sch K/M-2: Distributions".into(),
            _ => "Owner draws (not deductible)".into(),
        }),
        "contributions" => Some(format!("{form} Sch L: Capital contributions")),
        "capital" => Some(format!("{form} Sch L: Partners' capital")),
        "retained" => Some(match kind {
            "s_corp" => "1120-S Sch L: Retained earnings".into(),
            "partnership" => "1065 Sch L: Partners' capital".into(),
            _ => "Owner equity".into(),
        }),
        "cash" => Some(format!("{form} Sch L: Cash")),
        "fixed_assets" => Some(format!("{form} Sch L: Depreciable assets")),
        "accum_depr" => Some(format!("{form} Sch L: Accumulated depreciation")),
        "liabilities" => Some(format!("{form} Sch L: Other current liabilities")),
        "card" => Some(format!("{form} Sch L: Other current liabilities")),
        "opening" => Some("Opening balance (accountant to reclassify)".into()),
        "suspense" => Some("Needs review (accountant)".into()),
        _ => None,
    }
}

fn household_tax_line(key: &str) -> Option<String> {
    Some(
        match key {
            "charity" => "1040 Sch A: Charitable contributions",
            "medical" => "1040 Sch A: Medical and dental",
            "health_ins" => "1040: Health insurance premiums",
            "childcare" => "1040 Form 2441: Child and dependent care",
            "est_tax" => "1040: Estimated tax payments",
            "ira" => "1040: IRA contributions",
            "wages" => "1040: Wages (W-2)",
            "interest_income" => "1040 Sch B: Interest and dividends",
            _ => return None,
        }
        .to_string(),
    )
}

pub struct AcctDef {
    pub number: &'static str,
    pub name: &'static str,
    pub typ: &'static str,
    pub role: Option<&'static str>,
    pub group: &'static str,
    pub tax_key: &'static str,
    pub only: Option<&'static str>,
}

const fn a(number: &'static str, name: &'static str, typ: &'static str, role: Option<&'static str>, group: &'static str, tax_key: &'static str, only: Option<&'static str>) -> AcctDef {
    AcctDef { number, name, typ, role, group, tax_key, only }
}

pub fn business_chart() -> Vec<AcctDef> {
    vec![
        a("1300", "Computer & Equipment", "asset", Some("fixed_asset"), "Fixed assets", "fixed_assets", None),
        a("1310", "Accumulated Depreciation", "asset", None, "Fixed assets", "accum_depr", None),
        a("1900", "Transfers in Transit", "asset", Some("clearing"), "Transfers", "cash", None),
        a("2100", "Payroll Clearing", "liability", Some("payroll_clearing"), "Payroll", "liabilities", Some("s_corp")),
        a("3000", "Capital Contributions", "equity", Some("contributions"), "Owner", "contributions", Some("s_corp")),
        a("3100", "Shareholder Distributions", "equity", Some("distributions"), "Owner", "distributions", Some("s_corp")),
        a("3000", "Owner Contributions", "equity", Some("contributions"), "Owner", "contributions", Some("sole_prop")),
        a("3100", "Owner Draws", "equity", Some("distributions"), "Owner", "distributions", Some("sole_prop")),
        a("3800", "Retained Earnings", "equity", Some("retained"), "Owner", "retained", None),
        a("3900", "Opening Balance Equity", "equity", Some("opening_equity"), "Owner", "opening", None),
        a("4000", "Services Revenue", "income", Some("services_income"), "Income", "gross_receipts", None),
        a("4100", "Product Sales", "income", Some("product_income"), "Income", "gross_receipts", None),
        a("4200", "Billable Expense Income", "income", Some("billable_income"), "Income", "gross_receipts", None),
        a("4900", "Refunds & Allowances", "income", None, "Income", "returns", None),
        a("5000", "Cost of Goods Sold", "expense", Some("cogs"), "Cost of goods sold", "cogs", None),
        a("6000", "Officer Compensation", "expense", Some("officer_comp"), "Payroll", "officer_comp", Some("s_corp")),
        a("6010", "Salaries & Wages", "expense", Some("wages"), "Payroll", "wages", Some("s_corp")),
        a("6020", "Payroll Taxes", "expense", Some("payroll_taxes"), "Payroll", "taxes_licenses", Some("s_corp")),
        a("6030", "Guaranteed Payments to Partners", "expense", None, "Payroll", "guaranteed_payments", Some("partnership")),
        a("6040", "Health Insurance & Benefits", "expense", None, "Payroll", "benefits", None),
        a("6050", "Retirement Plan Contributions", "expense", None, "Payroll", "retirement", None),
        a("6100", "Contract Labor", "expense", None, "Operations", "contract_labor", None),
        a("6110", "Shipping & Delivery (Outbound)", "expense", None, "Operations", "other", None),
        a("6200", "Advertising & Marketing", "expense", None, "Marketing", "advertising", None),
        a("6300", "Software & Subscriptions", "expense", None, "Technology", "other", None),
        a("6310", "Cloud Hosting & Infrastructure", "expense", None, "Technology", "other", None),
        a("6320", "Domains & Web Services", "expense", None, "Technology", "other", None),
        a("6330", "AI & API Usage", "expense", None, "Technology", "other", None),
        a("6400", "Bank Fees", "expense", None, "Financial", "other", None),
        a("6410", "Payment Processing Fees", "expense", None, "Financial", "commissions_fees", None),
        a("6500", "Legal & Professional Fees", "expense", None, "Professional", "legal_professional", None),
        a("6510", "Accounting & Bookkeeping", "expense", None, "Professional", "legal_professional", None),
        a("6600", "Office Expenses", "expense", None, "Office", "office", None),
        a("6610", "Supplies", "expense", None, "Office", "supplies", None),
        a("6620", "Computer & Equipment (under $2,500)", "expense", None, "Office", "supplies", None),
        a("6700", "Business Insurance", "expense", None, "Operations", "insurance", None),
        a("6800", "Meals (50% deductible)", "expense", None, "Travel & meals", "meals", None),
        a("6810", "Travel", "expense", None, "Travel & meals", "travel", None),
        a("6820", "Vehicle Expenses", "expense", None, "Travel & meals", "car_truck", None),
        a("6900", "Taxes & Licenses", "expense", None, "Operations", "taxes_licenses", None),
        a("6910", "Rent & Lease", "expense", None, "Operations", "rent", None),
        a("6920", "Repairs & Maintenance", "expense", None, "Operations", "repairs", None),
        a("6930", "Phone & Internet", "expense", None, "Office", "utilities", None),
        a("6940", "Education & Training", "expense", None, "Professional", "other", None),
        a("6950", "Dues & Memberships", "expense", None, "Professional", "other", None),
        a("6960", "Events & Conferences", "expense", None, "Marketing", "other", None),
        a("6970", "Depreciation", "expense", None, "Other", "depreciation", None),
        a("6980", "Interest Expense", "expense", None, "Financial", "interest_expense", None),
        a("6990", "Other Expenses", "expense", None, "Other", "other", None),
        a("6999", "Ask My Accountant", "expense", Some("suspense"), "Other", "suspense", None),
        a("7000", "Interest Income", "income", None, "Other income", "interest_income", None),
        a("7100", "Other Income", "income", None, "Other income", "other_income", None),
    ]
}

pub fn household_chart() -> Vec<AcctDef> {
    vec![
        a("1500", "Retirement Contributions (IRA)", "asset", Some("investment"), "Saving & investing", "ira", None),
        a("1510", "Brokerage Contributions", "asset", Some("investment"), "Saving & investing", "", None),
        a("1520", "Contributions to Businesses", "asset", Some("business_contributions"), "Saving & investing", "", None),
        a("1900", "Transfers in Transit", "asset", Some("clearing"), "Transfers", "", None),
        a("3800", "Retained Earnings", "equity", Some("retained"), "Equity", "", None),
        a("3900", "Opening Balance Equity", "equity", Some("opening_equity"), "Equity", "", None),
        a("4000", "Salary & Wages", "income", Some("salary"), "Income", "wages", None),
        a("4100", "Business Distributions", "income", Some("business_draws"), "Income", "", None),
        a("4200", "Interest & Dividends", "income", None, "Income", "interest_income", None),
        a("4300", "Refunds & Reimbursements", "income", None, "Income", "", None),
        a("4400", "Gifts Received", "income", None, "Income", "", None),
        a("4900", "Other Income", "income", None, "Income", "", None),
        a("6000", "Rent", "expense", None, "Housing", "", None),
        a("6010", "Electric", "expense", None, "Housing", "", None),
        a("6020", "Internet", "expense", None, "Housing", "", None),
        a("6030", "Renters Insurance", "expense", None, "Housing", "", None),
        a("6040", "Home & Furnishings", "expense", None, "Housing", "", None),
        a("6050", "Household Supplies", "expense", None, "Housing", "", None),
        a("6100", "Groceries", "expense", None, "Food", "", None),
        a("6110", "Restaurants & Coffee", "expense", None, "Food", "", None),
        a("6200", "Gas & Fuel", "expense", None, "Transportation", "", None),
        a("6210", "Auto Insurance", "expense", None, "Transportation", "", None),
        a("6220", "Auto Maintenance", "expense", None, "Transportation", "", None),
        a("6230", "Parking & Tolls", "expense", None, "Transportation", "", None),
        a("6240", "Rideshare & Transit", "expense", None, "Transportation", "", None),
        a("6250", "Registration & DMV", "expense", None, "Transportation", "", None),
        a("6300", "Health Insurance", "expense", None, "Health", "health_ins", None),
        a("6310", "Dental & Vision Insurance", "expense", None, "Health", "health_ins", None),
        a("6320", "Medical & Pharmacy", "expense", None, "Health", "medical", None),
        a("6330", "Life Insurance", "expense", None, "Health", "", None),
        a("6340", "Gym & Fitness", "expense", None, "Health", "", None),
        a("6400", "Baby & Kids", "expense", None, "Family", "", None),
        a("6410", "Childcare", "expense", None, "Family", "childcare", None),
        a("6500", "Clothing", "expense", None, "Personal", "", None),
        a("6510", "Personal Care", "expense", None, "Personal", "", None),
        a("6520", "Shopping", "expense", None, "Personal", "", None),
        a("6530", "Entertainment & Hobbies", "expense", None, "Personal", "", None),
        a("6600", "Subscriptions & Apps", "expense", None, "Subscriptions", "", None),
        a("6700", "Boat Storage", "expense", None, "Boat", "", None),
        a("6710", "Boat Insurance", "expense", None, "Boat", "", None),
        a("6720", "Boat Maintenance & Fuel", "expense", None, "Boat", "", None),
        a("6730", "Boat Registration", "expense", None, "Boat", "", None),
        a("6800", "Travel & Vacation", "expense", None, "Travel", "", None),
        a("6900", "Tithing", "expense", None, "Giving", "charity", None),
        a("6910", "Charitable Giving", "expense", None, "Giving", "charity", None),
        a("6920", "Gifts Given", "expense", None, "Giving", "", None),
        a("7000", "Bank Fees & Interest", "expense", None, "Financial", "", None),
        a("7010", "Income Tax Payments", "expense", None, "Financial", "est_tax", None),
        a("7020", "Professional Services", "expense", None, "Financial", "", None),
        a("7100", "Shipping & Postage", "expense", None, "Other", "", None),
        a("7110", "Government & Fees", "expense", None, "Other", "", None),
        a("7120", "Miscellaneous", "expense", None, "Other", "", None),
        a("7999", "Ask Later", "expense", Some("suspense"), "Other", "", None),
    ]
}

pub const DEFAULT_SETTINGS: &[(&str, &str)] = &[
    ("sync_interval_minutes", "60"),
    ("notifications_enabled", "true"),
    ("ai_model", "\"claude-opus-5-5\""),
    ("profile", "\"\""),
    ("onboarded", "false"),
];

pub fn seed(conn: &Connection, default_books_start: &str) -> Result<()> {
    let existing: Option<i64> = conn.query_row("SELECT id FROM entities LIMIT 1", [], |r| r.get(0)).optional()?;
    if existing.is_some() {
        return Ok(());
    }
    for (i, e) in default_entities().iter().enumerate() {
        conn.execute(
            "INSERT INTO entities(slug,name,short_name,kind,color,ownership_pct,owners,legal_name,books_start,sort,invoice_prefix)
             VALUES(?,?,?,?,?,?,?,?,?,?,?)",
            params![e.slug, e.name, e.short, e.kind, e.color, e.ownership_pct, e.owners.to_string(), e.name, default_books_start, i as i64, ""],
        )?;
        let entity_id = conn.last_insert_rowid();
        seed_chart(conn, entity_id, e.kind, &e.owners)?;
    }
    for (k, v) in DEFAULT_SETTINGS {
        conn.execute("INSERT OR IGNORE INTO settings(key,value) VALUES(?,?)", params![k, v])?;
    }
    seed_calendar(conn)?;
    Ok(())
}

/// Data upgrades for databases created by earlier versions.
pub fn upgrade(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version < 2 {
        let rows: Vec<(i64, Option<String>, String)> = conn
            .prepare("SELECT id, merchant_name, name FROM bank_txns")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, m, n) in rows {
            conn.execute("UPDATE bank_txns SET mkey=? WHERE id=?", params![crate::util::merchant_key(m.as_deref(), &n), id])?;
        }
        let households: Vec<i64> = conn.prepare("SELECT id FROM entities WHERE kind='household'")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for h in households {
            let has: Option<i64> = conn.query_row("SELECT id FROM ledger_accounts WHERE entity_id=? AND role='business_contributions'", [h], |r| r.get(0)).optional()?;
            if has.is_none() {
                conn.execute(
                    "INSERT INTO ledger_accounts(entity_id,number,name,type,role,group_name) VALUES(?,'1520','Contributions to Businesses','asset','business_contributions','Saving & investing')",
                    [h],
                )?;
            }
        }
        conn.execute_batch("PRAGMA user_version=2")?;
    }
    if version < 3 {
        let cols: Vec<String> = conn.prepare("SELECT name FROM pragma_table_info('recurring')")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        if !cols.iter().any(|c| c == "bank_account_id") {
            conn.execute_batch("ALTER TABLE recurring ADD COLUMN bank_account_id INTEGER REFERENCES bank_accounts(id);")?;
        }
        if !cols.iter().any(|c| c == "mkey") {
            conn.execute_batch("ALTER TABLE recurring ADD COLUMN mkey TEXT;")?;
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS tags(id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE, color TEXT NOT NULL DEFAULT '#6366f1');
             CREATE TABLE IF NOT EXISTS txn_tags(
               bank_txn_id INTEGER NOT NULL REFERENCES bank_txns(id) ON DELETE CASCADE,
               tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
               PRIMARY KEY(bank_txn_id, tag_id));
             CREATE INDEX IF NOT EXISTS idx_txn_tags_tag ON txn_tags(tag_id);
             UPDATE ledger_accounts SET role='salary' WHERE name='Salary & Wages' AND role IS NULL
               AND entity_id IN (SELECT id FROM entities WHERE kind='household');",
        )?;
        let rows: Vec<(i64, Option<String>, String)> = conn
            .prepare("SELECT id, merchant_name, name FROM bank_txns")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, m, n) in rows {
            conn.execute("UPDATE bank_txns SET mkey=? WHERE id=?", params![crate::util::merchant_key(m.as_deref(), &n), id])?;
        }
        backfill_recurring_series(conn)?;
        conn.execute_batch("PRAGMA user_version=3")?;
    }
    if version < 4 {
        // Outbound shipping (Pirate Ship, USPS, UPS...) for products sent to customers.
        let ents: Vec<(i64, String)> = conn
            .prepare("SELECT id, kind FROM entities WHERE kind!='household'")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, kind) in ents {
            let has: Option<i64> = conn
                .query_row("SELECT id FROM ledger_accounts WHERE entity_id=? AND name='Shipping & Delivery (Outbound)'", [id], |r| r.get(0))
                .optional()?;
            if has.is_none() {
                conn.execute(
                    "INSERT INTO ledger_accounts(entity_id,number,name,type,role,tax_line,group_name) VALUES(?,'6110','Shipping & Delivery (Outbound)','expense',NULL,?,'Operations')",
                    params![id, tax_line(&kind, "other")],
                )?;
            }
        }
        conn.execute_batch("PRAGMA user_version=4")?;
    }
    if version < 5 {
        // Pass-through costs already billed on an invoice outside Ledger (QuickBooks).
        let cols: Vec<String> = conn.prepare("SELECT name FROM pragma_table_info('journal_lines')")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        if !cols.iter().any(|c| c == "billed_elsewhere") {
            conn.execute_batch("ALTER TABLE journal_lines ADD COLUMN billed_elsewhere TEXT;")?;
        }
        conn.execute_batch("PRAGMA user_version=5")?;
    }
    if version < 6 {
        // Re-linking a bank for full history: existing rows wait to be matched to the new connection's ids.
        let has = |table: &str, col: &str| -> Result<bool> {
            let cols: Vec<String> = conn.prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            Ok(cols.iter().any(|c| c == col))
        };
        if !has("bank_txns", "relink_pending")? {
            conn.execute_batch("ALTER TABLE bank_txns ADD COLUMN relink_pending INTEGER NOT NULL DEFAULT 0;")?;
        }
        if !has("plaid_items", "history_status")? {
            conn.execute_batch("ALTER TABLE plaid_items ADD COLUMN history_status TEXT;")?;
        }
        if !has("plaid_items", "history_days")? {
            // Links made in Ledger (products saved as exactly ["transactions"]) always asked for 730 days;
            // imported ones got Plaid's 90-day default.
            conn.execute_batch(
                "ALTER TABLE plaid_items ADD COLUMN history_days INTEGER;
                 UPDATE plaid_items SET history_days=730 WHERE products='[\"transactions\"]';",
            )?;
        }
        conn.execute_batch("PRAGMA user_version=6")?;
    }
    if version < 7 {
        // Discover's re-links returned only ~90 days, and everything older was wrongly
        // flagged as missing. Keep flags only inside what the new connection sent.
        conn.execute_batch(
            "UPDATE bank_txns SET flag=NULL WHERE flag='missing_after_relink' AND date < (
               SELECT MIN(o.date) FROM bank_txns o WHERE o.bank_account_id=bank_txns.bank_account_id
                 AND o.source='plaid' AND o.status!='removed' AND (o.flag IS NULL OR o.flag!='missing_after_relink'));
             PRAGMA user_version=7;",
        )?;
    }
    refresh_merchant_keys(conn)?;
    Ok(())
}

/// Keeps grouping keys current if an older build synced rows with an older
/// key format. Only touches rows whose key changed.
fn refresh_merchant_keys(conn: &Connection) -> Result<()> {
    let rows: Vec<(i64, Option<String>, String, String)> = conn
        .prepare("SELECT id, merchant_name, name, mkey FROM bank_txns")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, m, n, old) in rows {
        let k = crate::util::merchant_key(m.as_deref(), &n);
        if k != old {
            conn.execute("UPDATE bank_txns SET mkey=? WHERE id=?", params![k, id])?;
        }
    }
    Ok(())
}

/// Recurring items used to be identified only by name. Give each one the
/// account + descriptor its charges come from, and drop the ones that were
/// created by mistake (brokerage-side deposits, duplicates of the same series).
fn backfill_recurring_series(conn: &Connection) -> Result<()> {
    let items: Vec<(i64, i64, String, String, Option<i64>)> = conn
        .prepare("SELECT id, entity_id, name, kind, expected_amount FROM recurring")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, entity_id, name, kind, expected) in items {
        let linked: Option<(i64, String)> = conn
            .query_row(
                "SELECT t.bank_account_id, t.mkey FROM journal_entries e JOIN bank_txns t ON t.id=e.bank_txn_id WHERE e.recurring_id=? ORDER BY e.date DESC LIMIT 1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let ident = match linked {
            Some(l) => Some(l),
            None => conn
                .query_row(
                    // A name like "Intuit" can cover several series (subscription, payroll,
                    // payroll tax); the one whose amounts match the item wins.
                    "SELECT t.bank_account_id, t.mkey FROM bank_txns t JOIN bank_accounts b ON b.id=t.bank_account_id
                     WHERE b.entity_id=?1 AND (COALESCE(t.merchant_name, t.name)=?2 OR t.name=?2)
                     GROUP BY 1,2 ORDER BY (b.type='investment' OR b.hidden=1), abs(AVG(abs(t.amount)) - COALESCE(?3, AVG(abs(t.amount)))), COUNT(*) DESC LIMIT 1",
                    params![entity_id, name, expected],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?,
        };
        let Some((acct, mkey)) = ident else { continue };
        let bad: bool = conn.query_row("SELECT type='investment' OR hidden=1 FROM bank_accounts WHERE id=?", [acct], |r| r.get(0))?;
        let has_links: bool = conn.query_row("SELECT COUNT(*)>0 FROM journal_entries WHERE recurring_id=?", [id], |r| r.get(0))?;
        if bad && !has_links {
            conn.execute("DELETE FROM recurring WHERE id=?", [id])?;
            continue;
        }
        conn.execute("UPDATE recurring SET bank_account_id=?, mkey=? WHERE id=?", params![acct, mkey, id])?;
        if kind == "expense" {
            let money_in: bool = conn.query_row(
                "SELECT COALESCE(AVG(amount),0)<0 FROM bank_txns WHERE bank_account_id=? AND mkey=?",
                params![acct, mkey],
                |r| r.get(0),
            )?;
            if money_in {
                conn.execute("UPDATE recurring SET kind='income' WHERE id=?", [id])?;
            }
        }
    }
    // Same series added twice: keep the one with history, else the oldest.
    conn.execute(
        "DELETE FROM recurring WHERE bank_account_id IS NOT NULL AND id NOT IN (
           SELECT COALESCE(
             (SELECT r2.id FROM recurring r2 WHERE r2.bank_account_id=r.bank_account_id AND r2.mkey=r.mkey
                AND EXISTS (SELECT 1 FROM journal_entries e WHERE e.recurring_id=r2.id) ORDER BY r2.id LIMIT 1),
             MIN(r.id))
           FROM recurring r WHERE r.bank_account_id IS NOT NULL GROUP BY r.bank_account_id, r.mkey)
         AND NOT EXISTS (SELECT 1 FROM journal_entries e WHERE e.recurring_id=recurring.id)",
        [],
    )?;
    Ok(())
}

pub fn seed_chart(conn: &Connection, entity_id: i64, kind: &str, owners: &serde_json::Value) -> Result<()> {
    let defs = if kind == "household" { household_chart() } else { business_chart() };
    for d in defs {
        if let Some(only) = d.only {
            if only != kind {
                continue;
            }
        }
        let tl = if d.tax_key.is_empty() { None } else { tax_line(kind, d.tax_key) };
        conn.execute(
            "INSERT INTO ledger_accounts(entity_id,number,name,type,role,tax_line,group_name) VALUES(?,?,?,?,?,?,?)",
            params![entity_id, d.number, d.name, d.typ, d.role, tl, d.group],
        )?;
    }
    if kind == "partnership" {
        seed_partner_accounts(conn, entity_id, owners)?;
    }
    Ok(())
}

/// Capital, distributions and contributions accounts for each partner.
fn seed_partner_accounts(conn: &Connection, entity_id: i64, owners: &serde_json::Value) -> Result<()> {
    let mut names: Vec<String> = owners
        .as_array()
        .map(|a| a.iter().filter_map(|o| o["name"].as_str()).map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect())
        .unwrap_or_default();
    if names.is_empty() {
        names = vec!["Partner 1".into(), "Partner 2".into()];
    }
    for (i, name) in names.iter().enumerate().take(10) {
        for (base, label, role) in [(3000, "Partner Capital", "capital"), (3100, "Partner Distributions", "distributions"), (3200, "Partner Contributions", "contributions")] {
            conn.execute(
                "INSERT INTO ledger_accounts(entity_id,number,name,type,role,tax_line,group_name) VALUES(?,?,?,'equity',?,?,'Owner')",
                params![entity_id, (base + 10 * i).to_string(), format!("{label} – {name}"), role, tax_line("partnership", role)],
            )?;
        }
    }
    Ok(())
}

fn seed_calendar(conn: &Connection) -> Result<()> {
    let ent = |slug: &str| -> Option<i64> {
        conn.query_row("SELECT id FROM entities WHERE slug=?", [slug], |r| r.get(0)).ok()
    };
    let events: Vec<(&str, &str, Option<i64>, &str, serde_json::Value, Option<i64>)> = vec![
        ("Estimated tax payment (1040-ES)", "Federal quarterly estimate for income not covered by withholding (Schedule C, K-1 income).", ent("household"), "yearly", json!(["01-15", "04-15", "06-15", "09-15"]), None),
        ("1099-NEC to contractors and IRS", "Run the 1099 vendor report for each business.", None, "yearly", json!(["01-31"]), None),
        ("Quarterly payroll filings (verify with your payroll provider)", "Form 941 and your state's unemployment return. Annual 940, W-2/W-3 in January.", None, "yearly", json!(["01-31", "04-30", "07-31", "10-31"]), None),
        ("Send accountant the year-end packages", "Reports → Accountant package for each business, plus the household tax summary.", None, "yearly", json!(["02-01"]), None),
        ("S corporation (1120-S) and partnership (1065) returns due (or extend)", "K-1s to every owner.", None, "yearly", json!(["03-15"]), None),
        ("Form 1040 due (incl. Schedule C)", "Also the deadline for prior-year IRA contributions.", ent("household"), "yearly", json!(["04-15"]), None),
        ("Extended 1120-S / 1065 due", "Only if extensions were filed in March.", None, "yearly", json!(["09-15"]), None),
        ("Extended Form 1040 due", "Only if an extension was filed in April.", ent("household"), "yearly", json!(["10-15"]), None),
    ];
    for (title, note, entity, rule, dates, day) in events {
        conn.execute(
            "INSERT INTO calendar_events(title,note,entity_id,rule,dates,day) VALUES(?,?,?,?,?,?)",
            params![title, note, entity, rule, dates.to_string(), day],
        )?;
    }
    conn.execute(
        "INSERT INTO calendar_events(title,note,rule,day,remind_days) VALUES('Reconcile last month''s accounts','Reconcile each bank and card account against its statement.','monthly',10,3)",
        [],
    )?;
    Ok(())
}
