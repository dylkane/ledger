use anyhow::{anyhow, Result};
use chrono::{Datelike, Duration, Local, NaiveDate, Weekday};
use serde_json::Value;

pub fn today() -> NaiveDate {
    if let Ok(s) = std::env::var("LEDGER_TODAY") {
        if let Ok(d) = parse_date(&s) {
            return d;
        }
    }
    Local::now().date_naive()
}

pub fn today_str() -> String {
    fmt_date(today())
}

pub fn now_str() -> String {
    Local::now().format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

pub fn parse_date(s: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..10).unwrap_or(s), "%Y-%m-%d").map_err(|_| anyhow!("Invalid date: {s}"))
}

pub fn fmt_date(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

pub fn add_months(d: NaiveDate, months: i32) -> NaiveDate {
    let total = d.year() * 12 + d.month0() as i32 + months;
    let (y, m0) = (total.div_euclid(12), total.rem_euclid(12) as u32);
    let mut day = d.day();
    loop {
        if let Some(nd) = NaiveDate::from_ymd_opt(y, m0 + 1, day) {
            return nd;
        }
        day -= 1;
    }
}

pub fn month_end(year: i32, month: u32) -> NaiveDate {
    add_months(NaiveDate::from_ymd_opt(year, month, 1).unwrap(), 1) - Duration::days(1)
}

/// IRS and state deadlines that land on a weekend move to the next weekday.
pub fn roll_weekend(d: NaiveDate) -> NaiveDate {
    match d.weekday() {
        Weekday::Sat => d + Duration::days(2),
        Weekday::Sun => d + Duration::days(1),
        _ => d,
    }
}

pub fn dollars_to_cents(v: f64) -> i64 {
    (v * 100.0).round() as i64
}

/// Groups the same biller on the same account under one key. Built from the
/// bank's own descriptor, which stays stable; Plaid's merchant_name doesn't
/// (it renamed "Intuit" to "QuickBooks Intuit Online" mid-series).
pub fn merchant_key(merchant_name: Option<&str>, name: &str) -> String {
    let mut src = name.to_lowercase();
    // ACH: "ORIG CO NAME:INTUIT 00000004 ORIG ID:… CO ENTRY DESCR:TAX SEC:CCD …" → "intuit tax".
    // Banks reorder these fields, so pull the company and entry description out by label.
    if let Some(i) = src.find("orig co name:") {
        let rest = &src[i + "orig co name:".len()..];
        let end = ["orig id", "co entry", "desc date", "sec:"].iter().filter_map(|m| rest.find(m)).min().unwrap_or(rest.len());
        let company = rest[..end].to_string();
        let descr = src.find("co entry descr:").map(|j| {
            let d = &src[j + "co entry descr:".len()..];
            d[..d.find("sec:").unwrap_or(d.len())].to_string()
        });
        src = format!("{company} {}", descr.unwrap_or_default());
    }
    let cleaned: String = src.chars().map(|c| if c.is_ascii_alphabetic() { c } else { ' ' }).collect();
    const NOISE: &[&str] = &[
        "sq", "tst", "pst", "pos", "ach", "debit", "purchase", "ppd", "id", "web", "www", "com", "inc", "llc", "the", "co", "corp", "des",
        "indn", "transaction",
    ];
    let words: Vec<&str> = cleaned.split_whitespace().filter(|w| w.len() > 1 && !NOISE.contains(w)).take(5).collect();
    if words.is_empty() {
        return merchant_name.map(|m| m.trim().to_lowercase()).unwrap_or_default();
    }
    words.join(" ")
}

pub trait ArgExt {
    fn req_i64(&self, k: &str) -> Result<i64>;
    fn opt_i64(&self, k: &str) -> Option<i64>;
    fn req_str(&self, k: &str) -> Result<String>;
    fn opt_str(&self, k: &str) -> Option<String>;
    fn opt_bool(&self, k: &str) -> Option<bool>;
}

impl ArgExt for Value {
    fn req_i64(&self, k: &str) -> Result<i64> {
        self.opt_i64(k).ok_or_else(|| anyhow!("Missing argument: {k}"))
    }
    fn opt_i64(&self, k: &str) -> Option<i64> {
        match self.get(k)? {
            Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.round() as i64)),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    fn req_str(&self, k: &str) -> Result<String> {
        self.opt_str(k).ok_or_else(|| anyhow!("Missing argument: {k}"))
    }
    fn opt_str(&self, k: &str) -> Option<String> {
        match self.get(k)? {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    }
    fn opt_bool(&self, k: &str) -> Option<bool> {
        match self.get(k)? {
            Value::Bool(b) => Some(*b),
            Value::Number(n) => Some(n.as_i64() != Some(0)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_clamp_to_month_end() {
        let d = NaiveDate::from_ymd_opt(2026, 1, 31).unwrap();
        assert_eq!(add_months(d, 1), NaiveDate::from_ymd_opt(2026, 2, 28).unwrap());
        assert_eq!(add_months(d, -2), NaiveDate::from_ymd_opt(2025, 11, 30).unwrap());
        assert_eq!(month_end(2028, 2), NaiveDate::from_ymd_opt(2028, 2, 29).unwrap());
    }

    #[test]
    fn merchant_keys() {
        assert_eq!(merchant_key(Some("Plaid Inc."), "PST*Plaid Inc."), "plaid");
        assert_eq!(merchant_key(None, "SQ *BLUE BOTTLE 1234 OAKLAND"), merchant_key(None, "SQ *BLUE BOTTLE 9876 OAKLAND"));
        assert_eq!(merchant_key(Some("Intuit"), "INTUIT *QBooks Online"), merchant_key(Some("QuickBooks Intuit Online"), "INTUIT *QBooks Online"));
        let old = "ORIG CO NAME:INTUIT 00000004 ORIG ID:4000000001 DESC DATE:260922 CO ENTRY DESCR:TAX SEC:CCD TRACE#:100000000000001";
        let new = "ORIG CO NAME:INTUIT 00000002 CO ENTRY DESCR:TAX SEC:CCD IND ID:00000003 ORIG ID:4000000001";
        assert_eq!(merchant_key(None, old), "intuit tax");
        assert_eq!(merchant_key(None, new), "intuit tax");
        assert_eq!(merchant_key(None, "ORIG CO NAME:INTUIT 00000001 CO ENTRY DESCR:PAYROLL SEC:CCD"), "intuit payroll");
        assert_eq!(
            merchant_key(None, "ACME CONSULTING PAYROLL PPD ID: 1000000001"),
            merchant_key(None, "ORIG CO NAME:ACME CONSULTING CO ENTRY DESCR:PAYROLL SEC:PPD ORIG ID:1000000001")
        );
        assert_ne!(merchant_key(None, "Online Transfer to SAV ...1002"), merchant_key(None, "Online Transfer to CHK ...2001"));
    }

    #[test]
    fn weekend_roll() {
        // 2026-03-15 is a Sunday.
        assert_eq!(roll_weekend(NaiveDate::from_ymd_opt(2026, 3, 15).unwrap()), NaiveDate::from_ymd_opt(2026, 3, 16).unwrap());
    }
}
