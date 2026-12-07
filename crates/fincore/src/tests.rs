use crate::plaid::{apply_sync, SyncPage};
use crate::*;
use rusqlite::{params, Connection};
use serde_json::{json, Value};

struct T {
    _dir: tempfile::TempDir,
    core: Core,
}

impl T {
    fn new() -> T {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path()).unwrap();
        let c = core.conn().unwrap();
        accounts::set_setting(&c, "export_dir", &json!(dir.path().join("exports").to_string_lossy())).unwrap();
        for (name, short, kind, pct, owners) in [
            ("Acme Consulting LLC", "Acme", "s_corp", 100.0, json!([{"name": "Alex Doe", "pct": 100}])),
            ("Partner Co LLC", "PartnerCo", "partnership", 50.0, json!([{"name": "Alex Doe", "pct": 50}, {"name": "Pat Roe", "pct": 50}])),
            ("Studio LLC", "Studio", "sole_prop", 100.0, json!([{"name": "Sam Doe", "pct": 100}])),
        ] {
            api::dispatch(&core, "entities.create", json!({"name": name, "short_name": short, "kind": kind, "ownership_pct": pct, "owners": owners})).unwrap();
        }
        c.execute("UPDATE entities SET books_start='2026-01-01'", []).unwrap();
        c.execute("INSERT INTO plaid_items(item_id,access_token,institution_name,created_at) VALUES('item1','tok','Chase','2026-01-01')", []).unwrap();
        T { _dir: dir, core }
    }
    fn c(&self) -> Connection {
        self.core.conn().unwrap()
    }
    fn call(&self, cmd: &str, args: Value) -> Value {
        api::dispatch(&self.core, cmd, args).unwrap_or_else(|e| panic!("{cmd} failed: {e}"))
    }
    fn call_err(&self, cmd: &str, args: Value) -> String {
        match api::dispatch(&self.core, cmd, args) {
            Ok(v) => panic!("{cmd} unexpectedly succeeded: {v}"),
            Err(e) => e.to_string(),
        }
    }
    fn ent(&self, slug: &str) -> i64 {
        self.c().query_row("SELECT id FROM entities WHERE slug=?", [slug], |r| r.get(0)).unwrap()
    }
    fn acct(&self, slug: &str, name: &str) -> i64 {
        self.c()
            .query_row("SELECT a.id FROM ledger_accounts a JOIN entities e ON e.id=a.entity_id WHERE e.slug=? AND a.name=?", params![slug, name], |r| r.get(0))
            .unwrap_or_else(|_| panic!("no account {name} in {slug}"))
    }
    fn bank(&self, pid: &str, name: &str, mask: &str, typ: &str, slug: &str, balance: f64) -> i64 {
        let c = self.c();
        c.execute(
            "INSERT INTO bank_accounts(plaid_account_id,item_id,institution,name,mask,type,subtype,balance_current) VALUES(?,?,?,?,?,?,?,?)",
            params![pid, "item1", "Chase", name, mask, typ, if typ == "credit" { "credit card" } else { "checking" }, (balance * 100.0).round() as i64],
        )
        .unwrap();
        let id = c.last_insert_rowid();
        self.call("bank_accounts.update", json!({"id": id, "entity_id": self.ent(slug)}));
        id
    }
    fn sync(&self, added: Vec<Value>, modified: Vec<Value>, removed: Vec<&str>) -> Vec<i64> {
        let mut c = self.c();
        let page = SyncPage { added, modified, removed: removed.into_iter().map(|r| json!({"transaction_id": r})).collect(), accounts: vec![], cursor: "c1".into(), update_status: None };
        apply_sync(&mut c, "item1", "Chase", page).unwrap().1
    }
    fn tid(&self, pid: &str) -> i64 {
        self.c().query_row("SELECT id FROM bank_txns WHERE plaid_txn_id=?", [pid], |r| r.get(0)).unwrap()
    }
    fn status(&self, pid: &str) -> String {
        self.c().query_row("SELECT status FROM bank_txns WHERE plaid_txn_id=?", [pid], |r| r.get(0)).unwrap()
    }
    fn balance(&self, account_id: i64) -> i64 {
        self.c().query_row("SELECT COALESCE(SUM(amount),0) FROM journal_lines WHERE account_id=?", [account_id], |r| r.get(0)).unwrap()
    }
    fn assert_books_balanced(&self) {
        let c = self.c();
        let bad: i64 = c
            .query_row("SELECT COUNT(*) FROM (SELECT entry_id, SUM(amount) s FROM journal_lines GROUP BY entry_id HAVING s!=0)", [], |r| r.get(0))
            .unwrap();
        assert_eq!(bad, 0, "every journal entry must balance");
    }
}

/// Yesterday and today: charges this recent still get a notification.
fn recent_days() -> (String, String) {
    let today = crate::util::today();
    (crate::util::fmt_date(today - chrono::Duration::days(1)), crate::util::fmt_date(today))
}

fn tx(id: &str, acct: &str, date: &str, amount: f64, name: &str) -> Value {
    json!({"transaction_id": id, "account_id": acct, "date": date, "amount": amount, "name": name, "merchant_name": name, "pending": false,
           "personal_finance_category": {"primary": "GENERAL", "detailed": "GENERAL_OTHER"}})
}

fn pending(id: &str, acct: &str, date: &str, amount: f64, name: &str) -> Value {
    let mut v = tx(id, acct, date, amount, name);
    v["pending"] = json!(true);
    v
}

fn posted_from(id: &str, pending_id: &str, acct: &str, date: &str, amount: f64, name: &str) -> Value {
    let mut v = tx(id, acct, date, amount, name);
    v["pending_transaction_id"] = json!(pending_id);
    v
}

#[test]
fn seed_creates_entities_and_charts() {
    let t = T::new();
    let ents = t.call("entities.list", json!({}));
    assert_eq!(ents.as_array().unwrap().len(), 4);
    for slug in ["household", "acme", "partnerco", "studio"] {
        let e = t.ent(slug);
        for role in ["clearing", "opening_equity", "retained"] {
            accounts::account_by_role(&t.c(), e, role).unwrap();
        }
    }
    let acme = t.ent("acme");
    accounts::account_by_role(&t.c(), acme, "officer_comp").unwrap();
    accounts::account_by_role(&t.c(), acme, "payroll_clearing").unwrap();
    assert!(accounts::account_by_role(&t.c(), t.ent("studio"), "officer_comp").is_err(), "sole props have no officer comp");
    let line: String = t.c().query_row("SELECT tax_line FROM ledger_accounts WHERE id=?", [t.acct("studio", "Contract Labor")], |r| r.get(0)).unwrap();
    assert_eq!(line, "Sch C: Contract labor");
    let line: String = t.c().query_row("SELECT tax_line FROM ledger_accounts WHERE id=?", [t.acct("acme", "Officer Compensation")], |r| r.get(0)).unwrap();
    assert_eq!(line, "1120-S: Compensation of officers");
    let pc = t.ent("partnerco");
    for name in ["Partner Capital – Alex Doe", "Partner Distributions – Pat Roe", "Partner Contributions – Pat Roe"] {
        t.acct("partnerco", name);
    }
    let line: String = t.c().query_row("SELECT tax_line FROM ledger_accounts WHERE id=?", [t.acct("partnerco", "Partner Capital – Pat Roe")], |r| r.get(0)).unwrap();
    assert_eq!(line, "1065 Sch L: Partners' capital");
    let n: i64 = t.c().query_row("SELECT COUNT(*) FROM ledger_accounts WHERE entity_id=? AND role='capital'", [pc], |r| r.get(0)).unwrap();
    assert_eq!(n, 2, "one capital account per partner");
    let cal = t.call("calendar.events", json!({}));
    assert!(cal.as_array().unwrap().len() >= 9);
}

#[test]
fn fresh_install_has_only_a_household_and_businesses_can_be_added_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path()).unwrap();
    let call = |cmd: &str, args: Value| api::dispatch(&core, cmd, args);
    let ents = call("entities.list", json!({})).unwrap();
    assert_eq!(ents.as_array().unwrap().len(), 1);
    assert_eq!(ents[0]["kind"], "household");
    assert_eq!(ents[0]["owners"], json!([]));
    let e = call("entities.create", json!({"name": "Acme Consulting LLC", "kind": "s_corp"})).unwrap();
    assert_eq!(e["slug"], "acme_consulting_llc");
    assert_eq!(e["short_name"], "Acme Consulting LLC");
    let again = call("entities.create", json!({"name": "Acme Consulting LLC", "kind": "sole_prop"})).unwrap();
    assert_eq!(again["slug"], "acme_consulting_llc_2", "slugs stay unique");
    assert!(call("entities.create", json!({"name": "X", "kind": "household"})).is_err(), "only one household");
    let id = e["id"].as_i64().unwrap();
    let c = core.conn().unwrap();
    c.execute("INSERT INTO plaid_items(item_id,access_token,institution_name,created_at) VALUES('i','tok','Bank','2026-01-01')", []).unwrap();
    c.execute("INSERT INTO bank_accounts(plaid_account_id,item_id,institution,name,mask,type) VALUES('p','i','Bank','Checking','1234','depository')", []).unwrap();
    let bank = c.last_insert_rowid();
    call("bank_accounts.update", json!({"id": bank, "entity_id": id})).unwrap();
    assert!(call("entities.delete", json!({"id": id})).unwrap_err().to_string().contains("bank accounts"));
    call("bank_accounts.update", json!({"id": bank, "entity_id": ents[0]["id"]})).unwrap();
    call("entities.delete", json!({"id": id})).unwrap();
    assert_eq!(call("entities.list", json!({})).unwrap().as_array().unwrap().len(), 2);
    let left: i64 = c.query_row("SELECT COUNT(*) FROM ledger_accounts WHERE entity_id=?", [id], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
    assert!(call("entities.delete", json!({"id": ents[0]["id"]})).is_err(), "the household stays");
}

#[test]
fn label_relabel_unlabel_expense() {
    let t = T::new();
    let card = t.bank("p-ink", "Ink", "2002", "credit", "acme", 0.0);
    t.sync(vec![tx("a1", "p-ink", "2026-03-02", 24.0, "GitHub")], vec![], vec![]);
    let id = t.tid("a1");
    let software = t.acct("acme", "Software & Subscriptions");
    let d = t.call("txns.label", json!({"txn_id": id, "kind": "expense", "splits": [{"account_id": software, "amount": 2400}], "vendor": "GitHub", "note": "monthly"}));
    assert_eq!(d["status"], "labeled");
    assert_eq!(d["entry"]["vendor_name"], "GitHub");
    let card_ledger: i64 = t.c().query_row("SELECT ledger_account_id FROM bank_accounts WHERE id=?", [card], |r| r.get(0)).unwrap();
    assert_eq!(t.balance(card_ledger), -2400, "card liability grows by the charge");
    assert_eq!(t.balance(software), 2400);
    t.assert_books_balanced();

    let cloud = t.acct("acme", "Cloud Hosting & Infrastructure");
    t.call("txns.label", json!({"txn_id": id, "kind": "expense", "splits": [{"account_id": cloud, "amount": 1400}, {"account_id": software, "amount": 1000}]}));
    assert_eq!(t.balance(software), 1000);
    assert_eq!(t.balance(cloud), 1400);
    let entries: i64 = t.c().query_row("SELECT COUNT(*) FROM journal_entries", [], |r| r.get(0)).unwrap();
    assert_eq!(entries, 1, "relabel edits the same entry");

    t.call("txns.unlabel", json!({"id": id}));
    assert_eq!(t.status("a1"), "inbox");
    assert_eq!(t.balance(cloud), 0);
    t.assert_books_balanced();
}

#[test]
fn label_validation_errors() {
    let t = T::new();
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    t.sync(vec![tx("v1", "p-chk", "2026-03-02", 50.0, "Publix")], vec![], vec![]);
    let id = t.tid("v1");
    let groceries = t.acct("household", "Groceries");
    let err = t.call_err("txns.label", json!({"txn_id": id, "kind": "expense", "splits": [{"account_id": groceries, "amount": 4000}]}));
    assert!(err.contains("add up"), "{err}");
    let biz = t.acct("acme", "Software & Subscriptions");
    let err = t.call_err("txns.label", json!({"txn_id": id, "kind": "expense", "splits": [{"account_id": biz, "amount": 5000}]}));
    assert!(err.contains("different entity"), "{err}");
    let err = t.call_err("txns.label", json!({"txn_id": id, "kind": "expense", "splits": [{"account_id": groceries, "amount": 5000, "billable": true}]}));
    assert!(err.contains("client"), "{err}");
    assert_eq!(t.status("v1"), "inbox");
}

#[test]
fn unassigned_account_must_be_assigned_first() {
    let t = T::new();
    let c = t.c();
    c.execute("INSERT INTO bank_accounts(plaid_account_id,item_id,institution,name,mask,type) VALUES('p-x','item1','Amex','Card','1000','credit')", []).unwrap();
    t.sync(vec![tx("u1", "p-x", "2026-03-02", 10.0, "Thing")], vec![], vec![]);
    let err = t.call_err("txns.label", json!({"txn_id": t.tid("u1"), "kind": "transfer"}));
    assert!(err.contains("Assign this account"), "{err}");
}

#[test]
fn matched_transfer_labels_both_sides_and_clears() {
    let t = T::new();
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    t.bank("p-sav", "Savings", "1002", "depository", "household", 0.0);
    t.bank("p-card", "Sapphire", "1003", "credit", "household", 0.0);
    t.sync(
        vec![
            tx("t1", "p-chk", "2026-03-01", 500.0, "Online Transfer to SAV ...1002"),
            tx("t2", "p-sav", "2026-03-01", -500.0, "Online Transfer from CHK ...1001"),
            tx("t3", "p-chk", "2026-03-05", 500.0, "Payment to Chase card"),
            tx("t4", "p-card", "2026-03-06", -500.0, "Payment Thank You"),
        ],
        vec![],
        vec![],
    );
    let (t1, t2, t3, t4) = (t.tid("t1"), t.tid("t2"), t.tid("t3"), t.tid("t4"));
    let cands = t.call("txns.detail", json!({"id": t1}))["match_candidates"].clone();
    assert_eq!(cands[0]["id"], json!(t2));
    let sug = t.call("txns.detail", json!({"id": t3}))["suggestion"].clone();
    assert_eq!(sug["source"], "match");
    assert_eq!(sug["match_txn_id"], json!(t4));
    assert_eq!(t.status("t3"), "inbox", "a suggestion never labels anything by itself");

    t.call("txns.label", json!({"txn_id": t1, "kind": "transfer", "match_txn_id": t2}));
    assert_eq!(t.status("t2"), "labeled", "matching a same-entity transfer labels the other side");
    t.call("txns.label", json!({"txn_id": t3, "kind": "transfer", "match_txn_id": t4}));
    let clearing = accounts::account_by_role(&t.c(), t.ent("household"), "clearing").unwrap();
    assert_eq!(t.balance(clearing), 0, "matched transfers net to zero in transit");
    let g1: Option<String> = t.c().query_row("SELECT match_group FROM bank_txns WHERE id=?", [t1], |r| r.get(0)).unwrap();
    let g2: Option<String> = t.c().query_row("SELECT match_group FROM bank_txns WHERE id=?", [t2], |r| r.get(0)).unwrap();
    assert!(g1.is_some() && g1 == g2);
    assert_eq!(t.call("txns.unmatched_transfers", json!({})).as_array().unwrap().len(), 0);
    t.call("txns.unmatch", json!({"id": t1}));
    assert_eq!(t.call("txns.unmatched_transfers", json!({})).as_array().unwrap().len(), 2);
    t.assert_books_balanced();
}

#[test]
fn cross_entity_owner_draw() {
    let t = T::new();
    t.bank("p-bft", "BUS CHK", "2001", "depository", "acme", 0.0);
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    t.sync(vec![tx("d1", "p-bft", "2026-04-01", 3000.0, "Transfer to CHK 1001"), tx("d2", "p-chk", "2026-04-01", -3000.0, "Transfer from CHK 2001")], vec![], vec![]);
    let dist = t.acct("acme", "Shareholder Distributions");
    t.call("txns.label", json!({"txn_id": t.tid("d1"), "kind": "owner", "splits": [{"account_id": dist, "amount": 300000}], "match_txn_id": t.tid("d2")}));
    assert_eq!(t.status("d2"), "labeled", "household side becomes the matching owner draw");
    let d2 = t.call("txns.detail", json!({"id": t.tid("d2")}));
    assert_eq!(d2["matched_with"].as_array().unwrap().len(), 1);
    assert_eq!(d2["kind"], "owner");
    assert_eq!(t.balance(t.acct("household", "Business Distributions")), -300000);
    let eq = t.call("reports.equity", json!({"entity_id": t.ent("acme"), "start": "2026-01-01", "end": "2026-12-31"}));
    assert_eq!(eq["totals"]["Shareholder Distributions"], json!(-300000));
}

#[test]
fn pending_label_carries_to_posted() {
    let t = T::new();
    let (d1, d2) = recent_days();
    t.bank("p-card", "Sapphire", "1003", "credit", "household", 0.0);
    let new = t.sync(vec![pending("p1", "p-card", &d1, 40.0, "Cafe")], vec![], vec![]);
    assert_eq!(new.len(), 1);
    let restaurants = t.acct("household", "Restaurants & Coffee");
    t.call("txns.label", json!({"txn_id": t.tid("p1"), "kind": "expense", "splits": [{"account_id": restaurants, "amount": 4000}]}));
    // Posted with a tip: amount changes.
    let new = t.sync(vec![posted_from("q1", "p1", "p-card", &d2, 48.0, "Cafe")], vec![], vec!["p1"]);
    assert!(new.is_empty(), "posting a labeled pending charge doesn't create inbox work");
    assert_eq!(t.status("q1"), "labeled");
    assert_eq!(t.status("p1"), "removed");
    assert_eq!(t.balance(restaurants), 4800, "single-category label follows the new amount");
    let flag: Option<String> = t.c().query_row("SELECT flag FROM bank_txns WHERE plaid_txn_id='q1'", [], |r| r.get(0)).unwrap();
    assert_eq!(flag.as_deref(), Some("amount_changed"));
    let date: String = t.c().query_row("SELECT e.date FROM journal_entries e JOIN bank_txns b ON b.id=e.bank_txn_id WHERE b.plaid_txn_id='q1'", [], |r| r.get(0)).unwrap();
    assert_eq!(date, d2);
    t.assert_books_balanced();
}

#[test]
fn unlabeled_pending_posting_does_not_renotify() {
    let t = T::new();
    let (d1, d2) = recent_days();
    t.bank("p-card", "Sapphire", "1003", "credit", "household", 0.0);
    t.sync(vec![pending("p1", "p-card", &d1, 40.0, "Cafe")], vec![], vec![]);
    let notes = api::take_new_txn_notifications(&t.core).unwrap();
    assert_eq!(notes.len(), 1);
    assert!(notes[0].0.contains("$40.00"), "{:?}", notes);
    t.sync(vec![posted_from("q1", "p1", "p-card", &d2, 40.0, "Cafe")], vec![], vec!["p1"]);
    assert!(api::take_new_txn_notifications(&t.core).unwrap().is_empty());
    assert_eq!(t.status("q1"), "inbox");
}

#[test]
fn bank_removal_deletes_entry_and_split_amount_change_goes_to_suspense() {
    let t = T::new();
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    t.sync(vec![tx("r1", "p-chk", "2026-05-01", 20.0, "Dup"), tx("r2", "p-chk", "2026-05-03", 100.0, "Target")], vec![], vec![]);
    let misc = t.acct("household", "Miscellaneous");
    let home = t.acct("household", "Household Supplies");
    t.call("txns.label", json!({"txn_id": t.tid("r1"), "kind": "expense", "splits": [{"account_id": misc, "amount": 2000}]}));
    t.call("txns.label", json!({"txn_id": t.tid("r2"), "kind": "expense", "splits": [{"account_id": misc, "amount": 6000}, {"account_id": home, "amount": 4000}]}));
    t.sync(vec![], vec![tx("r2", "p-chk", "2026-05-03", 110.0, "Target")], vec!["r1"]);
    assert_eq!(t.status("r1"), "removed");
    assert_eq!(t.balance(misc), 6000);
    let suspense = accounts::account_by_role(&t.c(), t.ent("household"), "suspense").unwrap();
    assert_eq!(t.balance(suspense), 1000);
    t.assert_books_balanced();
}

#[test]
fn period_lock_and_books_start() {
    let t = T::new();
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    t.sync(vec![tx("l1", "p-chk", "2026-02-10", 10.0, "Old"), tx("l0", "p-chk", "2025-12-30", 10.0, "Before")], vec![], vec![]);
    let misc = t.acct("household", "Miscellaneous");
    let err = t.call_err("txns.label", json!({"txn_id": t.tid("l0"), "kind": "expense", "splits": [{"account_id": misc, "amount": 1000}]}));
    assert!(err.contains("books start"), "{err}");
    let counts = t.call("txns.counts", json!({}));
    assert_eq!(counts["total"], 1);
    assert_eq!(counts["backlog"], 1);
    t.call("txns.label", json!({"txn_id": t.tid("l1"), "kind": "expense", "splits": [{"account_id": misc, "amount": 1000}]}));
    t.call("entities.update", json!({"id": t.ent("household"), "locked_through": "2026-02-28"}));
    let err = t.call_err("txns.unlabel", json!({"id": t.tid("l1")}));
    assert!(err.contains("locked"), "{err}");
    let err = t.call_err("txns.label", json!({"txn_id": t.tid("l1"), "kind": "expense", "splits": [{"account_id": t.acct("household", "Groceries"), "amount": 1000}]}));
    assert!(err.contains("locked"), "{err}");
    let err = t.call_err("entities.update", json!({"id": t.ent("household"), "books_start": "2026-03-01"}));
    assert!(err.contains("before"), "{err}");
}

#[test]
fn invoice_lifecycle_with_passthrough() {
    let t = T::new();
    let acme = t.ent("acme");
    t.bank("p-ink", "Ink", "2002", "credit", "acme", 0.0);
    t.bank("p-bft", "BUS CHK", "2001", "depository", "acme", 0.0);
    t.sync(vec![tx("v1", "p-ink", "2026-06-03", 120.0, "Vercel"), tx("v2", "p-ink", "2026-06-10", 30.0, "Builder.io"), tx("pay", "p-bft", "2026-07-20", -5100.0, "ACH NORTHWIND")], vec![], vec![]);
    let client = t.call("clients.save", json!({"entity_id": acme, "name": "Northwind LLC", "email": "ap@northwind.example", "terms_days": 30}));
    let cid = client["id"].as_i64().unwrap();
    let hosting = t.acct("acme", "Cloud Hosting & Infrastructure");
    t.call("txns.label", json!({"txn_id": t.tid("v1"), "kind": "expense", "splits": [{"account_id": hosting, "amount": 12000, "client_id": cid, "billable": true}]}));
    t.call("txns.label", json!({"txn_id": t.tid("v2"), "kind": "expense", "splits": [{"account_id": hosting, "amount": 3000, "client_id": cid, "billable": true}]}));
    let unbilled = t.call("clients.unbilled", json!({"client_id": cid}));
    assert_eq!(unbilled.as_array().unwrap().len(), 2);

    let lines = json!([
        {"kind": "service", "description": "Development – June", "quantity": 40, "unit_price": 12500},
        {"kind": "passthrough", "source_line_id": unbilled[0]["line_id"]},
        {"kind": "passthrough", "source_line_id": unbilled[1]["line_id"]},
    ]);
    let inv = t.call("invoices.save", json!({"entity_id": acme, "client_id": cid, "issue_date": "2026-07-01", "lines": lines}));
    let iid = inv["id"].as_i64().unwrap();
    assert_eq!(inv["number"], "1001");
    assert_eq!(inv["due_date"], "2026-07-31");
    assert_eq!(inv["total"], json!(500000 + 15000));
    assert_eq!(t.call("clients.unbilled", json!({"client_id": cid})).as_array().unwrap().len(), 0, "billed costs leave the unbilled list");

    // Billed lines are protected from edits that would orphan the invoice line.
    let err = t.call_err("txns.label", json!({"txn_id": t.tid("v1"), "kind": "expense", "splits": [{"account_id": hosting, "amount": 12000}]}));
    assert!(err.contains("invoice 1001"), "{err}");
    let err = t.call_err("txns.unlabel", json!({"id": t.tid("v1")}));
    assert!(err.contains("invoice 1001"), "{err}");
    // Same client/amount relabel keeps the link.
    let sw = t.acct("acme", "Software & Subscriptions");
    t.call("txns.label", json!({"txn_id": t.tid("v1"), "kind": "expense", "splits": [{"account_id": sw, "amount": 12000, "client_id": cid, "billable": true}]}));
    assert_eq!(t.call("invoices.get", json!({"id": iid}))["lines"].as_array().unwrap().iter().filter(|l| !l["source_line_id"].is_null()).count(), 2);

    let err = t.call_err("invoices.set_status", json!({"id": iid, "status": "paid_typo"}));
    assert!(err.contains("Unknown"));
    let sent = t.call("invoices.set_status", json!({"id": iid, "status": "sent", "date": "2026-07-01"}));
    assert_eq!(sent["status"], "sent");

    // Deposit amount mismatch is refused with a helpful message.
    let err = t.call_err("txns.label", json!({"txn_id": t.tid("pay"), "kind": "invoice_payment", "invoice_id": iid}));
    assert!(err.contains("totals"), "{err}");
    t.sync(vec![], vec![tx("pay", "p-bft", "2026-07-20", -5150.0, "ACH NORTHWIND")], vec![]);
    let detail = t.call("txns.detail", json!({"id": t.tid("pay")}));
    assert_eq!(detail["open_invoices"][0]["exact"], json!(true));
    let paid = t.call("txns.label", json!({"txn_id": t.tid("pay"), "kind": "invoice_payment", "invoice_id": iid}));
    assert_eq!(paid["entry"]["invoice_number"], "1001");
    let inv = t.call("invoices.get", json!({"id": iid}));
    assert_eq!(inv["status"], "paid");
    assert_eq!(inv["paid_at"], "2026-07-20");
    assert_eq!(t.balance(t.acct("acme", "Services Revenue")), -500000);
    assert_eq!(t.balance(t.acct("acme", "Billable Expense Income")), -15000);

    let err = t.call_err("invoices.save", json!({"id": iid, "entity_id": acme, "client_id": cid, "lines": []}));
    assert!(err.contains("paid"), "{err}");
    t.call("txns.unlabel", json!({"id": t.tid("pay")}));
    assert_eq!(t.call("invoices.get", json!({"id": iid}))["status"], "sent", "removing the payment reopens the invoice");

    t.call("invoices.set_status", json!({"id": iid, "status": "void"}));
    assert_eq!(t.call("clients.unbilled", json!({"client_id": cid})).as_array().unwrap().len(), 2, "voiding frees pass-through costs");
    let inv2 = t.call("invoices.save", json!({"entity_id": acme, "client_id": cid, "lines": [{"kind": "service", "description": "x", "unit_price": 100}]}));
    assert_eq!(inv2["number"], "1002");
    t.call("invoices.delete", json!({"id": inv2["id"]}));
    t.assert_books_balanced();
}

#[test]
fn relinking_a_bank_merges_full_history_into_labeled_rows() {
    let t = T::new();
    let acme = t.ent("acme");
    let bank = t.bank("p-chk", "BUS CHK", "2001", "depository", "acme", 1000.0);
    t.sync(
        vec![
            tx("o-vercel", "p-chk", "2026-05-01", 30.0, "VERCEL INC."),
            tx("o-builder", "p-chk", "2026-05-05", 449.0, "BUILDER.IO"),
            pending("o-amzn", "p-chk", "2026-10-08", 25.0, "AMAZON MKTPL"),
            tx("o-ach", "p-chk", "2026-06-10", 55.0, "ORIG CO NAME:OLD DESCRIPTOR"),
            tx("o-gone", "p-chk", "2026-07-01", 12.0, "ONLY IN OLD LINK"),
            pending("o-stale", "p-chk", "2026-10-09", 7.0, "STALE PENDING"),
            tx("o-early", "p-chk", "2026-01-05", 9.0, "OLDER THAN THE NEW LINK REACHES"),
        ],
        vec![],
        vec![],
    );
    let cid = t.call("clients.save", json!({"entity_id": acme, "name": "Northwind LLC"}))["id"].as_i64().unwrap();
    let sw = t.acct("acme", "Software & Subscriptions");
    t.call("txns.label", json!({"txn_id": t.tid("o-vercel"), "kind": "expense", "splits": [{"account_id": sw, "amount": 3000, "client_id": cid, "billable": true}]}));
    t.call("txns.label", json!({"txn_id": t.tid("o-builder"), "kind": "expense", "splits": [{"account_id": sw, "amount": 44900}]}));
    t.call("txns.label", json!({"txn_id": t.tid("o-amzn"), "kind": "expense", "splits": [{"account_id": sw, "amount": 2500}]}));
    let (vercel, builder, amzn, ach, gone, stale, early) = (t.tid("o-vercel"), t.tid("o-builder"), t.tid("o-amzn"), t.tid("o-ach"), t.tid("o-gone"), t.tid("o-stale"), t.tid("o-early"));

    let mut c = t.c();
    c.execute("UPDATE plaid_items SET institution_id='ins_56' WHERE item_id='item1'", []).unwrap();
    c.execute("INSERT INTO plaid_items(item_id,access_token,institution_id,institution_name,created_at) VALUES('item2','tok2','ins_56','Chase','2026-10-10')", []).unwrap();
    let adopted = crate::plaid::adopt_accounts(
        &mut c,
        "item2",
        "Chase",
        Some("ins_56"),
        &[json!({"account_id": "n-chk", "mask": "2001", "type": "depository", "subtype": "checking"}), json!({"account_id": "n-sav", "mask": "9999", "type": "depository", "subtype": "savings"})],
    )
    .unwrap();
    assert_eq!(adopted["moved"].as_array().unwrap().len(), 1);
    assert_eq!(adopted["emptied_items"], json!(["item1"]), "the old connection has nothing left");
    let (pid, item): (String, String) = c.query_row("SELECT plaid_account_id, item_id FROM bank_accounts WHERE id=?", [bank], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((pid.as_str(), item.as_str()), ("n-chk", "item2"));

    let page = |added: Vec<Value>, status: &str| SyncPage { added, modified: vec![], removed: vec![], accounts: vec![], cursor: "n1".into(), update_status: Some(status.into()) };
    let (stats, new_ids) = apply_sync(
        &mut c,
        "item2",
        "Chase",
        page(
            vec![
                tx("n-jan", "n-chk", "2026-01-15", 30.0, "VERCEL INC."),
                tx("n-vercel", "n-chk", "2026-05-01", 30.0, "VERCEL INC."),
                tx("n-builder", "n-chk", "2026-05-06", 449.0, "Builder.io"),
                pending("n-amzn", "n-chk", "2026-10-08", 25.0, "AMAZON MKTPL"),
                tx("n-ach", "n-chk", "2026-06-10", 55.0, "ORIG CO NAME:NEW DESCRIPTOR"),
            ],
            "INITIAL_UPDATE_COMPLETE",
        ),
    )
    .unwrap();
    assert_eq!((stats.0, stats.3), (1, 4), "one new row (January), four matched");
    assert!(new_ids.is_empty(), "history isn't announced");
    let notified: Option<String> = c.query_row("SELECT notified_at FROM bank_txns WHERE plaid_txn_id='n-jan'", [], |r| r.get(0)).unwrap();
    assert!(notified.is_some());
    assert_eq!(t.tid("n-vercel"), vercel);
    assert_eq!(t.tid("n-builder"), builder, "same merchant a day apart");
    assert_eq!(t.tid("n-amzn"), amzn);
    assert_eq!(t.tid("n-ach"), ach, "the only same-day, same-amount pair");
    let name: String = c.query_row("SELECT name FROM bank_txns WHERE id=?", [ach], |r| r.get(0)).unwrap();
    assert_eq!(name, "ORIG CO NAME:OLD DESCRIPTOR", "descriptions stay, so recurring series keep working");
    assert_eq!(t.status("n-vercel"), "labeled");
    assert_eq!(t.call("clients.unbilled", json!({"client_id": cid})).as_array().unwrap().len(), 1, "billable label survives");
    let waiting: i64 = c.query_row("SELECT COUNT(*) FROM bank_txns WHERE relink_pending=1", [], |r| r.get(0)).unwrap();
    assert_eq!(waiting, 3, "the rest wait for Plaid's full history");

    apply_sync(&mut c, "item2", "Chase", page(vec![], "HISTORICAL_UPDATE_COMPLETE")).unwrap();
    let row = |id: i64| c.query_row("SELECT status, flag, relink_pending FROM bank_txns WHERE id=?", [id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)?))).unwrap();
    assert_eq!(row(stale), ("removed".into(), None, 0), "a stale pending charge is dropped");
    assert_eq!(row(gone), ("inbox".into(), Some("missing_after_relink".into()), 0), "a posted one is kept and flagged");
    assert_eq!(row(early), ("inbox".into(), None, 0), "older than anything the new link sent: kept, not flagged (Discover only shares ~90 days)");
    let flagged = t.call("txns.list", json!({"view": "flagged"}));
    assert_eq!(flagged["rows"].as_array().unwrap().len(), 1);
    let items = t.call("plaid.items", json!({}));
    assert_eq!(items[1]["history_status"], "HISTORICAL_UPDATE_COMPLETE");
    assert_eq!(items[1]["relink_missing"], json!(1));
    assert_eq!(items[1]["earliest"], "2026-01-05");

    // The pending charge posts under the new connection and keeps its label.
    apply_sync(&mut c, "item2", "Chase", page(vec![posted_from("n-amzn-posted", "n-amzn", "n-chk", "2026-10-09", 25.0, "AMAZON MKTPL")], "HISTORICAL_UPDATE_COMPLETE")).unwrap();
    assert_eq!(t.status("n-amzn-posted"), "labeled");
    assert_eq!(t.status("n-amzn"), "removed");
    t.assert_books_balanced();
}

#[test]
fn costs_billed_outside_ledger_leave_the_unbilled_list() {
    let t = T::new();
    let acme = t.ent("acme");
    t.bank("p-ink", "Ink", "2002", "credit", "acme", 0.0);
    t.sync(vec![tx("c1", "p-ink", "2026-06-23", 100.0, "Cursor Usage"), tx("c2", "p-ink", "2026-07-05", 200.0, "Cursor")], vec![], vec![]);
    let cid = t.call("clients.save", json!({"entity_id": acme, "name": "Partner Co LLC"}))["id"].as_i64().unwrap();
    let ai = t.acct("acme", "Software & Subscriptions");
    for (id, amt) in [("c1", 10000), ("c2", 20000)] {
        t.call("txns.label", json!({"txn_id": t.tid(id), "kind": "expense", "splits": [{"account_id": ai, "amount": amt, "client_id": cid, "billable": true}]}));
    }
    let unbilled = t.call("clients.unbilled", json!({"client_id": cid}));
    let old = unbilled[0]["line_id"].as_i64().unwrap();
    assert_eq!(unbilled[0]["date"], "2026-06-23");

    let err = t.call_err("clients.set_billed_elsewhere", json!({"line_ids": [old], "note": " "}));
    assert!(err.contains("where"), "{err}");
    t.call("clients.set_billed_elsewhere", json!({"line_ids": [old], "note": "QuickBooks"}));
    let unbilled = t.call("clients.unbilled", json!({"client_id": cid}));
    assert_eq!(unbilled.as_array().unwrap().len(), 1);
    assert_eq!(unbilled[0]["date"], "2026-07-05");
    let elsewhere = t.call("clients.billed_elsewhere", json!({"client_id": cid}));
    assert_eq!(elsewhere[0]["billed_elsewhere"], "QuickBooks");
    let client = t.call("clients.list", json!({"entity_id": acme}));
    assert_eq!(client[0]["unbilled_total"], json!(20000));
    assert_eq!(t.call("dashboard", json!({}))["unbilled_total"], json!(20000));

    let err = t.call_err("invoices.save", json!({"entity_id": acme, "client_id": cid, "lines": [{"kind": "passthrough", "source_line_id": old}]}));
    assert!(err.contains("already billed"), "{err}");

    // Relabeling with the same client and amount keeps the mark; the new line id carries it.
    let hosting = t.acct("acme", "Cloud Hosting & Infrastructure");
    t.call("txns.label", json!({"txn_id": t.tid("c1"), "kind": "expense", "splits": [{"account_id": hosting, "amount": 10000, "client_id": cid, "billable": true}]}));
    let elsewhere = t.call("clients.billed_elsewhere", json!({"client_id": cid}));
    assert_eq!(elsewhere.as_array().unwrap().len(), 1);
    let relabeled = elsewhere[0]["line_id"].as_i64().unwrap();
    assert_eq!(t.call("clients.unbilled", json!({"client_id": cid})).as_array().unwrap().len(), 1);

    // A cost on a Ledger invoice can't also be marked as billed elsewhere.
    let new = t.call("clients.unbilled", json!({"client_id": cid}))[0]["line_id"].as_i64().unwrap();
    let inv = t.call("invoices.save", json!({"entity_id": acme, "client_id": cid, "lines": [{"kind": "passthrough", "source_line_id": new}]}));
    let err = t.call_err("clients.set_billed_elsewhere", json!({"line_ids": [new], "note": "QuickBooks"}));
    assert!(err.contains(&format!("invoice {}", inv["number"].as_str().unwrap())), "{err}");

    t.call("clients.set_billed_elsewhere", json!({"line_ids": [relabeled], "note": null}));
    assert_eq!(t.call("clients.billed_elsewhere", json!({"client_id": cid})).as_array().unwrap().len(), 0);
    assert_eq!(t.call("clients.unbilled", json!({"client_id": cid}))[0]["line_id"], json!(relabeled), "undo puts it back on the unbilled list");
    t.assert_books_balanced();
}

#[test]
fn opening_balances_make_books_match_bank() {
    let t = T::new();
    let hh = t.ent("household");
    // Bank says $1,000 today in checking, card owes $250.
    t.bank("p-chk", "Checking", "1001", "depository", "household", 1000.0);
    t.bank("p-card", "Sapphire", "1003", "credit", "household", 250.0);
    t.sync(
        vec![
            tx("o1", "p-chk", "2026-02-01", -2000.0, "Payroll"),
            tx("o2", "p-chk", "2026-02-03", 300.0, "Rent"),
            tx("o3", "p-card", "2026-02-04", 250.0, "Groceries"),
            pending("o4", "p-chk", "2026-02-05", 15.0, "Pending coffee"),
        ],
        vec![],
        vec![],
    );
    let sug = t.call("entries.opening_suggest", json!({"entity_id": hh}));
    let chk = sug["accounts"].as_array().unwrap().iter().find(|a| a["name"].as_str().unwrap().contains("1001")).unwrap().clone();
    assert_eq!(chk["opening"], json!(100000 - 200000 + 30000), "opening = today's balance minus everything since start (pending excluded)");
    t.call("entries.opening_set", json!({"entity_id": hh}));
    t.call("entries.opening_set", json!({"entity_id": hh}));
    let n: i64 = t.c().query_row("SELECT COUNT(*) FROM journal_entries WHERE source='opening'", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1, "re-running replaces the opening entry");

    let check = t.call("reports.bank_check", json!({}));
    for r in check.as_array().unwrap() {
        assert_eq!(r["difference"], json!(0), "unlabeled transactions are accounted for: {r}");
    }
    t.call("txns.label", json!({"txn_id": t.tid("o1"), "kind": "income", "splits": [{"account_id": t.acct("household", "Salary & Wages"), "amount": -200000}]}));
    t.call("txns.label", json!({"txn_id": t.tid("o2"), "kind": "expense", "splits": [{"account_id": t.acct("household", "Rent"), "amount": 30000}]}));
    t.call("txns.label", json!({"txn_id": t.tid("o3"), "kind": "expense", "splits": [{"account_id": t.acct("household", "Groceries"), "amount": 25000}]}));
    t.call("txns.label", json!({"txn_id": t.tid("o4"), "kind": "expense", "splits": [{"account_id": t.acct("household", "Restaurants & Coffee"), "amount": 1500}]}));
    let check = t.call("reports.bank_check", json!({}));
    for r in check.as_array().unwrap() {
        assert_eq!(r["difference"], json!(0), "{r}");
        assert_eq!(r["unlabeled_count"], json!(0));
    }
    let bs = t.call("reports.balance_sheet", json!({"entity_id": hh, "as_of": "2026-12-31"}));
    assert_eq!(bs["balanced"], json!(true), "{bs}");
    let tb = t.call("reports.trial_balance", json!({"entity_id": hh, "as_of": "2026-12-31"}));
    assert_eq!(tb["balanced"], json!(true));
}

#[test]
fn reports_balance_across_years() {
    let t = T::new();
    let acme = t.ent("acme");
    t.call("entities.update", json!({"id": acme, "books_start": "2025-01-01"}));
    t.bank("p-bft", "BUS CHK", "2001", "depository", "acme", 0.0);
    t.sync(
        vec![
            tx("y1", "p-bft", "2025-06-01", -10000.0, "Client A"),
            tx("y2", "p-bft", "2025-07-01", 2000.0, "AWS"),
            tx("y3", "p-bft", "2026-02-01", -8000.0, "Client A"),
            tx("y4", "p-bft", "2026-02-05", 500.0, "Fees"),
            tx("y5", "p-bft", "2026-03-01", 4000.0, "Owner draw"),
        ],
        vec![],
        vec![],
    );
    let svc = t.acct("acme", "Services Revenue");
    let cloud = t.acct("acme", "Cloud Hosting & Infrastructure");
    let fees = t.acct("acme", "Bank Fees");
    let dist = t.acct("acme", "Shareholder Distributions");
    t.call("txns.label", json!({"txn_id": t.tid("y1"), "kind": "income", "splits": [{"account_id": svc, "amount": -1000000}]}));
    t.call("txns.label", json!({"txn_id": t.tid("y2"), "kind": "expense", "splits": [{"account_id": cloud, "amount": 200000}]}));
    t.call("txns.label", json!({"txn_id": t.tid("y3"), "kind": "income", "splits": [{"account_id": svc, "amount": -800000}]}));
    t.call("txns.label", json!({"txn_id": t.tid("y4"), "kind": "expense", "splits": [{"account_id": fees, "amount": 50000}]}));
    t.call("txns.label", json!({"txn_id": t.tid("y5"), "kind": "owner", "splits": [{"account_id": dist, "amount": 400000}]}));

    let p = t.call("reports.pnl", json!({"entity_id": acme, "start": "2026-01-01", "end": "2026-12-31", "monthly": true, "compare": true}));
    assert_eq!(p["totals"]["income"]["amount"], json!(800000));
    assert_eq!(p["totals"]["net_income"]["amount"], json!(750000));
    assert_eq!(p["totals"]["net_income"]["prior"], json!(800000));
    assert_eq!(p["months"].as_array().unwrap().len(), 12);
    assert_eq!(p["totals"]["net_income"]["months"][1], json!(750000));

    let bs = t.call("reports.balance_sheet", json!({"entity_id": acme, "as_of": "2026-12-31"}));
    assert_eq!(bs["balanced"], json!(true), "{bs}");
    let re = bs["equity"].as_array().unwrap().iter().find(|r| r["name"] == "Retained Earnings").unwrap().clone();
    assert_eq!(re["amount"], json!(800000), "2025 profit closes to retained earnings");
    assert_eq!(bs["totals"]["assets"], json!(1000000 - 200000 + 800000 - 50000 - 400000));

    let tb = t.call("reports.trial_balance", json!({"entity_id": acme, "as_of": "2026-12-31"}));
    assert_eq!(tb["balanced"], json!(true));
    let rows = tb["rows"].as_array().unwrap();
    assert!(rows.iter().all(|r| r["name"] != "Cloud Hosting & Infrastructure"), "prior-year expenses are closed out of the TB");

    let gl = t.call("reports.general_ledger", json!({"entity_id": acme, "start": "2026-01-01", "end": "2026-12-31"}));
    let bank = gl["accounts"].as_array().unwrap().iter().find(|a| a["name"].as_str().unwrap().contains("2001")).unwrap().clone();
    assert_eq!(bank["opening"], json!(800000));
    assert_eq!(bank["closing"], json!(800000 + 800000 - 50000 - 400000));
}

#[test]
fn reconciliation_flow() {
    let t = T::new();
    let hh = t.ent("household");
    t.bank("p-card", "Sapphire", "1003", "credit", "household", 0.0);
    t.sync(vec![tx("c1", "p-card", "2026-03-03", 100.0, "A"), tx("c2", "p-card", "2026-03-10", 50.0, "B"), tx("c3", "p-card", "2026-04-02", 70.0, "C")], vec![], vec![]);
    let misc = t.acct("household", "Miscellaneous");
    for (p, a) in [("c1", 10000), ("c2", 5000), ("c3", 7000)] {
        t.call("txns.label", json!({"txn_id": t.tid(p), "kind": "expense", "splits": [{"account_id": misc, "amount": a}]}));
    }
    let accts = t.call("recon.accounts", json!({"entity_id": hh}));
    let aid = accts[0]["account_id"].as_i64().unwrap();
    assert_eq!(accts[0]["book_balance"], json!(22000), "cards show what's owed as positive");
    let r = t.call("recon.start", json!({"account_id": aid, "statement_date": "2026-03-31", "statement_balance": 15000}));
    let rid = r["id"].as_i64().unwrap();
    assert_eq!(r["lines"].as_array().unwrap().len(), 2, "only lines through the statement date");
    assert_eq!(r["difference"], json!(15000));
    let err = t.call_err("recon.finish", json!({"id": rid}));
    assert!(err.contains("off"), "{err}");
    let ids: Vec<i64> = r["lines"].as_array().unwrap().iter().map(|l| l["line_id"].as_i64().unwrap()).collect();
    let r = t.call("recon.toggle", json!({"id": rid, "line_ids": ids, "cleared": true}));
    assert_eq!(r["difference"], json!(0));
    t.call("recon.finish", json!({"id": rid}));
    let err = t.call_err("txns.unlabel", json!({"id": t.tid("c1")}));
    assert!(err.contains("reconciliation"), "{err}");
    // Relabeling a reconciled charge keeps it cleared.
    t.call("txns.label", json!({"txn_id": t.tid("c1"), "kind": "expense", "splits": [{"account_id": t.acct("household", "Groceries"), "amount": 10000}]}));
    let r2 = t.call("recon.start", json!({"account_id": aid, "statement_date": "2026-04-30", "statement_balance": 22000}));
    assert_eq!(r2["beginning_balance"], json!(15000));
    assert_eq!(r2["lines"].as_array().unwrap().len(), 1);
    let err = t.call_err("recon.start", json!({"account_id": aid, "statement_date": "2026-03-15", "statement_balance": 1}));
    assert!(err.contains("already reconciled"), "{err}");
    let err = t.call_err("recon.reopen", json!({"id": rid}));
    assert!(err.contains("in progress"), "{err}");
    t.call("recon.discard", json!({"id": r2["id"]}));
    t.call("recon.reopen", json!({"id": rid}));
    t.call("txns.unlabel", json!({"id": t.tid("c1")}));
    let summary = t.call("reports.recon_summary", json!({"entity_id": hh, "year": 2026}));
    assert_eq!(summary[0]["months"][2]["book_balance"], json!(5000));
}

#[test]
fn payroll_run_and_gusto_debits_clear() {
    let t = T::new();
    let acme = t.ent("acme");
    t.bank("p-bft", "BUS CHK", "2001", "depository", "acme", 0.0);
    // Gusto debits net pay + all taxes = gross wages + employer taxes.
    t.sync(vec![tx("g1", "p-bft", "2026-03-15", 1500.0, "GUSTO NET 1234"), tx("g2", "p-bft", "2026-03-15", 600.0, "GUSTO TAX 1234")], vec![], vec![]);
    t.call("entries.payroll", json!({"entity_id": acme, "date": "2026-03-15", "gross_wages": 200000, "employer_taxes": 10000, "officer": true}));
    t.call("txns.label", json!({"txn_id": t.tid("g1"), "kind": "payroll"}));
    t.call("txns.label", json!({"txn_id": t.tid("g2"), "kind": "payroll"}));
    let pay = t.call("reports.payroll", json!({"entity_id": acme, "year": 2026}));
    assert_eq!(pay["quarters"][0]["officer_comp"], json!(200000));
    assert_eq!(pay["quarters"][0]["payroll_taxes"], json!(10000));
    assert_eq!(pay["clearing_balance"], json!(0), "payroll clearing nets to zero once Gusto's debits are labeled");
    let err = t.call_err("entries.payroll", json!({"entity_id": t.ent("studio"), "date": "2026-03-15", "gross_wages": 100}));
    assert!(err.contains("officer_comp"), "{err}");
    t.assert_books_balanced();
}

#[test]
fn manual_entries_validate_and_lock() {
    let t = T::new();
    let acme = t.ent("acme");
    let eq = t.acct("acme", "Opening Balance Equity");
    let fa = t.acct("acme", "Computer & Equipment");
    let err = t.call_err("entries.save", json!({"entity_id": acme, "date": "2026-12-31", "lines": [{"account_id": fa, "debit": 100}, {"account_id": eq, "credit": 90}]}));
    assert!(err.contains("differ"), "{err}");
    let e = t.call("entries.save", json!({"entity_id": acme, "date": "2026-12-31", "memo": "CPA AJE 1", "lines": [{"account_id": fa, "debit": 250000}, {"account_id": eq, "credit": 250000}]}));
    let fixed = t.call("reports.fixed_assets", json!({"entity_id": acme, "year": 2026}));
    assert_eq!(fixed[0]["cost"], json!(250000));
    t.call("entities.update", json!({"id": acme, "locked_through": "2026-12-31"}));
    let err = t.call_err("entries.delete", json!({"id": e["id"]}));
    assert!(err.contains("locked"), "{err}");
    let other = t.acct("household", "Rent");
    let err = t.call_err("entries.save", json!({"entity_id": acme, "date": "2027-01-02", "lines": [{"account_id": fa, "debit": 1}, {"account_id": other, "credit": 1}]}));
    assert!(err.contains("same entity"), "{err}");
}

#[test]
fn suggestions_from_history_are_never_auto_applied() {
    let t = T::new();
    t.bank("p-ink", "Ink", "2002", "credit", "acme", 0.0);
    t.sync(vec![tx("h1", "p-ink", "2026-01-05", 24.0, "GitHub")], vec![], vec![]);
    let sw = t.acct("acme", "Software & Subscriptions");
    t.call("txns.label", json!({"txn_id": t.tid("h1"), "kind": "expense", "splits": [{"account_id": sw, "amount": 2400}], "vendor": "GitHub",
                               "new_recurring": {"name": "GitHub", "frequency": "monthly"}}));
    t.sync(vec![tx("h2", "p-ink", "2026-02-05", 24.0, "GitHub")], vec![], vec![]);
    assert_eq!(t.status("h2"), "inbox");
    let d = t.call("txns.detail", json!({"id": t.tid("h2")}));
    assert_eq!(d["suggestion"]["source"], "history");
    assert_eq!(d["suggestion"]["splits"][0]["account_id"], json!(sw));
    assert_eq!(d["suggestion"]["vendor"], "GitHub");
    assert!(d["suggestion"]["recurring_id"].is_i64());
    let r = t.call("txns.accept_suggestions", json!({"txn_ids": [t.tid("h2")]}));
    assert_eq!(r["labeled"], 1);
    let rec = t.call("recurring.list", json!({}));
    assert_eq!(rec[0]["count"], 2);
    assert_eq!(rec[0]["next_due"], "2026-03-05");
}

#[test]
fn bulk_label() {
    let t = T::new();
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    t.sync(vec![tx("b1", "p-chk", "2026-01-05", 5.0, "Coffee"), tx("b2", "p-chk", "2026-01-06", 6.0, "Coffee"), tx("b3", "p-chk", "2026-01-07", 7.0, "Coffee")], vec![], vec![]);
    let r = t.call("txns.label_bulk", json!({"txn_ids": [t.tid("b1"), t.tid("b2"), t.tid("b3")], "kind": "expense", "account_id": t.acct("household", "Restaurants & Coffee")}));
    assert_eq!(r["labeled"], 3);
    let s = t.call("reports.spending", json!({"start": "2026-01-01", "end": "2026-01-31"}));
    assert_eq!(s["total"], json!(1800));
    assert_eq!(s["groups"][0]["group"], "Food");
    assert_eq!(t.call("txns.counts", json!({}))["total"], 0);
    assert!(t.call("dashboard", json!({}))["streak"]["streak"].as_i64().unwrap() >= 1);
}

#[test]
fn recurring_candidates_detected() {
    let t = T::new();
    t.bank("p-card", "Sapphire", "1003", "credit", "household", 0.0);
    let today = util::today();
    let mut added = vec![];
    for i in 0..4 {
        let d = util::add_months(today, -(i + 1));
        added.push(tx(&format!("n{i}"), "p-card", &util::fmt_date(d), 15.49, "Netflix"));
    }
    added.push(tx("x1", "p-card", &util::fmt_date(today - chrono::Duration::days(20)), 80.0, "Random Store"));
    t.sync(added, vec![], vec![]);
    let c = t.call("recurring.candidates", json!({}));
    assert_eq!(c.as_array().unwrap().len(), 1, "{c}");
    assert_eq!(c[0]["frequency"], "monthly");
    assert_eq!(c[0]["amount"], json!(1549));
    t.call("recurring.dismiss", json!({"key": c[0]["key"]}));
    assert_eq!(t.call("recurring.candidates", json!({})).as_array().unwrap().len(), 0);
}

#[test]
fn calendar_weekend_roll_and_reminders_fire_once() {
    let t = T::new();
    let occ = t.call("calendar.occurrences", json!({"start": "2026-03-01", "end": "2026-03-31"}));
    let s = occ.as_array().unwrap().iter().find(|o| o["title"].as_str().unwrap().contains("1120-S")).unwrap().clone();
    assert_eq!(s["date"], "2026-03-16", "March 15 2026 is a Sunday");
    t.call("calendar.save", json!({"title": "Pay boat storage", "rule": "once", "date": util::fmt_date(util::today() + chrono::Duration::days(2)), "remind_days": 3}));
    let first = calendar::due_reminders(&t.c()).unwrap();
    assert!(first.iter().any(|(title, _)| title == "Pay boat storage"));
    let second = calendar::due_reminders(&t.c()).unwrap();
    assert!(!second.iter().any(|(title, _)| title == "Pay boat storage"));
    let ev = t.call("calendar.occurrences", json!({"start": "2026-04-01", "end": "2026-04-30"}));
    let est = ev.as_array().unwrap().iter().find(|o| o["title"].as_str().unwrap().contains("1040-ES")).unwrap().clone();
    t.call("calendar.done", json!({"event_id": est["event_id"], "occurrence": est["date"], "done": true}));
    let ev = t.call("calendar.occurrences", json!({"start": "2026-04-01", "end": "2026-04-30"}));
    assert!(ev.as_array().unwrap().iter().any(|o| o["done"] == true));
}

#[test]
fn net_worth_applies_ownership_and_manual_assets() {
    let t = T::new();
    t.bank("p-chk", "Checking", "1001", "depository", "household", 10000.0);
    t.bank("p-card", "Sapphire", "1003", "credit", "household", 1500.0);
    let ec = t.c();
    ec.execute("INSERT INTO bank_accounts(plaid_account_id,item_id,institution,name,mask,type,balance_current) VALUES('p-ec','item1','Chase','EC CHK','9999','depository',2000000)", []).unwrap();
    let id = ec.last_insert_rowid();
    t.call("bank_accounts.update", json!({"id": id, "entity_id": t.ent("partnerco")}));
    t.call("assets.save", json!({"name": "Sailboat", "kind": "boat", "value": 2800000, "date": "2026-06-01"}));
    let nw = t.call("networth.summary", json!({}));
    assert_eq!(nw["net_worth"], json!(1000000 - 150000 + 1000000 + 2800000), "Partner Co cash counts at 50%");
    let boat = nw["buckets"].as_array().unwrap().iter().find(|b| b["name"] == "Boat").unwrap().clone();
    assert_eq!(boat["value"], json!(2800000));
}

#[test]
fn duplicate_plaid_links_are_hidden() {
    let t = T::new();
    let mut c = t.c();
    let acct = |id: &str| json!({"account_id": id, "name": "Robinhood joint", "type": "investment", "subtype": "brokerage", "mask": "5002"});
    apply_sync(&mut c, "item1", "Robinhood", SyncPage { added: vec![], modified: vec![], removed: vec![], accounts: vec![acct("rh-1")], cursor: "x".into(), update_status: None }).unwrap();
    apply_sync(&mut c, "item1", "Robinhood", SyncPage { added: vec![], modified: vec![], removed: vec![], accounts: vec![acct("rh-2")], cursor: "x".into(), update_status: None }).unwrap();
    let hidden: i64 = c.query_row("SELECT COUNT(*) FROM bank_accounts WHERE mask='5002' AND hidden=1 AND in_net_worth=0", [], |r| r.get(0)).unwrap();
    assert_eq!(hidden, 1);
}

#[test]
fn vendor_1099_excludes_card_payments() {
    let t = T::new();
    let acme = t.ent("acme");
    t.bank("p-bft", "BUS CHK", "2001", "depository", "acme", 0.0);
    t.bank("p-ink", "Ink", "2002", "credit", "acme", 0.0);
    t.sync(vec![tx("k1", "p-bft", "2026-02-01", 2500.0, "ZELLE JANE DEV"), tx("k2", "p-ink", "2026-03-01", 900.0, "JANE DEV")], vec![], vec![]);
    let cl = t.acct("acme", "Contract Labor");
    t.call("txns.label", json!({"txn_id": t.tid("k1"), "kind": "expense", "splits": [{"account_id": cl, "amount": 250000}], "vendor": "Jane Dev"}));
    t.call("txns.label", json!({"txn_id": t.tid("k2"), "kind": "expense", "splits": [{"account_id": cl, "amount": 90000}], "vendor": "jane dev"}));
    let vid: i64 = t.c().query_row("SELECT id FROM vendors WHERE name='Jane Dev'", [], |r| r.get(0)).unwrap();
    t.call("vendors.save", json!({"id": vid, "is_1099": true, "tin": "123-45-6789"}));
    let r = t.call("reports.vendor_1099", json!({"entity_id": acme, "year": 2026}));
    assert_eq!(r["threshold"], json!(200000));
    assert_eq!(r["rows"][0]["paid_by_bank"], json!(250000));
    assert_eq!(r["rows"][0]["paid_total"], json!(340000));
    assert_eq!(r["rows"][0]["requires_1099"], json!(true));
}

#[test]
fn accountant_package_and_backup_files() {
    let t = T::new();
    let acme = t.ent("acme");
    t.bank("p-bft", "BUS CHK", "2001", "depository", "acme", 0.0);
    t.sync(vec![tx("e1", "p-bft", "2026-02-01", -1000.0, "Client"), tx("e2", "p-bft", "2026-02-02", 100.0, "AWS")], vec![], vec![]);
    t.call("txns.label", json!({"txn_id": t.tid("e1"), "kind": "income", "splits": [{"account_id": t.acct("acme", "Services Revenue"), "amount": -100000}]}));
    t.call("txns.label", json!({"txn_id": t.tid("e2"), "kind": "expense", "splits": [{"account_id": t.acct("acme", "Cloud Hosting & Infrastructure"), "amount": 10000}]}));
    t.call("attachments.add", json!({"txn_id": t.tid("e2"), "filename": "aws.pdf", "data_base64": "JVBERi0xLjQK"}));
    let p = t.call("export.package", json!({"entity_id": acme, "year": 2026}));
    let folder = std::path::PathBuf::from(p["folder"].as_str().unwrap());
    for f in ["Trial Balance.csv", "General Ledger.csv", "Profit and Loss.csv", "README.txt"] {
        assert!(folder.join(f).exists(), "missing {f}");
    }
    assert!(std::path::Path::new(p["xlsx"].as_str().unwrap()).metadata().unwrap().len() > 5000);
    assert_eq!(p["receipts"], 1);
    let tb = std::fs::read_to_string(folder.join("Trial Balance.csv")).unwrap();
    assert!(tb.contains("1120-S: Gross receipts or sales"), "{tb}");
    let w = t.call("export.write_file", json!({"folder": p["folder"], "filename": "x.pdf", "data_base64": "JVBERi0xLjQK"}));
    assert!(std::path::Path::new(w["path"].as_str().unwrap()).exists());
    let err = t.call_err("export.write_file", json!({"folder": "/tmp/elsewhere", "filename": "x.pdf", "data_base64": "JVBE"}));
    assert!(err.contains("inside"));
    let z = t.call("export.zip", json!({"folder": p["folder"]}));
    assert!(std::path::Path::new(z["zip"].as_str().unwrap()).exists());
    let b = t.call("export.backup", json!({}));
    assert!(std::path::Path::new(b["zip"].as_str().unwrap()).metadata().unwrap().len() > 1000);
    let csv = t.call("export.transactions_csv", json!({}));
    assert_eq!(csv["rows"], 2);
}

#[test]
fn tax_summary_and_spending_split_business_and_household() {
    let t = T::new();
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    t.bank("p-um", "BUS CHK", "3001", "depository", "studio", 0.0);
    t.sync(vec![tx("s1", "p-chk", "2026-03-01", 500.0, "Church"), tx("s2", "p-um", "2026-03-02", -900.0, "Client Zelle"), tx("s3", "p-um", "2026-03-03", 100.0, "License")], vec![], vec![]);
    t.call("txns.label", json!({"txn_id": t.tid("s1"), "kind": "expense", "splits": [{"account_id": t.acct("household", "Tithing"), "amount": 50000}]}));
    t.call("txns.label", json!({"txn_id": t.tid("s2"), "kind": "income", "splits": [{"account_id": t.acct("studio", "Services Revenue"), "amount": -90000}]}));
    t.call("txns.label", json!({"txn_id": t.tid("s3"), "kind": "expense", "splits": [{"account_id": t.acct("studio", "Taxes & Licenses"), "amount": 10000}]}));
    let ts = t.call("reports.tax_summary", json!({"year": 2026}));
    let charity = ts["household"].as_array().unwrap().iter().find(|r| r["account"] == "Tithing").unwrap().clone();
    assert_eq!(charity["amount"], json!(50000));
    assert_eq!(charity["tax_line"], "1040 Sch A: Charitable contributions");
    let um = ts["businesses"].as_array().unwrap().iter().find(|b| b["kind"] == "sole_prop").unwrap().clone();
    assert_eq!(um["net_income"], json!(80000));
    let s = t.call("reports.spending", json!({"start": "2026-03-01", "end": "2026-03-31"}));
    assert!(s["categories"].as_array().unwrap().iter().any(|c| c["is_business"] == true));
    assert!(s["categories"].as_array().unwrap().iter().any(|c| c["is_business"] == false));
    let s = t.call("reports.spending", json!({"start": "2026-03-01", "end": "2026-03-31", "entity_ids": [t.ent("household")]}));
    assert_eq!(s["total"], json!(50000));
}

#[test]
fn ignore_and_attachments() {
    let t = T::new();
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    t.sync(vec![tx("i1", "p-chk", "2026-03-01", 1.0, "Verify")], vec![], vec![]);
    let id = t.tid("i1");
    let a = t.call("attachments.add", json!({"txn_id": id, "filename": "r.png", "data_base64": "aGVsbG8="}));
    let d = t.call("txns.ignore", json!({"id": id, "note": "micro-deposit"}));
    assert_eq!(d["status"], "ignored");
    assert_eq!(d["ignored_note"], "micro-deposit");
    assert_eq!(d["attachment_list"].as_array().unwrap().len(), 1);
    t.call("attachments.delete", json!({"id": a["id"]}));
    t.call("txns.unlabel", json!({"id": id}));
    assert_eq!(t.status("i1"), "inbox");
}

fn investment(t: &T, pid: &str, name: &str, mask: &str, subtype: &str, owner: &str) -> i64 {
    let c = t.c();
    c.execute(
        "INSERT INTO bank_accounts(plaid_account_id,item_id,institution,name,mask,type,subtype,owner,track_transactions,balance_current) VALUES(?,?,?,?,?,'investment',?,?,0,100000)",
        params![pid, "item1", "Robinhood", name, mask, subtype, owner],
    )
    .unwrap();
    let id = c.last_insert_rowid();
    t.call("bank_accounts.update", json!({"id": id, "entity_id": t.ent("household")}));
    id
}

fn inv_deposit(t: &T, bank_id: i64, pid: &str, date: &str, cents: i64) {
    t.c().execute(
        "INSERT INTO bank_txns(plaid_txn_id,bank_account_id,date,amount,name,mkey,source,created_at,notified_at) VALUES(?,?,?,?,?,?,'plaid_inv','x','x')",
        params![pid, bank_id, date, -cents, "ACH deposit into Robinhood Roth IRA", "deposit of into robinhood"],
    )
    .unwrap();
}

#[test]
fn label_similar_series_with_price_change_and_recurring_calendar() {
    let t = T::new();
    t.bank("p-ink", "Ink", "2002", "credit", "acme", 0.0);
    let mut added = vec![];
    for (i, (d, amt)) in [("2026-05-07", 178.0), ("2026-06-07", 178.0), ("2026-07-07", 179.0), ("2026-08-07", 204.0), ("2026-09-07", 204.0)].iter().enumerate() {
        let mut v = tx(&format!("qb{i}"), "p-ink", d, *amt, "INTUIT *QBooks Online");
        v["merchant_name"] = json!("Intuit");
        added.push(v);
    }
    let mut newest = tx("qb5", "p-ink", "2026-10-06", 204.0, "INTUIT *QBooks Online");
    newest["merchant_name"] = json!("QuickBooks Intuit Online");
    added.push(newest);
    added.push(tx("other", "p-ink", "2026-09-10", 50.0, "GitHub"));
    t.sync(added, vec![], vec![]);
    let sw = t.acct("acme", "Software & Subscriptions");
    t.call("txns.label", json!({"txn_id": t.tid("qb5"), "kind": "expense", "splits": [{"account_id": sw, "amount": 20400}], "vendor": "Intuit",
                               "new_recurring": {"name": "QuickBooks", "frequency": "monthly"}}));
    let s = t.call("txns.similar", json!({"id": t.tid("qb5")}));
    let rows = s["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 5, "same descriptor despite Plaid renaming the merchant: {s}");
    assert_eq!(s["min"], json!(17800));
    assert_eq!(s["max"], json!(20400));
    assert!(rows.iter().all(|r| r["match"].is_null()));
    for p in ["qb0", "qb1", "qb2", "qb3", "qb4"] {
        assert_eq!(t.status(p), "inbox", "nothing is applied until approved");
    }
    let ids: Vec<i64> = rows.iter().map(|r| r["id"].as_i64().unwrap()).filter(|id| *id != t.tid("qb0")).collect();
    let r = t.call("txns.apply_similar", json!({"id": t.tid("qb5"), "txn_ids": ids}));
    assert_eq!(r["labeled"], 4);
    assert_eq!(t.status("qb0"), "inbox", "unchecked rows are left alone");
    assert_eq!(t.status("other"), "inbox");
    assert_eq!(t.balance(sw), 20400 * 3 + 17900 + 17800);
    let rec = t.call("recurring.list", json!({}));
    assert_eq!(rec[0]["count"], 6, "the series includes the one still unlabeled");
    assert_eq!(rec[0]["unlabeled"], 1);
    assert_eq!(rec[0]["pattern"]["type"], "price_change");
    assert_eq!(rec[0]["pattern"]["from"], json!(17900));
    assert_eq!(rec[0]["pattern"]["to"], json!(20400));
    assert_eq!(rec[0]["pattern"]["since"], "2026-08-07");
    let cal = t.call("calendar.occurrences", json!({"start": "2026-09-01", "end": "2026-12-31"}));
    let bills: Vec<&Value> = cal.as_array().unwrap().iter().filter(|o| o["kind"] == "bill").collect();
    assert_eq!(bills.iter().map(|b| b["date"].as_str().unwrap()).collect::<Vec<_>>(), vec!["2026-11-06", "2026-12-06"]);
    assert!(cal.as_array().unwrap().iter().any(|o| o["kind"] == "paid" && o["date"] == "2026-10-06"));
    t.assert_books_balanced();
}

#[test]
fn roth_contributions_match_brokerage_deposits_per_account() {
    let t = T::new();
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    let alex = investment(&t, "rh-d", "Robinhood Roth IRA", "5001", "roth", "alex");
    let sam = investment(&t, "rh-s", "Robinhood Roth IRA", "1003", "roth", "sam");
    let weeks = ["2026-09-01", "2026-09-08", "2026-09-15", "2026-09-22"];
    let mut added = vec![];
    for (i, d) in weeks.iter().enumerate() {
        added.push(tx(&format!("a{i}"), "p-chk", d, 152.0, "Robinhood"));
        added.push(tx(&format!("b{i}"), "p-chk", d, 152.0, "Robinhood"));
        inv_deposit(&t, alex, &format!("dd{i}"), d, 15200);
        inv_deposit(&t, sam, &format!("sd{i}"), d, 15200);
    }
    t.sync(added, vec![], vec![]);
    assert_eq!(t.call("txns.counts", json!({}))["total"], 8, "brokerage-side deposits never land in the inbox");
    let first = t.tid("a3");
    let d = t.call("txns.detail", json!({"id": first}));
    assert_eq!(d["suggestion"]["kind"], "transfer");
    let dyl_dep = t.c().query_row("SELECT id FROM bank_txns WHERE plaid_txn_id='dd3'", [], |r| r.get::<_, i64>(0)).unwrap();
    t.call("txns.label", json!({"txn_id": first, "kind": "transfer", "match_txn_id": dyl_dep, "new_recurring": {"name": "Alex Roth IRA", "frequency": "weekly"}}));
    assert_eq!(t.status("dd3"), "labeled", "the brokerage side is labeled by the match");
    let s = t.call("txns.similar", json!({"id": first}));
    let rows = s["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 7);
    assert_eq!(rows.iter().filter(|r| !r["match"].is_null()).count(), 3, "one debit per week pairs with Alex's deposit");
    let ids: Vec<i64> = rows.iter().filter(|r| !r["match"].is_null()).map(|r| r["id"].as_i64().unwrap()).collect();
    assert_eq!(t.call("txns.apply_similar", json!({"id": first, "txn_ids": ids}))["labeled"], 3);
    let left: Vec<i64> = t.call("txns.list", json!({"view": "inbox"}))["rows"].as_array().unwrap().iter().map(|r| r["id"].as_i64().unwrap()).collect();
    assert_eq!(left.len(), 4);
    let sara_dep = t.c().query_row("SELECT id FROM bank_txns WHERE plaid_txn_id='sd3'", [], |r| r.get::<_, i64>(0)).unwrap();
    let detail = t.call("txns.detail", json!({"id": left[0]}));
    let cands = detail["match_candidates"].clone();
    assert!(cands.as_array().unwrap().iter().all(|c| c["bank_account_id"] == json!(sam)), "Alex's deposits are already matched: {cands}");
    let sug = &detail["suggestion"];
    assert_eq!(sug["source"], "history");
    assert!(sug["label"].as_str().unwrap().contains("1003"), "names the destination: {sug}");
    assert!(sug["recurring_id"].is_null(), "Alex's recurring series isn't reused for Sam's Roth");
    t.call("txns.label", json!({"txn_id": left[0], "kind": "transfer", "match_txn_id": sara_dep}));
    let s = t.call("txns.similar", json!({"id": left[0]}));
    let ids: Vec<i64> = s["rows"].as_array().unwrap().iter().filter(|r| !r["match"].is_null()).map(|r| r["id"].as_i64().unwrap()).collect();
    t.call("txns.apply_similar", json!({"id": left[0], "txn_ids": ids}));
    assert_eq!(t.call("txns.counts", json!({}))["total"], 0);
    let clearing = accounts::account_by_role(&t.c(), t.ent("household"), "clearing").unwrap();
    assert_eq!(t.balance(clearing), 0);
    let ret = reports::retirement_contributions(&t.c(), 2026).unwrap();
    assert_eq!(ret.as_array().unwrap().len(), 2);
    assert_eq!(ret[0]["total"], json!(60800));
    assert_eq!(ret[0]["limit"], json!(750000));
    t.assert_books_balanced();
}

#[test]
fn ira_over_contribution_is_flagged() {
    let t = T::new();
    let alex = investment(&t, "rh-d", "Robinhood Roth IRA", "5001", "roth", "alex");
    let mut d = chrono::NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
    let mut i = 0;
    while d < chrono::NaiveDate::from_ymd_opt(2026, 10, 6).unwrap() {
        inv_deposit(&t, alex, &format!("w{i}"), &util::fmt_date(d), 15200);
        d += chrono::Duration::days(7);
        i += 1;
    }
    t.c().execute(
        "INSERT INTO bank_txns(plaid_txn_id,bank_account_id,date,amount,name,source,created_at) VALUES('conv',?,'2026-05-30',-500000,'Contribution from Robinhood Traditional IRA account ending in 9001 of $5000.00','plaid_inv','x')",
        [alex],
    )
    .unwrap();
    let r = reports::retirement_contributions(&t.c(), 2026).unwrap();
    // 40 weeks so far, ~12 more at the same pace: 52 × $152 = $7,904 > $7,500.
    assert_eq!(r[0]["deposits"], json!(40));
    assert_eq!(r[0]["total"], json!(40 * 15200), "a Traditional → Roth conversion isn't a contribution");
    assert_eq!(r[0]["moved_in"], json!(500000));
    assert!(r[0]["projected"].as_i64().unwrap() >= 780_000, "{r}");
    assert_eq!(r[0]["over"], json!(true));
}

#[test]
fn owner_draw_and_contribution_label_both_books() {
    let t = T::new();
    t.bank("p-bft", "BUS CHK", "2001", "depository", "acme", 0.0);
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    t.sync(
        vec![
            tx("d1", "p-bft", "2026-04-01", 3000.0, "Online Transfer to CHK ...1001"),
            tx("d2", "p-chk", "2026-04-01", -3000.0, "Online Transfer from CHK ...2001"),
            tx("c1", "p-chk", "2026-05-01", 500.0, "Online Transfer to CHK ...2001"),
            tx("c2", "p-bft", "2026-05-01", -500.0, "Online Transfer from CHK ...1001"),
        ],
        vec![],
        vec![],
    );
    let sug = t.call("txns.detail", json!({"id": t.tid("d2")}))["suggestion"].clone();
    assert_eq!(sug["kind"], "owner");
    assert!(sug["label"].as_str().unwrap().starts_with("Owner draw"), "{sug}");
    let sug = t.call("txns.detail", json!({"id": t.tid("c2")}))["suggestion"].clone();
    assert!(sug["label"].as_str().unwrap().starts_with("Owner contribution"), "{sug}");

    t.call("txns.label", json!({"txn_id": t.tid("d1"), "kind": "owner", "match_txn_id": t.tid("d2")}));
    assert_eq!(t.status("d2"), "labeled", "household side labeled by the match");
    assert_eq!(t.balance(t.acct("acme", "Shareholder Distributions")), 300000);
    assert_eq!(t.balance(t.acct("household", "Business Distributions")), -300000);

    t.call("txns.accept_suggestions", json!({"txn_ids": [t.tid("c1")]}));
    assert_eq!(t.status("c2"), "labeled");
    assert_eq!(t.balance(t.acct("acme", "Capital Contributions")), -50000);
    assert_eq!(t.balance(t.acct("household", "Contributions to Businesses")), 50000);
    let s = t.call("reports.spending", json!({"start": "2026-01-01", "end": "2026-12-31", "entity_ids": [t.ent("household")]}));
    assert_eq!(s["total"], json!(0), "owner moves are never spending");
    t.assert_books_balanced();
}

#[test]
fn upgrade_regroups_merchant_keys() {
    let t = T::new();
    t.bank("p-ink", "Ink", "2002", "credit", "acme", 0.0);
    t.sync(vec![tx("u1", "p-ink", "2026-05-07", 178.0, "INTUIT *QBooks Online")], vec![], vec![]);
    let c = t.c();
    c.execute("UPDATE bank_txns SET mkey='intuit'", []).unwrap();
    c.execute(
        "INSERT INTO recurring(entity_id,name,frequency,kind,created_at) VALUES(?,'INTUIT *QBooks Online','monthly','expense','x')",
        [t.ent("acme")],
    )
    .unwrap();
    c.execute_batch("PRAGMA user_version=1").unwrap();
    seed::upgrade(&c).unwrap();
    let k: String = c.query_row("SELECT mkey FROM bank_txns", [], |r| r.get(0)).unwrap();
    assert_eq!(k, "intuit qbooks online");
    let n: i64 = c.query_row("SELECT COUNT(*) FROM ledger_accounts WHERE role='business_contributions'", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    let ship: i64 = c.query_row("SELECT COUNT(*) FROM ledger_accounts WHERE name='Shipping & Delivery (Outbound)'", [], |r| r.get(0)).unwrap();
    assert_eq!(ship, 3, "one per business entity, never duplicated");
    let (bank, mkey): (Option<i64>, Option<String>) = c.query_row("SELECT bank_account_id, mkey FROM recurring", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert!(bank.is_some(), "recurring items created by name get their series identity");
    assert_eq!(mkey.as_deref(), Some("intuit qbooks online"));
}

#[test]
fn recurring_series_suggests_its_category_for_every_charge() {
    let t = T::new();
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    // Six monthly charges ending this month, so the series is still active.
    let first = chrono::Datelike::with_day(&util::today(), 1).unwrap();
    let dates: Vec<String> = (0..6).rev().map(|k| util::fmt_date(first.checked_sub_months(chrono::Months::new(k)).unwrap())).collect();
    let mut added = vec![];
    for (i, d) in dates.iter().enumerate() {
        let mut v = tx(&format!("r{i}"), "p-chk", d, 1650.0, "YSI*Maple Court");
        v["merchant_name"] = json!("Maple Court");
        added.push(v);
    }
    t.sync(added, vec![], vec![]);
    let cand = t.call("recurring.candidates", json!({}));
    let c = cand.as_array().unwrap().iter().find(|c| c["name"] == "Maple Court").unwrap().clone();
    assert_eq!(c["frequency"], "monthly");
    let rent = t.acct("household", "Rent");
    let r = t.call("recurring.accept", json!({"name": "Rent – Maple Court", "frequency": "monthly", "bank_account_id": c["bank_account_id"], "mkey": c["mkey"], "account_id": rent, "amount": c["amount"]}));
    let rid = r["id"].as_i64().unwrap();
    assert!(t.call("recurring.candidates", json!({})).as_array().unwrap().iter().all(|x| x["name"] != "Maple Court"));
    for p in ["r0", "r5"] {
        assert_eq!(t.status(p), "inbox", "adding a series labels nothing by itself");
        let s = t.call("txns.detail", json!({"id": t.tid(p)}))["suggestion"].clone();
        assert_eq!(s["source"], "recurring");
        assert_eq!(s["recurring_id"], json!(rid));
        assert_eq!(s["splits"][0]["account_id"], json!(rent));
    }
    let list = t.call("recurring.list", json!({}));
    let row = list.as_array().unwrap().iter().find(|x| x["id"] == json!(rid)).unwrap().clone();
    assert_eq!(row["count"], 6);
    assert_eq!(row["unlabeled"], 6);
    assert_eq!(row["last_date"], json!(dates[5]));
    assert!(row.get("monthly").is_none(), "no per-month projections");
    let unl = t.call("recurring.unlabeled", json!({"id": rid}));
    let ids: Vec<i64> = unl.as_array().unwrap().iter().map(|x| x["id"].as_i64().unwrap()).collect();
    assert_eq!(t.call("recurring.label_series", json!({"id": rid, "txn_ids": ids}))["labeled"], 6);
    assert_eq!(t.balance(rent), 165000 * 6);
    assert_eq!(t.call("recurring.list", json!({}))[0]["unlabeled"], 0);
}

#[test]
fn picking_a_recurring_item_teaches_it_category_and_series() {
    let t = T::new();
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    t.sync(vec![tx("e1", "p-chk", "2026-08-12", 189.42, "City Power & Light"), tx("e2", "p-chk", "2026-09-12", 220.41, "City Power & Light")], vec![], vec![]);
    let r = t.call("recurring.save", json!({"entity_id": t.ent("household"), "name": "Electric", "frequency": "monthly"}));
    let rid = r["id"].as_i64().unwrap();
    let elec = t.acct("household", "Electric");
    t.call("txns.label", json!({"txn_id": t.tid("e2"), "kind": "expense", "splits": [{"account_id": elec, "amount": 22041}], "recurring_id": rid}));
    let s = t.call("txns.detail", json!({"id": t.tid("e1")}))["suggestion"].clone();
    assert_eq!(s["recurring_id"], json!(rid));
    assert_eq!(s["splits"][0]["account_id"], json!(elec));
    let row = t.call("recurring.list", json!({}))[0].clone();
    assert_eq!(row["account_id"], json!(elec));
    assert_eq!(row["pattern"]["type"], "varies");
}

#[test]
fn a_new_recurring_label_replaces_the_one_on_that_charge() {
    let t = T::new();
    t.bank("p-ink", "Ink", "2002", "credit", "acme", 0.0);
    t.sync(
        vec![
            tx("g1", "p-ink", "2026-01-07", 84.99, "DNH*GODADDY#1000000001"),
            tx("g2", "p-ink", "2026-01-20", 23.19, "DNH*GODADDY#1000000002"),
        ],
        vec![],
        vec![],
    );
    let domains = t.acct("acme", "Domains & Web Services");
    t.call("txns.label", json!({"txn_id": t.tid("g2"), "kind": "expense", "splits": [{"account_id": domains, "amount": 2319}], "new_recurring": {"name": "WaveFrame web domain", "frequency": "yearly"}}));
    t.call("txns.label", json!({"txn_id": t.tid("g1"), "kind": "expense", "splits": [{"account_id": domains, "amount": 8499}], "new_recurring": {"name": "BFT web domain", "frequency": "yearly"}}));
    let d = t.call("txns.detail", json!({"id": t.tid("g1")}));
    assert_eq!(d["entry"]["recurring_name"], "BFT web domain");
    assert_eq!(d["entry"]["recurring_frequency"], "yearly");
    let rid = d["entry"]["recurring_id"].as_i64().unwrap();
    // Saving again, with the series already chosen, must not hand it back.
    t.call("txns.label", json!({"txn_id": t.tid("g1"), "kind": "expense", "splits": [{"account_id": domains, "amount": 8499}], "recurring_id": rid}));
    assert_eq!(t.call("txns.detail", json!({"id": t.tid("g1")}))["entry"]["recurring_name"], "BFT web domain");
    let list = t.call("recurring.list", json!({}));
    let bft = list.as_array().unwrap().iter().find(|r| r["name"] == "BFT web domain").unwrap();
    let wave = list.as_array().unwrap().iter().find(|r| r["name"] == "WaveFrame web domain").unwrap();
    assert_eq!(bft["count"], 1);
    assert_eq!(bft["last_date"], "2026-01-07");
    assert_eq!(bft["next_due"], "2027-01-07");
    assert_eq!(wave["count"], 1, "the other GoDaddy charge stays on its own series");
    let mkey: Option<String> = t.c().query_row("SELECT mkey FROM recurring WHERE id=?", [rid], |r| r.get(0)).unwrap();
    assert!(mkey.is_none(), "the new series must not take the shared GoDaddy descriptor");
    t.sync(vec![tx("g3", "p-ink", "2026-02-11", 23.19, "DNH*GODADDY#1000000003")], vec![], vec![]);
    let s = t.call("txns.detail", json!({"id": t.tid("g3")}))["suggestion"].clone();
    assert_eq!(s["recurring_id"], wave["id"]);
}

#[test]
fn stopped_series_are_flagged_and_skipped_on_the_calendar() {
    let t = T::new();
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    t.sync(vec![tx("s1", "p-chk", "2025-06-01", 196.0, "Old sub"), tx("s2", "p-chk", "2025-07-01", 196.0, "Old sub")], vec![], vec![]);
    t.c().execute("UPDATE entities SET books_start='2025-01-01'", []).unwrap();
    t.call("txns.label", json!({"txn_id": t.tid("s2"), "kind": "expense", "splits": [{"account_id": t.acct("household", "Miscellaneous"), "amount": 19600}], "new_recurring": {"name": "Old sub", "frequency": "monthly"}}));
    let row = t.call("recurring.list", json!({}))[0].clone();
    assert_eq!(row["status"], "stopped");
    let cal = t.call("calendar.occurrences", json!({"start": util::today_str(), "end": util::fmt_date(util::today() + chrono::Duration::days(90))}));
    assert!(cal.as_array().unwrap().iter().all(|o| o["kind"] != "bill"));
}

#[test]
fn tags_track_money_across_categories() {
    let t = T::new();
    t.bank("p-ink", "Ink", "2002", "credit", "acme", 0.0);
    t.bank("p-bft", "BUS CHK", "2001", "depository", "acme", 0.0);
    t.sync(
        vec![
            tx("lf1", "p-ink", "2026-09-02", 99.0, "Reviews.io"),
            tx("lf2", "p-ink", "2026-10-02", 99.0, "Reviews.io"),
            tx("lf3", "p-ink", "2026-09-10", 20.0, "Vercel"),
            tx("lf4", "p-bft", "2026-09-15", -500.0, "Stripe payout"),
        ],
        vec![],
        vec![],
    );
    let sw = t.acct("acme", "Software & Subscriptions");
    t.call("txns.label", json!({"txn_id": t.tid("lf1"), "kind": "expense", "splits": [{"account_id": sw, "amount": 9900}], "tags": ["Widget"]}));
    t.call("txns.label", json!({"txn_id": t.tid("lf3"), "kind": "expense", "splits": [{"account_id": t.acct("acme", "Cloud Hosting & Infrastructure"), "amount": 2000}], "tags": ["widget", "Hosting"]}));
    t.call("txns.label", json!({"txn_id": t.tid("lf4"), "kind": "income", "splits": [{"account_id": t.acct("acme", "Product Sales"), "amount": -50000}], "tags": ["Widget"]}));
    let s = t.call("txns.similar", json!({"id": t.tid("lf1")}));
    t.call("txns.apply_similar", json!({"id": t.tid("lf1"), "txn_ids": [s["rows"][0]["id"]]}));
    assert_eq!(t.call("txns.detail", json!({"id": t.tid("lf2")}))["tag_list"], json!(["Widget"]), "tags copy with the label");
    let tags = t.call("tags.list", json!({}));
    assert_eq!(tags.as_array().unwrap().len(), 2, "tag names are case-insensitive");
    let lf = tags.as_array().unwrap().iter().find(|g| g["name"] == "Widget").unwrap()["id"].as_i64().unwrap();
    let r = t.call("tags.report", json!({"start": "2026-01-01", "end": "2026-12-31", "tag_id": lf}));
    let row = r["tags"].as_array().unwrap().iter().find(|g| g["name"] == "Widget").unwrap().clone();
    assert_eq!(row["spent"], json!(9900 + 9900 + 2000));
    assert_eq!(row["received"], json!(50000));
    assert_eq!(row["count"], 4);
    assert_eq!(r["months"].as_array().unwrap().len(), 12);
    let list = t.call("txns.list", json!({"view": "all", "tag_id": lf}));
    assert_eq!(list["total"], 4);
    t.call("txns.set_tags", json!({"id": t.tid("lf4"), "tags": []}));
    assert_eq!(t.call("txns.list", json!({"view": "all", "tag_id": lf}))["total"], 3);
}

#[test]
fn paycheck_labels_officer_comp_and_household_salary() {
    let t = T::new();
    t.bank("p-bft", "BUS CHK", "2001", "depository", "acme", 0.0);
    t.bank("p-chk", "Checking", "1001", "depository", "household", 0.0);
    t.sync(
        vec![
            tx("net", "p-bft", "2026-10-07", 1700.0, "ORIG CO NAME:INTUIT 00000001 CO ENTRY DESCR:PAYROLL SEC:CCD IND ID:00000003 ORIG ID:4000000001"),
            tx("tax", "p-bft", "2026-10-07", 450.0, "ORIG CO NAME:INTUIT 00000002 CO ENTRY DESCR:TAX SEC:CCD IND ID:00000003 ORIG ID:4000000001"),
            tx("dep", "p-chk", "2026-10-07", -1700.0, "ORIG CO NAME:ACME CONSULTING CO ENTRY DESCR:PAYROLL SEC:PPD ORIG ID:1000000001"),
        ],
        vec![],
        vec![],
    );
    let s = t.call("txns.detail", json!({"id": t.tid("dep")}))["suggestion"].clone();
    assert_eq!(s["kind"], "income", "a paycheck isn't an owner draw: {s}");
    assert!(s["label"].as_str().unwrap().starts_with("Salary & Wages"));
    let s = t.call("txns.detail", json!({"id": t.tid("net")}))["suggestion"].clone();
    assert_eq!(s["kind"], "expense");
    assert!(s["label"].as_str().unwrap().starts_with("Officer Compensation"));
    t.call("txns.accept_suggestions", json!({"txn_ids": [t.tid("dep")]}));
    assert_eq!(t.status("net"), "labeled", "the business side is labeled from the paycheck");
    assert_eq!(t.balance(t.acct("acme", "Officer Compensation")), 170000);
    assert_eq!(t.balance(t.acct("household", "Salary & Wages")), -170000);
    t.call("txns.label", json!({"txn_id": t.tid("tax"), "kind": "expense", "splits": [{"account_id": t.acct("acme", "Payroll Taxes"), "amount": 45000}]}));
    let pay = t.call("reports.payroll", json!({"entity_id": t.ent("acme"), "year": 2026}));
    assert_eq!(pay["quarters"][3]["officer_comp"], json!(170000));
    assert_eq!(pay["quarters"][3]["payroll_taxes"], json!(45000));
    t.assert_books_balanced();
}

#[test]
fn assigning_a_new_account_after_opening_balances_keeps_books_matching() {
    let t = T::new();
    t.bank("p-chk", "Checking", "1001", "depository", "household", 1000.0);
    t.call("entries.opening_set", json!({"entity_id": t.ent("household")}));
    let c = t.c();
    c.execute("INSERT INTO bank_accounts(plaid_account_id,item_id,institution,name,mask,type,balance_current) VALUES('p-rh','item1','Robinhood','Credit Card','1010','credit',30000)", []).unwrap();
    let id = c.last_insert_rowid();
    t.sync(vec![tx("rh1", "p-rh", "2026-09-01", 120.0, "Store")], vec![], vec![]);
    assert_eq!(t.call("bank_accounts.unassigned", json!({})).as_array().unwrap().len(), 1);
    assert_eq!(t.call("dashboard", json!({}))["unassigned_accounts"].as_array().unwrap().len(), 1);
    t.call("bank_accounts.update", json!({"id": id, "entity_id": t.ent("household")}));
    assert_eq!(t.call("bank_accounts.unassigned", json!({})).as_array().unwrap().len(), 0);
    for r in t.call("reports.bank_check", json!({})).as_array().unwrap() {
        assert_eq!(r["difference"], json!(0), "{r}");
    }
    t.assert_books_balanced();
}

#[test]
fn imported_history_fills_only_the_gap_and_closed_cards_balance() {
    let t = T::new();
    let card = t.bank("p-disc", "Discover it", "1005", "credit", "household", 40.0);
    t.sync(vec![tx("d1", "p-disc", "2026-04-17", 10.0, "SPOTIFY"), tx("d2", "p-disc", "2026-04-20", 30.0, "AMAZON")], vec![], vec![]);
    let rows = json!([
        {"date": "2026-02-02", "amount": 2500, "name": "THE FRESH  MARKET"},
        {"date": "2026-02-02", "amount": 2500, "name": "THE FRESH MARKET"},
        {"date": "2026-04-16", "amount": 1000, "name": "SPOTIFY posted a day early"},
        {"date": "2026-04-20", "amount": 3000, "name": "AMAZON"},
        {"date": "2026-04-20", "amount": 3000, "name": "AMAZON second order"},
    ]);
    let dry = t.call("txns.import", json!({"bank_account_id": card, "rows": rows, "dry_run": true}));
    assert_eq!((dry["added"].as_i64(), dry["already_there"].as_i64()), (Some(3), Some(2)));
    assert_eq!(t.c().query_row::<i64, _, _>("SELECT COUNT(*) FROM bank_txns WHERE bank_account_id=?", [card], |r| r.get(0)).unwrap(), 2, "a dry run writes nothing");
    let r = t.call("txns.import", json!({"bank_account_id": card, "rows": rows}));
    assert_eq!(r["added"], json!(3));
    let again = t.call("txns.import", json!({"bank_account_id": card, "rows": rows}));
    assert_eq!((again["added"].as_i64(), again["already_there"].as_i64()), (Some(0), Some(5)), "importing twice adds nothing");
    let r = t.call("txns.import", json!({"bank_account_id": card, "rows": [{"date": "2025-12-01", "amount": 100, "name": "OLD"}], "since": "2026-01-01"}));
    assert_eq!((r["added"].as_i64(), r["out_of_range"].as_i64()), (Some(0), Some(1)));

    // A card that no longer exists: its payments line up with the checking account's debits.
    let old = t.call("bank_accounts.create_manual", json!({"institution": "American Express", "name": "Personal card", "type": "credit", "entity_id": t.ent("household"), "owner": "alex"}));
    let old_id = old["id"].as_i64().unwrap();
    assert!(old["ledger_account_id"].is_number(), "the card gets its own liability account");
    t.call("txns.import", json!({"bank_account_id": old_id, "rows": [
        {"date": "2026-01-02", "amount": 9000, "name": "PUBLIX"},
        {"date": "2026-01-08", "amount": -9000, "name": "PAYMENT - THANK YOU"},
    ]}));
    t.call("entries.opening_set", json!({"entity_id": t.ent("household")}));
    for r in t.call("reports.bank_check", json!({})).as_array().unwrap() {
        assert_eq!(r["difference"], json!(0), "{r}");
    }
    t.assert_books_balanced();
}
