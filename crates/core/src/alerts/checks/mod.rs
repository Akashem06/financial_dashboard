/************************************************************************************************
 * @file   mod.rs
 *
 * @brief  Registry of alert checks plus the charge loader they share
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Registry of alert checks plus the charge loader they share

mod balance;
mod budget;
mod data;
mod spending;

use super::Check;
use crate::fx;
use anyhow::Result;
use rusqlite::Connection;

/// Every check, in the order they run
pub fn registry() -> Vec<Box<dyn Check>> {
    vec![
        Box::new(budget::BudgetPace),
        Box::new(balance::LowBalance),
        Box::new(balance::Runway),
        Box::new(spending::Unusual),
        Box::new(spending::Duplicate),
        Box::new(spending::Recurring),
        Box::new(data::Stale),
        Box::new(data::Gaps),
        Box::new(data::ReviewBacklog),
    ]
}

/// A spending row as the checks see it
#[derive(Debug, Clone)]
pub(crate) struct Charge {
    /// Fingerprint, stable across rebuilds so it is safe in dedup keys
    pub fingerprint: String,
    /// Account row id
    pub account_id: i64,
    /// Account name
    pub account: String,
    /// Posted date YYYY-MM-DD
    pub date: String,
    /// Native amount, negative
    pub amount_minor: i64,
    /// Native currency
    pub currency: String,
    /// Amount in the reporting currency at the posted date, None when no rate is known
    pub report_minor: Option<i64>,
    /// Normalized merchant key
    pub merchant_key: Option<String>,
    /// Display name
    pub merchant: String,
    /// Category name
    pub category: Option<String>,
    /// A later refund links to this charge
    pub refunded: bool,
}

/// Every money-out row posted on or after `since`, transfers and refunds excluded, oldest first
pub(crate) fn charges(conn: &Connection, since: &str) -> Result<Vec<Charge>> {
    let mut stmt = conn.prepare(
        "SELECT t.fingerprint, t.account_id, a.name, t.posted_date, t.amount_minor, t.currency,
                t.merchant_key, COALESCE(t.merchant, t.merchant_key, t.description_raw),
                c.name,
                EXISTS(SELECT 1 FROM transactions r WHERE r.refund_of_id = t.id)
         FROM transactions t
         JOIN accounts a ON a.id = t.account_id
         LEFT JOIN categories c ON c.id = t.category_id
         WHERE t.posted_date >= ?1 AND t.amount_minor < 0
           AND t.transfer_group_id IS NULL AND t.refund_of_id IS NULL
           AND (c.kind IS NULL OR c.kind = 'expense')
         ORDER BY t.posted_date, t.id",
    )?;
    let rows: Vec<Charge> = stmt
        .query_map([since], |r| {
            Ok(Charge {
                fingerprint: r.get(0)?,
                account_id: r.get(1)?,
                account: r.get(2)?,
                date: r.get(3)?,
                amount_minor: r.get(4)?,
                currency: r.get(5)?,
                merchant_key: r.get(6)?,
                merchant: r.get(7)?,
                category: r.get(8)?,
                refunded: r.get(9)?,
                report_minor: None,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    rows.into_iter()
        .map(|mut c| {
            c.report_minor = fx::to_report_minor(conn, c.amount_minor, &c.currency, &c.date)?;
            Ok(c)
        })
        .collect()
}

/// Median of a non-empty slice, sorts it in place
pub(crate) fn median(xs: &mut [f64]) -> f64 {
    xs.sort_by(f64::total_cmp);
    let n = xs.len();
    if n % 2 == 1 {
        xs[n / 2]
    } else {
        (xs[n / 2 - 1] + xs[n / 2]) / 2.0
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    //! Small ledger builder for check tests

    use crate::db;
    use rusqlite::Connection;
    use std::path::Path;

    /// Fresh migrated ledger with one CAD chequing account (id 1)
    pub fn ledger() -> Connection {
        let c = db::open(Path::new(":memory:")).unwrap();
        db::migrate(&c).unwrap();
        c.execute(
            "INSERT INTO accounts(name, institution, kind, currency)
             VALUES ('Chequing', 'Bank', 'chequing', 'CAD')",
            [],
        )
        .unwrap();
        c
    }

    /// Insert one transaction, returns its id
    pub fn txn(
        c: &Connection,
        date: &str,
        amount: i64,
        merchant: &str,
        category: Option<&str>,
    ) -> i64 {
        let fp = format!("{date}:{amount}:{merchant}:{}", c.last_insert_rowid());
        c.execute(
            "INSERT INTO transactions(account_id, posted_date, amount_minor, currency,
                                      description_raw, merchant, merchant_key, category_id,
                                      fingerprint)
             VALUES (1, ?1, ?2, 'CAD', ?3, ?3, lower(?3),
                     (SELECT id FROM categories WHERE name = ?4), ?5)",
            rusqlite::params![date, amount, merchant, category, fp],
        )
        .unwrap();
        c.last_insert_rowid()
    }
}
