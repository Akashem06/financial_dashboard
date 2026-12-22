/************************************************************************************************
 * @file   accounts.rs
 *
 * @brief  Create and edit accounts and their known balances
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Create and edit accounts and their known balances

use crate::money::{Currency, Money};
use anyhow::{anyhow, bail, Result};
use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

/// Account kinds the schema allows
pub const KINDS: &[&str] = &[
    "chequing",
    "savings",
    "credit_card",
    "investment",
    "loan",
    "cash",
];

/// An account as the setup page shows it
#[derive(Debug, Serialize)]
pub struct Account {
    /// Row id
    pub id: i64,
    /// Unique name
    pub name: String,
    /// Bank or issuer
    pub institution: String,
    /// One of `KINDS`
    pub kind: String,
    /// ISO currency code
    pub currency: String,
    /// Hidden from reports when true
    pub archived: bool,
    /// Date it was opened, counts as nothing before
    pub opened_on: Option<String>,
    /// Yearly simple interest in basis points
    pub interest_rate_bps: Option<i64>,
    /// Transactions imported
    pub tx_count: i64,
    /// Last import date
    pub last_import: Option<String>,
    /// Latest balance entered by hand, minor units
    pub balance_minor: Option<i64>,
    /// Date of that balance
    pub balance_date: Option<String>,
}

/// Every account, archived last
///
/// # Errors
/// Returns an error if the query fails
pub fn list(conn: &Connection) -> Result<Vec<Account>> {
    let mut stmt = conn.prepare(
        "SELECT a.id, a.name, a.institution, a.kind, a.currency, a.archived, a.opened_on,
                a.interest_rate_bps,
                (SELECT COUNT(*) FROM transactions t WHERE t.account_id = a.id),
                (SELECT MAX(date(imported_at)) FROM raw_imports r WHERE r.account_id = a.id),
                s.balance_minor, s.date
         FROM accounts a
         LEFT JOIN balance_snapshots s ON s.account_id = a.id AND s.date =
              (SELECT MAX(date) FROM balance_snapshots WHERE account_id = a.id)
         GROUP BY a.id ORDER BY a.archived, a.name",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Account {
                id: r.get(0)?,
                name: r.get(1)?,
                institution: r.get(2)?,
                kind: r.get(3)?,
                currency: r.get(4)?,
                archived: r.get(5)?,
                opened_on: r.get(6)?,
                interest_rate_bps: r.get(7)?,
                tx_count: r.get(8)?,
                last_import: r.get(9)?,
                balance_minor: r.get(10)?,
                balance_date: r.get(11)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// New account details from the user
#[derive(Debug, Deserialize)]
pub struct NewAccount {
    /// Unique name
    pub name: String,
    /// Bank or issuer
    pub institution: String,
    /// One of `KINDS`
    pub kind: String,
    /// ISO currency code
    pub currency: String,
}

/// Add an account, returns its id
///
/// # Errors
/// Returns an error for a taken name, an unknown kind or an unknown currency
pub fn add(conn: &Connection, a: &NewAccount) -> Result<i64> {
    let name = a.name.trim();
    if name.is_empty() {
        bail!("the account needs a name");
    }
    if !KINDS.contains(&a.kind.as_str()) {
        bail!("unknown kind {:?}, one of {}", a.kind, KINDS.join(", "));
    }
    let cur: Currency = a.currency.parse()?;
    let taken: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE name = ?1)",
        [name],
        |r| r.get(0),
    )?;
    if taken {
        bail!("there is already an account named {name:?}");
    }
    conn.execute(
        "INSERT INTO accounts(name, institution, kind, currency) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![name, a.institution.trim(), a.kind, cur.code()],
    )?;
    Ok(conn.last_insert_rowid())
}

fn valid_date(d: &str) -> Result<()> {
    NaiveDate::parse_from_str(d, "%Y-%m-%d")
        .map(|_| ())
        .map_err(|_| anyhow!("bad date {d:?}, use YYYY-MM-DD"))
}

/// Record a known balance at the end of a date. `amount` is a decimal, negative for debt
///
/// # Errors
/// Returns an error for a bad date, amount or account
pub fn set_balance(conn: &Connection, id: i64, date: &str, amount: &str) -> Result<()> {
    valid_date(date)?;
    let cur: Option<String> = conn
        .query_row("SELECT currency FROM accounts WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    let cur: Currency = cur.ok_or_else(|| anyhow!("no such account"))?.parse()?;
    let m = Money::from_decimal_str(amount, cur)?;
    conn.execute(
        "INSERT OR REPLACE INTO balance_snapshots(account_id, date, balance_minor, source)
         VALUES (?1, ?2, ?3, 'manual')",
        rusqlite::params![id, date, m.amount_minor],
    )?;
    Ok(())
}

/// Update the optional details of an account, None clears a field
///
/// # Errors
/// Returns an error for a bad date or a negative rate
pub fn set_details(
    conn: &Connection,
    id: i64,
    opened_on: Option<&str>,
    interest_rate_bps: Option<i64>,
    archived: bool,
) -> Result<()> {
    if let Some(d) = opened_on {
        valid_date(d)?;
    }
    if interest_rate_bps.is_some_and(|b| !(0..=10_000).contains(&b)) {
        bail!("interest must be between 0 and 100 percent");
    }
    conn.execute(
        "UPDATE accounts SET opened_on = ?2, interest_rate_bps = ?3, archived = ?4 WHERE id = ?1",
        rusqlite::params![
            id,
            opened_on,
            interest_rate_bps.filter(|b| *b > 0),
            archived
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::ledger;

    #[test]
    fn add_and_set_opening_balance() {
        let c = ledger();
        let new = |name: &str, cur: &str| NewAccount {
            name: name.into(),
            institution: "B".into(),
            kind: "savings".into(),
            currency: cur.into(),
        };
        let id = add(&c, &new("Yen", "JPY")).unwrap();
        assert!(add(&c, &new("Yen", "JPY")).is_err());
        assert!(add(&c, &new("Odd", "ZZZ")).is_err());
        set_balance(&c, id, "2026-12-01", "12000").unwrap();
        assert!(set_balance(&c, id, "12/01/2026", "1").is_err());
        let a = list(&c).unwrap().into_iter().find(|a| a.id == id).unwrap();
        assert_eq!((a.balance_minor, a.currency.as_str()), (Some(12000), "JPY"));
    }
}
