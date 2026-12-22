/************************************************************************************************
 * @file   places.rs
 *
 * @brief  Cost of living per named period and per city
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Cost of living per named period and per city

use super::{date, iso, median_i64};
use crate::fx;
use crate::query::{self, DateRange};
use anyhow::{anyhow, bail, Result};
use chrono::NaiveDate;
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Period kinds the schema allows
pub const KINDS: &[&str] = &["term", "coop", "trip", "custom"];

/// Categories listed per period
const TOP_CATEGORIES: usize = 4;

/// Days with spending before a city is listed
const MIN_CITY_DAYS: usize = 3;

/// A named stretch of time, e.g. a term in Madrid
#[derive(Debug, Serialize)]
pub struct Period {
    /// Row id
    pub id: i64,
    /// Name
    pub name: String,
    /// First day
    pub start_date: String,
    /// Last day
    pub end_date: String,
    /// One of `KINDS`
    pub kind: String,
}

/// What a period cost
#[derive(Debug, Serialize)]
pub struct PeriodCost {
    /// The period
    pub period: Period,
    /// Days elapsed so far
    pub days: i64,
    /// Total spent
    pub total_minor: i64,
    /// Average per day, the number to compare places with
    pub per_day_minor: i64,
    /// Average per day without rent, which is paid in lumps and often elsewhere
    pub per_day_no_rent_minor: i64,
    /// Biggest categories and their per-day cost
    pub top: Vec<(String, i64)>,
}

/// Spending by merchant city
#[derive(Debug, Serialize)]
pub struct CityCost {
    /// City as the bank writes it, upper case, some banks cut it short
    pub city: String,
    /// Days with a purchase there
    pub days: usize,
    /// Total spent there
    pub total_minor: i64,
    /// Typical total on a day with a purchase
    pub median_day_minor: i64,
}

/// Add a period, returns its id
///
/// # Errors
/// Returns an error for an empty name, bad dates or an unknown kind
pub fn add(conn: &Connection, name: &str, start: &str, end: &str, kind: &str) -> Result<i64> {
    let name = name.trim();
    if name.is_empty() {
        bail!("the period needs a name");
    }
    if !KINDS.contains(&kind) {
        bail!("unknown kind {kind:?}, one of {}", KINDS.join(", "));
    }
    let parse = |d: &str| date(d).ok_or_else(|| anyhow!("bad date {d:?}, use YYYY-MM-DD"));
    if parse(end)? < parse(start)? {
        bail!("the period ends before it starts");
    }
    conn.execute(
        "INSERT INTO periods(name, start_date, end_date, kind) VALUES (?1, ?2, ?3, ?4)",
        [name, start, end, kind],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Delete a period, no transactions are touched
///
/// # Errors
/// Returns an error if the delete fails
pub fn remove(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM periods WHERE id = ?1", [id])?;
    Ok(())
}

/// Cost of every period that has started, newest first
///
/// # Errors
/// Returns an error if a query fails
pub fn periods(conn: &Connection, as_of: NaiveDate) -> Result<Vec<PeriodCost>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, start_date, end_date, kind FROM periods ORDER BY start_date DESC",
    )?;
    let all: Vec<Period> = stmt
        .query_map([], |r| {
            Ok(Period {
                id: r.get(0)?,
                name: r.get(1)?,
                start_date: r.get(2)?,
                end_date: r.get(3)?,
                kind: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let rent: Option<String> = conn.query_row(
        "SELECT MAX(name) FROM categories WHERE builtin = 'Rent'",
        [],
        |r| r.get(0),
    )?;

    all.into_iter()
        .map(|p| cost(conn, p, as_of, rent.as_deref()))
        .collect()
}

fn cost(
    conn: &Connection,
    period: Period,
    as_of: NaiveDate,
    rent: Option<&str>,
) -> Result<PeriodCost> {
    let end = period.end_date.clone().min(iso(as_of));
    let days = date(&period.start_date)
        .zip(date(&end))
        .map_or(0, |(s, e)| (e - s).num_days() + 1)
        .max(0);
    let range = DateRange {
        start: period.start_date.clone(),
        end,
    };
    let spend = query::spending_by_category(conn, &range)?;
    let sum = |skip: Option<&str>| -> i64 {
        spend
            .iter()
            .filter(|s| Some(s.category.as_str()) != skip)
            .map(|s| -s.amount_report_minor)
            .sum()
    };
    let total = sum(None);
    let per_day = |v: i64| v / days.max(1);
    Ok(PeriodCost {
        days,
        total_minor: total,
        per_day_minor: per_day(total),
        per_day_no_rent_minor: per_day(rent.map_or(total, |r| sum(Some(r)))),
        top: spend
            .iter()
            .take(TOP_CATEGORIES)
            .map(|s| (s.category.clone(), per_day(-s.amount_report_minor)))
            .collect(),
        period,
    })
}

/// Spending per merchant city, most days first. Rent, transfers and online orders carry no city
///
/// # Errors
/// Returns an error if a query fails
pub fn cities(conn: &Connection, as_of: NaiveDate) -> Result<Vec<CityCost>> {
    let mut stmt = conn.prepare(
        "SELECT UPPER(TRIM(t.merchant_city)), t.posted_date, t.amount_minor, t.currency
         FROM transactions t LEFT JOIN categories c ON c.id = t.category_id
         WHERE t.posted_date <= ?1 AND TRIM(COALESCE(t.merchant_city, '')) != ''
           AND t.transfer_group_id IS NULL AND (c.kind IS NULL OR c.kind = 'expense')
           AND (t.amount_minor < 0 OR t.refund_of_id IS NOT NULL)",
    )?;
    let rows: Vec<(String, String, i64, String)> = stmt
        .query_map([iso(as_of)], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut map: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
    for (city, day, amount, cur) in rows {
        if let Some(v) = fx::to_report_minor(conn, amount, &cur, &day)? {
            *map.entry(city).or_default().entry(day).or_default() -= v;
        }
    }
    let mut out: Vec<CityCost> = map
        .into_iter()
        .filter(|(_, d)| d.keys().collect::<BTreeSet<_>>().len() >= MIN_CITY_DAYS)
        .map(|(city, d)| {
            let v: Vec<i64> = d.into_values().collect();
            CityCost {
                city,
                days: v.len(),
                total_minor: v.iter().sum(),
                median_day_minor: median_i64(&v),
            }
        })
        .collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.days));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::{ledger, txn};

    #[test]
    fn period_cost_per_day_splits_rent() {
        let c = ledger();
        txn(&c, "2026-11-01", -90_000, "Landlord", Some("Rent"));
        txn(&c, "2026-11-05", -10_000, "Grocer", Some("Groceries"));
        txn(&c, "2026-12-05", -77_000, "Grocer", Some("Groceries"));
        add(&c, "November", "2026-11-01", "2026-11-10", "custom").unwrap();
        assert!(add(&c, "Bad", "2026-11-10", "2026-11-01", "trip").is_err());
        let p = periods(&c, date("2026-12-19").unwrap()).unwrap();
        assert_eq!((p[0].days, p[0].per_day_minor), (10, 10_000));
        assert_eq!(p[0].per_day_no_rent_minor, 1000);
        assert_eq!(p[0].top[0].0, "Rent");
    }
}
