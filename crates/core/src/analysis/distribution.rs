/************************************************************************************************
 * @file   distribution.rs
 *
 * @brief  Shape of daily spending, heavy tail, worst days, weekday against weekend
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 *
 * @details Daily spending is skewed, a few days hold most of the money, so the median describes a
 *          normal day and the mean does not. The weekend question uses a permutation test, shuffle
 *          the weekend label many times and count how often chance alone gives a gap this big.
 ************************************************************************************************/
//! Shape of daily spending, heavy tail, worst days, weekday against weekend

use super::{date, iso, median_i64, percentile, Rng};
use crate::alerts::checks::{charges, Charge};
use anyhow::Result;
use chrono::{Datelike, Duration, NaiveDate, Weekday};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::BTreeMap;

/// Label shuffles in the permutation test
const SHUFFLES: usize = 2000;

/// Percent of charges on weekends for an account to count as posting then, 2 days in 7 is 29
const WEEKEND_PCT: usize = 10;

/// Charges an account needs before that share means anything
const MIN_CHARGES: usize = 20;

/// Worst days listed
const WORST: usize = 5;

/// An expensive day
#[derive(Debug, Serialize)]
pub struct Day {
    /// YYYY-MM-DD
    pub date: String,
    /// Total spent
    pub amount_minor: i64,
    /// Merchant of the biggest charge
    pub top_merchant: String,
}

/// Daily spending statistics
#[derive(Debug, Serialize)]
pub struct Distribution {
    /// Days covered, quiet ones included
    pub days: usize,
    /// Days with no spending
    pub zero_days: usize,
    /// Average day
    pub mean_minor: i64,
    /// Typical day
    pub median_minor: i64,
    /// Nine days in ten are below this
    pub p90_minor: i64,
    /// Percent of all money spent on the top tenth of days
    pub top_tenth_pct: i64,
    /// Most expensive days
    pub worst: Vec<Day>,
    /// Weekend comparison, None when no account posts on weekends
    pub weekend: Option<Weekend>,
}

/// Weekday against weekend spending
#[derive(Debug, Serialize)]
pub struct Weekend {
    /// Accounts it covers, the others only post on business days
    pub accounts: Vec<String>,
    /// Days compared
    pub days: usize,
    /// Typical weekday
    pub weekday_median_minor: i64,
    /// Typical Saturday or Sunday
    pub weekend_median_minor: i64,
    /// Chance of a gap this big if the day type did not matter, percent
    pub p_pct: i64,
}

/// Daily spending over the `days` up to `as_of`. None when nothing was spent
///
/// # Errors
/// Returns an error if a query fails
pub fn daily(conn: &Connection, as_of: NaiveDate, days: i64) -> Result<Option<Distribution>> {
    let all = charges(conn, "1900-01-01")?;
    let Some(first) = all.first().and_then(|c| date(&c.date)) else {
        return Ok(None);
    };
    let start = first.max(as_of - Duration::days(days - 1));
    let mut by_day: BTreeMap<NaiveDate, (i64, i64, String)> = start
        .iter_days()
        .take_while(|d| *d <= as_of)
        .map(|d| (d, (0, 0, String::new())))
        .collect();
    for c in all.iter().filter(|c| !c.refunded) {
        let (Some(d), Some(v)) = (date(&c.date), c.report_minor.map(i64::abs)) else {
            continue;
        };
        if let Some(e) = by_day.get_mut(&d) {
            e.0 += v;
            if v > e.1 {
                e.1 = v;
                e.2.clone_from(&c.merchant);
            }
        }
    }
    let mut sorted: Vec<i64> = by_day.values().map(|v| v.0).collect();
    sorted.sort_unstable();
    let (n, total) = (sorted.len(), sorted.iter().sum::<i64>());
    if total == 0 {
        return Ok(None);
    }
    let mut worst: Vec<Day> = by_day
        .iter()
        .map(|(d, (v, _, m))| Day {
            date: iso(*d),
            amount_minor: *v,
            top_merchant: m.clone(),
        })
        .collect();
    worst.sort_by_key(|d| -d.amount_minor);
    worst.truncate(WORST);

    Ok(Some(Distribution {
        days: n,
        zero_days: sorted.iter().filter(|v| **v == 0).count(),
        mean_minor: total / n as i64,
        median_minor: median_i64(&sorted),
        p90_minor: percentile(&sorted, 90),
        top_tenth_pct: sorted[n - n.div_ceil(10)..].iter().sum::<i64>() * 100 / total,
        worst,
        weekend: weekend(&all, start, as_of),
    }))
}

fn is_weekend(d: NaiveDate) -> bool {
    matches!(d.weekday(), Weekday::Sat | Weekday::Sun)
}

/// Many banks post Saturday's purchases on Monday, which would look like quiet weekends.
/// Only accounts whose charges do land on weekends can answer the question
fn weekend(all: &[Charge], start: NaiveDate, as_of: NaiveDate) -> Option<Weekend> {
    let mut accounts: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let dated: Vec<(NaiveDate, &Charge)> = all
        .iter()
        .filter(|c| !c.refunded)
        .filter_map(|c| date(&c.date).map(|d| (d, c)))
        .filter(|(d, _)| (start..=as_of).contains(d))
        .collect();
    for (d, c) in &dated {
        let e = accounts.entry(&c.account).or_default();
        *e = (e.0 + 1, e.1 + usize::from(is_weekend(*d)));
    }
    accounts.retain(|_, (n, weekend)| *n >= MIN_CHARGES && *weekend * 100 >= *n * WEEKEND_PCT);
    let used = || {
        dated
            .iter()
            .filter(|(_, c)| accounts.contains_key(c.account.as_str()))
    };
    let first = used().map(|(d, _)| *d).min()?;
    let mut by_day: BTreeMap<NaiveDate, i64> = first
        .iter_days()
        .take_while(|d| *d <= as_of)
        .map(|d| (d, 0))
        .collect();
    for (d, c) in used() {
        *by_day.entry(*d).or_default() += c.report_minor.unwrap_or(0).abs();
    }
    let label: Vec<bool> = by_day.keys().map(|d| is_weekend(*d)).collect();
    let values: Vec<i64> = by_day.into_values().collect();
    let (weekday_median_minor, weekend_median_minor) = split_medians(&values, &label);
    Some(Weekend {
        accounts: accounts.keys().map(|a| (*a).to_owned()).collect(),
        days: values.len(),
        weekday_median_minor,
        weekend_median_minor,
        p_pct: permutation_p_pct(&values, &label),
    })
}

/// Medians of the days labelled false and true
fn split_medians(values: &[i64], label: &[bool]) -> (i64, i64) {
    let pick = |want: bool| -> Vec<i64> {
        values
            .iter()
            .zip(label)
            .filter(|(_, l)| **l == want)
            .map(|(v, _)| *v)
            .collect()
    };
    (median_i64(&pick(false)), median_i64(&pick(true)))
}

/// Two-sided p-value in percent, (hits + 1) / (shuffles + 1) so it is never exactly zero
fn permutation_p_pct(values: &[i64], label: &[bool]) -> i64 {
    let gap = |l: &[bool]| {
        let (a, b) = split_medians(values, l);
        (a - b).abs()
    };
    let observed = gap(label);
    let mut shuffled = label.to_vec();
    let mut rng = Rng::new(values.len() as u64);
    let mut hits = 0;
    for _ in 0..SHUFFLES {
        /* Fisher-Yates */
        for i in (1..shuffled.len()).rev() {
            shuffled.swap(i, rng.below(i + 1));
        }
        hits += usize::from(gap(&shuffled) >= observed);
    }
    ((hits + 1) * 100).div_ceil(SHUFFLES + 1) as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::{ledger, txn};

    #[test]
    fn finds_tail_and_weekend_gap() {
        let c = ledger();
        let start = date("2026-09-01").unwrap();
        for i in 0..70 {
            let d = start + Duration::days(i);
            let amt = if is_weekend(d) { -5000 } else { -1000 } - i % 7;
            txn(&c, &iso(d), amt, "Shop", None);
        }
        txn(&c, "2026-09-15", -900_000, "Airline", Some("Travel"));
        let d = daily(&c, date("2026-11-09").unwrap(), 365)
            .unwrap()
            .unwrap();
        assert_eq!((d.days, d.zero_days), (70, 0));
        assert_eq!(d.worst[0].top_merchant, "Airline");
        assert!(d.mean_minor > 10 * d.median_minor);
        assert!(d.top_tenth_pct > 80);
        assert!(d.weekend.unwrap().p_pct <= 1);
        /* A bank that only posts on business days says nothing about weekends */
        c.execute(
            "DELETE FROM transactions WHERE strftime('%w', posted_date) IN ('0', '6')",
            [],
        )
        .unwrap();
        let d = daily(&c, date("2026-11-09").unwrap(), 365)
            .unwrap()
            .unwrap();
        assert!(d.weekend.is_none());
    }

    #[test]
    fn no_gap_gives_a_large_p() {
        let values = vec![100; 60];
        let label: Vec<bool> = (0..60).map(|i| i % 7 > 4).collect();
        assert_eq!(permutation_p_pct(&values, &label), 100);
    }
}
