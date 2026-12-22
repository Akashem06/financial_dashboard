/************************************************************************************************
 * @file   backup.rs
 *
 * @brief  Full database backup and plain CSV export
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Full database backup and plain CSV export

use crate::money::{format_minor, Currency};
use anyhow::{bail, Result};
use rusqlite::Connection;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Write a consistent copy of the whole ledger, safe while the app is open.
/// Tokens are not in it, they live in the credential store
///
/// # Errors
/// Returns an error if the target exists or cannot be written
pub fn backup(conn: &Connection, target: &Path) -> Result<()> {
    if target.exists() {
        bail!("{} already exists", target.display());
    }
    if let Some(dir) = target.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    conn.execute("VACUUM INTO ?1", [target.to_string_lossy()])?;
    Ok(())
}

/// Timestamped path in a `backups` folder beside the ledger
pub fn default_path(db: &Path, prefix: &str, ext: &str) -> PathBuf {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    db.parent()
        .unwrap_or(Path::new("."))
        .join("backups")
        .join(format!("{prefix}-{stamp}.{ext}"))
}

/// Export every transaction as CSV, native amounts with their currency. Returns the row count
///
/// # Errors
/// Returns an error if the file cannot be written
pub fn export_csv(conn: &Connection, target: &Path) -> Result<usize> {
    if let Some(dir) = target.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let mut out = std::io::BufWriter::new(std::fs::File::create(target)?);
    writeln!(
        out,
        "date,account,amount,currency,merchant,description,category,transfer"
    )?;
    let mut stmt = conn.prepare(
        "SELECT t.posted_date, a.name, t.amount_minor, t.currency, COALESCE(t.merchant, ''),
                t.description_raw, COALESCE(c.name, ''), t.transfer_group_id IS NOT NULL
         FROM transactions t JOIN accounts a ON a.id = t.account_id
         LEFT JOIN categories c ON c.id = t.category_id
         ORDER BY t.posted_date, t.id",
    )?;
    let mut rows = stmt.query([])?;
    let mut n = 0;
    while let Some(r) = rows.next()? {
        let cur: String = r.get(3)?;
        let amount = format_minor(r.get(2)?, cur.parse().unwrap_or(Currency::CAD));
        let text = |i: usize| -> rusqlite::Result<String> { Ok(field(&r.get::<_, String>(i)?)) };
        writeln!(
            out,
            "{},{},{amount},{cur},{},{},{},{}",
            text(0)?,
            text(1)?,
            text(4)?,
            text(5)?,
            text(6)?,
            if r.get(7)? { "yes" } else { "" }
        )?;
        n += 1;
    }
    out.flush()?;
    Ok(n)
}

/// Quote a CSV field. A leading = + - or @ gets an apostrophe so spreadsheets do not run bank
/// text as a formula
fn field(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@']) {
        format!("'{s}")
    } else {
        s.to_owned()
    };
    if s.contains(['"', ',', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::{ledger, txn};

    #[test]
    fn backup_and_export_round_trip() {
        let c = ledger();
        txn(&c, "2026-12-01", -1234, "Bob \"B\", Inc", Some("Other"));
        txn(&c, "2026-12-02", 500, "=HYPERLINK(1)", None);
        let dir = std::env::temp_dir().join(format!("fin-backup-test-{}", std::process::id()));
        let db = dir.join("copy.db");
        backup(&c, &db).unwrap();
        assert!(backup(&c, &db).is_err());
        let copy = crate::db::open(&db).unwrap();
        let n: i64 = copy
            .query_row("SELECT COUNT(*) FROM transactions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 2);
        drop(copy);
        let csv = dir.join("t.csv");
        assert_eq!(export_csv(&c, &csv).unwrap(), 2);
        let text = std::fs::read_to_string(&csv).unwrap();
        assert!(text.contains("-12.34,CAD,\"Bob \"\"B\"\", Inc\""));
        assert!(text.contains("'=HYPERLINK(1)"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
