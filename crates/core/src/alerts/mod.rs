/************************************************************************************************
 * @file   mod.rs
 *
 * @brief  Alerts engine, checks find warnings and notifiers deliver them
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 *
 * @details Detection and delivery are split the same way connectors are plugins
 *          - A `Check` looks at the ledger and returns `Alert`s
 *          - `store` keeps each alert once, keyed by its dedup_key
 *          - A `Notifier` (ntfy, webhook) sends stored alerts to a channel
 *          - The `alerts` table itself is the in-app inbox
 ************************************************************************************************/
//! Alerts engine, checks find warnings and notifiers deliver them

pub mod checks;
pub mod config;
pub mod notify;

pub use config::AlertConfig;

use crate::money::{format_minor, Currency};
use crate::settings;
use anyhow::Result;
use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

/// How loud an alert is, ordered from quietest to loudest
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Worth knowing, no action needed
    Info,
    /// Something is drifting, act soon
    Warn,
    /// Act now
    Critical,
}

impl Severity {
    /// Name stored in the DB
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warn => "warn",
            Severity::Critical => "critical",
        }
    }

    /// Parse the DB name, unknown names read as info
    pub fn parse(s: &str) -> Severity {
        match s {
            "critical" => Severity::Critical,
            "warn" => Severity::Warn,
            _ => Severity::Info,
        }
    }
}

/// A warning a check found, not yet stored
#[derive(Debug, Clone, Serialize)]
pub struct Alert {
    /// Id of the check that raised it
    pub kind: String,
    /// Same key means same warning, so it is stored and sent once
    pub dedup_key: String,
    /// How loud it is
    pub severity: Severity,
    /// One line with no amounts or merchant names, safe for a lock screen
    pub title: String,
    /// Full detail for the inbox
    pub body: String,
    /// Structured detail for clients
    pub data: serde_json::Value,
}

/// What a check gets to look at
pub struct Ctx<'a> {
    /// Ledger connection
    pub conn: &'a Connection,
    /// Date the checks treat as today
    pub today: NaiveDate,
    /// User thresholds
    pub cfg: &'a AlertConfig,
}

impl Ctx<'_> {
    /// Currency report amounts are in
    pub fn report_currency(&self) -> String {
        settings::reporting_currency(self.conn)
            .unwrap_or(Currency::CAD)
            .to_string()
    }

    /// Today as YYYY-MM-DD
    pub fn today_str(&self) -> String {
        self.today.format("%Y-%m-%d").to_string()
    }

    /// Date `days` before today as YYYY-MM-DD
    pub fn days_ago(&self, days: i64) -> String {
        (self.today - chrono::Duration::days(days))
            .format("%Y-%m-%d")
            .to_string()
    }
}

/// One kind of warning. Adding a check means one new impl plus a line in `checks::registry`
pub trait Check {
    /// Stable id, used as the alert kind and in `AlertConfig::disabled`
    fn id(&self) -> &'static str;
    /// One line on what it watches, for `fin alerts checks`
    fn describe(&self) -> &'static str;
    /// Look at the ledger and return every warning that applies today
    ///
    /// # Errors
    /// Returns an error if a query fails, the other checks still run
    fn run(&self, ctx: &Ctx<'_>) -> Result<Vec<Alert>>;
}

/// An alert as stored in the inbox
#[derive(Debug, Clone, Serialize)]
pub struct StoredAlert {
    /// Row id
    pub id: i64,
    /// Id of the check that raised it
    pub kind: String,
    /// How loud it is
    pub severity: Severity,
    /// Push-safe line
    pub title: String,
    /// Full detail
    pub body: String,
    /// Structured detail
    pub data: serde_json::Value,
    /// UTC timestamp it was first raised
    pub created_at: String,
    /// When it was dismissed, None while open
    pub acked_at: Option<String>,
    /// Hidden until this date
    pub snoozed_until: Option<String>,
}

/// A check that failed, (check id, error)
pub type CheckFailure = (String, String);

/// What one `run` did
#[derive(Debug, Default, Serialize)]
pub struct RunReport {
    /// Alerts raised this run that were not stored before
    pub new: Vec<StoredAlert>,
    /// Alerts the checks found that were already stored
    pub repeats: usize,
    /// Checks that failed, (check id, error)
    pub errors: Vec<CheckFailure>,
    /// Channel sends
    pub delivery: notify::DeliveryStats,
}

/// Run every enabled check without storing or sending anything
///
/// # Errors
/// Returns an error if the config cannot be read
pub fn preview(conn: &Connection, today: NaiveDate) -> Result<(Vec<Alert>, Vec<CheckFailure>)> {
    let cfg = AlertConfig::load(conn)?;
    let ctx = Ctx {
        conn,
        today,
        cfg: &cfg,
    };
    let mut found = Vec::new();
    let mut errors = Vec::new();
    for check in checks::registry() {
        if cfg.disabled.iter().any(|d| d == check.id()) {
            continue;
        }
        match check.run(&ctx) {
            Ok(mut a) => found.append(&mut a),
            Err(e) => errors.push((check.id().to_owned(), e.to_string())),
        }
    }
    Ok((found, errors))
}

/// Run every check, store new alerts and send them to the enabled channels
///
/// # Errors
/// Returns an error if the DB cannot be read or written. Failed checks and sends are reported,
/// not raised
pub fn run(conn: &Connection, today: NaiveDate, send: bool) -> Result<RunReport> {
    let (found, errors) = preview(conn, today)?;
    let mut report = RunReport {
        errors,
        ..RunReport::default()
    };
    for alert in &found {
        match store(conn, alert)? {
            Some(id) => report.new.extend(get(conn, id)?),
            None => report.repeats += 1,
        }
    }
    if send {
        report.delivery = notify::dispatch(conn)?;
    }
    Ok(report)
}

/// Store an alert unless its dedup_key is already there. Returns the new row id
///
/// # Errors
/// Returns an error if the insert fails
pub fn store(conn: &Connection, a: &Alert) -> Result<Option<i64>> {
    let n = conn.execute(
        "INSERT OR IGNORE INTO alerts(kind, dedup_key, severity, title, body, data_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        rusqlite::params![
            a.kind,
            a.dedup_key,
            a.severity.as_str(),
            a.title,
            a.body,
            a.data.to_string()
        ],
    )?;
    Ok((n > 0).then(|| conn.last_insert_rowid()))
}

const SELECT_ALERT: &str = "SELECT id, kind, severity, title, body, data_json, created_at,
                                   acked_at, snoozed_until FROM alerts";

fn row_to_alert(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredAlert> {
    let data: String = r.get(5)?;
    Ok(StoredAlert {
        id: r.get(0)?,
        kind: r.get(1)?,
        severity: Severity::parse(&r.get::<_, String>(2)?),
        title: r.get(3)?,
        body: r.get(4)?,
        data: serde_json::from_str(&data).unwrap_or_default(),
        created_at: r.get(6)?,
        acked_at: r.get(7)?,
        snoozed_until: r.get(8)?,
    })
}

/// One stored alert by id
///
/// # Errors
/// Returns an error if the query fails
pub fn get(conn: &Connection, id: i64) -> Result<Option<StoredAlert>> {
    Ok(conn
        .query_row(&format!("{SELECT_ALERT} WHERE id = ?1"), [id], row_to_alert)
        .optional()?)
}

/// Inbox, newest first. Open alerts only unless `all`, snoozed ones hidden until their date
///
/// # Errors
/// Returns an error if the query fails
pub fn inbox(conn: &Connection, today: NaiveDate, all: bool) -> Result<Vec<StoredAlert>> {
    let sql = if all {
        format!("{SELECT_ALERT} ORDER BY created_at DESC, id DESC LIMIT 500")
    } else {
        format!(
            "{SELECT_ALERT} WHERE acked_at IS NULL
               AND (snoozed_until IS NULL OR snoozed_until <= ?1)
             ORDER BY created_at DESC, id DESC"
        )
    };
    let mut stmt = conn.prepare(&sql)?;
    let today = today.format("%Y-%m-%d").to_string();
    let rows = if all {
        stmt.query_map([], row_to_alert)?
            .collect::<rusqlite::Result<_>>()?
    } else {
        stmt.query_map([today], row_to_alert)?
            .collect::<rusqlite::Result<_>>()?
    };
    Ok(rows)
}

/// Number of open, unsnoozed alerts, for the nav badge
///
/// # Errors
/// Returns an error if the query fails
pub fn unread_count(conn: &Connection, today: NaiveDate) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM alerts WHERE acked_at IS NULL
           AND (snoozed_until IS NULL OR snoozed_until <= ?1)",
        [today.format("%Y-%m-%d").to_string()],
        |r| r.get(0),
    )?)
}

/// Dismiss one alert, or every open one when `id` is None. Snoozed alerts are hidden, so
/// dismissing all leaves them alone. Returns how many changed
///
/// # Errors
/// Returns an error if the update fails
pub fn ack(conn: &Connection, id: Option<i64>) -> Result<usize> {
    Ok(match id {
        Some(id) => conn.execute(
            "UPDATE alerts SET acked_at = datetime('now') WHERE id = ?1 AND acked_at IS NULL",
            [id],
        )?,
        None => conn.execute(
            "UPDATE alerts SET acked_at = datetime('now') WHERE acked_at IS NULL
               AND (snoozed_until IS NULL OR snoozed_until <= date('now', 'localtime'))",
            [],
        )?,
    })
}

/// Hide an alert until `until` (YYYY-MM-DD). Snoozed alerts are not pushed either
///
/// # Errors
/// Returns an error if the update fails
pub fn snooze(conn: &Connection, id: i64, until: NaiveDate) -> Result<usize> {
    Ok(conn.execute(
        "UPDATE alerts SET snoozed_until = ?2 WHERE id = ?1",
        rusqlite::params![id, until.format("%Y-%m-%d").to_string()],
    )?)
}

/// Format minor units as "CUR 1234.56" for alert bodies
pub fn fmt_money(minor: i64, currency: &str) -> String {
    let c = currency.parse().unwrap_or(Currency::CAD);
    format!("{currency} {}", format_minor(minor, c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use std::path::Path;

    fn conn() -> Connection {
        let c = db::open(Path::new(":memory:")).unwrap();
        db::migrate(&c).unwrap();
        c
    }

    fn alert(key: &str) -> Alert {
        Alert {
            kind: "test".into(),
            dedup_key: key.into(),
            severity: Severity::Warn,
            title: "t".into(),
            body: "b".into(),
            data: serde_json::json!({}),
        }
    }

    #[test]
    fn same_key_is_stored_once() {
        let c = conn();
        assert!(store(&c, &alert("a")).unwrap().is_some());
        assert!(store(&c, &alert("a")).unwrap().is_none());
        assert!(store(&c, &alert("b")).unwrap().is_some());
        assert_eq!(
            unread_count(&c, NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()).unwrap(),
            2
        );
    }

    #[test]
    fn ack_and_snooze_hide_from_inbox() {
        let c = conn();
        let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let a = store(&c, &alert("a")).unwrap().unwrap();
        let b = store(&c, &alert("b")).unwrap().unwrap();
        ack(&c, Some(a)).unwrap();
        snooze(&c, b, today + chrono::Duration::days(3)).unwrap();
        assert!(inbox(&c, today, false).unwrap().is_empty());
        assert_eq!(
            inbox(&c, today + chrono::Duration::days(3), false)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(inbox(&c, today, true).unwrap().len(), 2);
    }

    #[test]
    fn dismiss_all_keeps_snoozed() {
        let c = conn();
        store(&c, &alert("a")).unwrap();
        let b = store(&c, &alert("b")).unwrap().unwrap();
        snooze(&c, b, NaiveDate::from_ymd_opt(2999, 1, 1).unwrap()).unwrap();
        assert_eq!(ack(&c, None).unwrap(), 1);
        assert!(get(&c, b).unwrap().unwrap().acked_at.is_none());
    }

    #[test]
    fn money_format() {
        assert_eq!(fmt_money(-12345, "CAD"), "CAD -123.45");
        assert_eq!(fmt_money(7, "EUR"), "EUR 0.07");
    }
}
