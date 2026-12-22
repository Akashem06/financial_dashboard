/************************************************************************************************
 * @file   recurring.rs
 *
 * @brief  Find subscriptions and other regular charges, with what they cost a year
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 *
 * @details A merchant is recurring when its gaps fit one cadence and its amounts are stable.
 *          Medians are used for both, so one late payment or one odd amount does not hide it.
 ************************************************************************************************/
//! Find subscriptions and other regular charges, with what they cost a year

use super::{date, iso, median_i64};
use crate::alerts::checks::{charges, Charge};
use anyhow::Result;
use chrono::{Duration, Months, NaiveDate};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::BTreeMap;

/// Days of history searched, a bit over a year
const LOOKBACK_DAYS: i64 = 400;

/// Charges needed before a pattern counts
const MIN_CHARGES: usize = 3;

/// Percent of gaps that must fit the cadence
const REGULAR_PCT: usize = 75;

/// Percent a charge may differ from the median and still count as the same price
const AMOUNT_PCT: i64 = 25;

/// How often a charge repeats
struct Cadence {
    /// Name shown to the user
    name: &'static str,
    /// Accepted days between charges
    days: std::ops::RangeInclusive<i64>,
    /// Charges in a year
    per_year: i64,
}

/// Cadences tried, the ranges do not overlap
const CADENCES: [Cadence; 4] = [
    Cadence {
        name: "weekly",
        days: 6..=8,
        per_year: 52,
    },
    Cadence {
        name: "every two weeks",
        days: 13..=16,
        per_year: 26,
    },
    Cadence {
        name: "monthly",
        days: 26..=35,
        per_year: 12,
    },
    Cadence {
        name: "quarterly",
        days: 85..=97,
        per_year: 4,
    },
];

/// A charge that repeats on a schedule
#[derive(Debug, Clone, Serialize)]
pub struct Series {
    /// Normalized merchant key
    pub merchant_key: String,
    /// Display name
    pub merchant: String,
    /// Category of the latest charge
    pub category: Option<String>,
    /// Cadence name
    pub cadence: &'static str,
    /// Charges seen
    pub count: usize,
    /// First charge seen
    pub first_date: String,
    /// Latest charge
    pub last_date: String,
    /// Next expected charge, None once it looks cancelled
    pub next_date: Option<String>,
    /// Native currency
    pub currency: String,
    /// Latest amount, native, positive
    pub amount_minor: i64,
    /// Latest amount in the reporting currency
    pub amount_report_minor: i64,
    /// Yearly cost at the latest price, reporting currency
    pub yearly_report_minor: i64,
    /// False when the next charge is well overdue
    pub active: bool,
}

/// Every regular charge known on `as_of`, active first, then by yearly cost
///
/// # Errors
/// Returns an error if a query fails
pub fn list(conn: &Connection, as_of: NaiveDate) -> Result<Vec<Series>> {
    let all = charges(conn, &iso(as_of - Duration::days(LOOKBACK_DAYS)))?;
    Ok(detect(&all, as_of))
}

/// Find the regular series among charges posted up to `as_of`
pub(crate) fn detect(all: &[Charge], as_of: NaiveDate) -> Vec<Series> {
    let end = iso(as_of);
    let mut groups: BTreeMap<(&str, &str), Vec<&Charge>> = BTreeMap::new();
    for c in all.iter().filter(|c| c.date <= end && !c.refunded) {
        if let Some(k) = c.merchant_key.as_deref().filter(|k| !k.is_empty()) {
            groups.entry((k, &c.currency)).or_default().push(c);
        }
    }
    let mut out: Vec<Series> = groups
        .into_iter()
        .filter_map(|((key, _), s)| series(key, &s, as_of))
        .collect();
    out.sort_by_key(|s| (!s.active, -s.yearly_report_minor));
    out
}

fn series(key: &str, s: &[&Charge], as_of: NaiveDate) -> Option<Series> {
    if s.len() < MIN_CHARGES {
        return None;
    }
    let dates: Vec<NaiveDate> = s.iter().filter_map(|c| date(&c.date)).collect();
    let gaps: Vec<i64> = dates.windows(2).map(|w| (w[1] - w[0]).num_days()).collect();
    let typical_gap = median_i64(&gaps);
    let cadence = CADENCES.iter().find(|c| c.days.contains(&typical_gap))?;
    let fits = gaps.iter().filter(|g| cadence.days.contains(g)).count();
    if fits * 100 < gaps.len() * REGULAR_PCT {
        return None;
    }

    let amounts: Vec<i64> = s.iter().map(|c| c.amount_minor.abs()).collect();
    let typical = median_i64(&amounts);
    let stable = amounts
        .iter()
        .filter(|a| (*a - typical).abs() * 100 <= typical * AMOUNT_PCT)
        .count();
    if stable * 3 < amounts.len() * 2 {
        return None;
    }

    let (first, last) = (s.first()?, s.last()?);
    let last_day = *dates.last()?;
    let active = (as_of - last_day).num_days() * 2 <= typical_gap * 3;
    let next = match cadence.per_year {
        12 => last_day.checked_add_months(Months::new(1)),
        4 => last_day.checked_add_months(Months::new(3)),
        _ => Some(last_day + Duration::days(typical_gap)),
    };
    let amount_report = last.report_minor.unwrap_or(0).abs();
    Some(Series {
        merchant_key: key.to_owned(),
        merchant: last.merchant.clone(),
        category: last.category.clone(),
        cadence: cadence.name,
        count: s.len(),
        first_date: first.date.clone(),
        last_date: last.date.clone(),
        next_date: next.filter(|_| active).map(iso),
        currency: last.currency.clone(),
        amount_minor: last.amount_minor.abs(),
        amount_report_minor: amount_report,
        yearly_report_minor: amount_report * cadence.per_year,
        active,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::{ledger, txn};

    #[test]
    fn finds_monthly_and_ignores_irregular() {
        let c = ledger();
        for (m, amt) in [("08", -1000), ("09", -1000), ("10", -1000), ("11", -1200)] {
            txn(&c, &format!("2026-{m}-05"), amt, "Streamly", None);
        }
        /* Regular visits with wild amounts are shopping, not a subscription */
        for (d, amt) in [("01", -900), ("08", -7000), ("15", -2500), ("22", -300)] {
            txn(&c, &format!("2026-11-{d}"), amt, "Grocer", None);
        }
        for d in ["2026-08-01", "2026-08-03", "2026-11-20"] {
            txn(&c, d, -500, "Cafe", None);
        }
        let s = list(&c, date("2026-11-25").unwrap()).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].cadence, s[0].yearly_report_minor), ("monthly", 14400));
        assert_eq!(s[0].next_date.as_deref(), Some("2026-12-05"));
        assert!(!list(&c, date("2027-02-01").unwrap()).unwrap()[0].active);
    }
}
