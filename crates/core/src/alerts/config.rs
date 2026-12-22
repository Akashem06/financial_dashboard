/************************************************************************************************
 * @file   config.rs
 *
 * @brief  User thresholds for the alert checks, stored as JSON in settings
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! User thresholds for the alert checks, stored as JSON in settings

use anyhow::{anyhow, Result};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Settings key the config lives under
const KEY: &str = "alerts.config";

/// Thresholds every check reads. Missing fields take their defaults, so new knobs never break
/// an old config
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertConfig {
    /// Check ids that never run
    pub disabled: Vec<String>,
    /// Days back the per-transaction checks look (unusual, duplicate, price change)
    pub lookback_days: i64,
    /// Budget warning line, percent of the month's budget
    pub budget_warn_pct: i64,
    /// Categories the budget check skips, lumpy ones like rent
    pub budget_ignore: Vec<String>,
    /// Account name to low-balance line in that account's minor units. Chequing and savings
    /// accounts without an entry warn only when they go below zero
    pub low_balance: BTreeMap<String, i64>,
    /// Months of typical spending that cash should cover before the runway check warns
    pub runway_months: i64,
    /// Modified z-score above which a charge is unusual (3.5 per Iglewicz and Hoaglin)
    pub unusual_z: f64,
    /// Smallest charge the unusual check flags, reporting currency minor units
    pub unusual_min_report: i64,
    /// Smallest charge the duplicate check flags, reporting currency minor units
    pub duplicate_min_report: i64,
    /// Fewest past charges in a category before the unusual check trusts it
    pub unusual_min_history: usize,
    /// Days without a sync before an account counts as stale
    pub stale_days: i64,
    /// Uncategorized transactions before the review backlog warns
    pub review_backlog: i64,
}

impl Default for AlertConfig {
    fn default() -> Self {
        AlertConfig {
            disabled: Vec::new(),
            lookback_days: 14,
            budget_warn_pct: 80,
            budget_ignore: vec!["Rent".into()],
            low_balance: BTreeMap::new(),
            runway_months: 3,
            unusual_z: 3.5,
            unusual_min_report: 5000,
            unusual_min_history: 10,
            duplicate_min_report: 1000,
            stale_days: 10,
            review_backlog: 15,
        }
    }
}

impl AlertConfig {
    /// Read the stored config, defaults when none is saved
    ///
    /// # Errors
    /// Returns an error if the stored JSON does not parse
    pub fn load(conn: &Connection) -> Result<AlertConfig> {
        let raw: Option<String> = conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [KEY], |r| {
                r.get(0)
            })
            .optional()?;
        match raw {
            Some(s) => serde_json::from_str(&s).map_err(|e| anyhow!("bad {KEY} setting: {e}")),
            None => Ok(AlertConfig::default()),
        }
    }

    /// Save the whole config
    ///
    /// # Errors
    /// Returns an error if the write fails
    pub fn save(&self, conn: &Connection) -> Result<()> {
        conn.execute(
            "INSERT INTO settings(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            rusqlite::params![KEY, serde_json::to_string(self)?],
        )?;
        Ok(())
    }

    /// Set one field from a JSON value, e.g. ("stale_days", "14") or ("budget_ignore", "[]").
    /// A bare word that is not JSON is taken as a string
    ///
    /// # Errors
    /// Returns an error for an unknown field or a value of the wrong type
    pub fn set_field(&mut self, field: &str, value: &str) -> Result<()> {
        let mut obj = serde_json::to_value(&*self)?;
        let map = obj
            .as_object_mut()
            .ok_or_else(|| anyhow!("config is not an object"))?;
        if !map.contains_key(field) {
            let known: Vec<&str> = map.keys().map(String::as_str).collect();
            return Err(anyhow!(
                "unknown field {field:?}, known: {}",
                known.join(", ")
            ));
        }
        let v = serde_json::from_str(value)
            .unwrap_or_else(|_| serde_json::Value::String(value.to_owned()));
        map.insert(field.to_owned(), v);
        *self = serde_json::from_value(obj).map_err(|e| anyhow!("bad value for {field}: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_field_checks_name_and_type() {
        let mut c = AlertConfig::default();
        c.set_field("stale_days", "21").unwrap();
        assert_eq!(c.stale_days, 21);
        c.set_field("low_balance", r#"{"CIBC Chequing": 50000}"#)
            .unwrap();
        assert_eq!(c.low_balance["CIBC Chequing"], 50000);
        assert!(c.set_field("nope", "1").is_err());
        assert!(c.set_field("stale_days", "soon").is_err());
    }

    #[test]
    fn missing_fields_take_defaults() {
        let c: AlertConfig = serde_json::from_str(r#"{"stale_days": 3}"#).unwrap();
        assert_eq!((c.stale_days, c.lookback_days), (3, 14));
    }
}
