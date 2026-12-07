pub mod accounts;
pub mod api;
pub mod assistant;
pub mod calendar;
pub mod db;
pub mod docs;
pub mod export;
pub mod hints;
pub mod import;
pub mod inbox;
pub mod invoices;
pub mod ledger;
pub mod networth;
pub mod plaid;
pub mod recon;
pub mod recurring;
pub mod reports;
pub mod seed;
pub mod similar;
pub mod tags;
pub mod util;

#[cfg(test)]
mod tests;

use anyhow::Result;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

pub struct Core {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub plaid_base: String,
}

impl Core {
    pub fn open(data_dir: &Path) -> Result<Core> {
        std::fs::create_dir_all(data_dir)?;
        let db_path = data_dir.join("ledger.sqlite");
        let core = Core {
            data_dir: data_dir.to_path_buf(),
            db_path,
            plaid_base: std::env::var("LEDGER_PLAID_BASE").unwrap_or_default(),
        };
        let conn = core.conn()?;
        db::migrate(&conn)?;
        seed::seed(&conn, &format!("{}-01-01", util::today().format("%Y")))?;
        seed::upgrade(&conn)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&core.db_path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(core)
    }

    pub fn conn(&self) -> Result<Connection> {
        db::open(&self.db_path)
    }

    pub fn files_dir(&self, sub: &str) -> Result<PathBuf> {
        let p = self.data_dir.join(sub);
        std::fs::create_dir_all(&p)?;
        Ok(p)
    }

    pub fn export_dir(&self) -> Result<PathBuf> {
        let conn = self.conn()?;
        let custom: Option<String> = accounts::get_setting(&conn, "export_dir")
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .filter(|s| !s.is_empty());
        let p = match custom {
            Some(p) => PathBuf::from(p),
            None => match std::env::var("LEDGER_EXPORT_DIR") {
                Ok(p) => PathBuf::from(p),
                Err(_) => dirs_home().join("Documents").join("Ledger"),
            },
        };
        std::fs::create_dir_all(&p)?;
        Ok(p)
    }
}

pub fn dirs_home() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("/tmp"))
}
