/************************************************************************************************
 * @file   settings.rs
 *
 * @brief  Key value settings, including the reporting currency
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Key value settings, including the reporting currency

use crate::money::Currency;
use anyhow::{anyhow, Result};
use rusqlite::{Connection, OptionalExtension};

/// Settings key for the currency reports are shown in
const REPORTING: &str = "reporting_currency";

/// Read a setting
///
/// # Errors
/// Returns an error if the query fails
pub fn get(conn: &Connection, key: &str) -> Result<Option<String>> {
    let mut stmt = conn.prepare_cached("SELECT value FROM settings WHERE key = ?1")?;
    Ok(stmt.query_row([key], |r| r.get(0)).optional()?)
}

/// Write a setting
///
/// # Errors
/// Returns an error if the write fails
pub fn set(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [key, value],
    )?;
    Ok(())
}

/// Currency every report converts to, CAD until the user picks another
///
/// # Errors
/// Returns an error if the query fails
pub fn reporting_currency(conn: &Connection) -> Result<Currency> {
    Ok(get(conn, REPORTING)?
        .and_then(|s| s.parse().ok())
        .unwrap_or(Currency::CAD))
}

/// Change the reporting currency. Stored amounts stay native, only reports change
///
/// # Errors
/// Returns an error for an unknown code or one the rate source does not publish
pub fn set_reporting_currency(conn: &Connection, code: &str) -> Result<()> {
    let c: Currency = code.parse()?;
    if c != Currency::CAD && !crate::fx::is_published(c.code()) {
        return Err(anyhow!(
            "no exchange rates are published for {c}, it cannot be used for reports"
        ));
    }
    set(conn, REPORTING, c.code())
}
