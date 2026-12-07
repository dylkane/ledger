//! Command-line access to the same API, for setup and scripted checks.
//!   ledgerctl <data_dir> <command> [json-args]
use fincore::{api, Core};
use serde_json::{json, Value};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(dir), Some(cmd)) = (args.next(), args.next()) else {
        eprintln!("usage: ledgerctl <data_dir> <command> [json-args]");
        std::process::exit(2);
    };
    let a: Value = match args.next() {
        Some(s) => serde_json::from_str(&s)?,
        None => json!({}),
    };
    let core = Core::open(std::path::Path::new(&dir))?;
    match api::dispatch(&core, &cmd, a) {
        Ok(v) => println!("{}", serde_json::to_string_pretty(&v)?),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
    Ok(())
}
