/************************************************************************************************
 * @file   forecast.rs
 *
 * @brief  Month-end spending forecast with an 80% band
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 *
 * @details Total = spent so far + known bills still due + day-to-day spending. Day-to-day is
 *          bootstrapped, each remaining day draws a random past day of the same type (weekday or
 *          weekend) from the last 90. Repeating that many times gives the spread directly, with
 *          no assumption that spending is bell shaped, which it is not.
 *          Days are treated as independent, so a trip (many dear days in a row) is underestimated.
 ************************************************************************************************/
//! Month-end spending forecast with an 80% band

use super::{date, iso, month_end, month_start, percentile, recurring, Rng};
use crate::alerts::checks::{charges, Charge};
use anyhow::Result;
use chrono::{Datelike, Duration, NaiveDate, Weekday};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Past days the bootstrap draws from
const POOL_DAYS: i64 = 90;

/// Fewest days of history for a forecast
const MIN_POOL_DAYS: i64 = 30;

/// Simulated month ends
const DRAWS: usize = 4000;

/// Day of the month the backtest forecasts from
const BACKTEST_DAY: i64 = 15;

/// Past months the backtest covers
const BACKTEST_MONTHS: usize = 6;

/// A regular charge expected before the month ends
#[derive(Debug, Serialize)]
pub struct Bill {
    /// Display name
    pub merchant: String,
    /// Expected date
    pub date: String,
    /// Reporting currency, positive
    pub amount_minor: i64,
}

/// Where this month's spending is heading
#[derive(Debug, Serialize)]
pub struct Forecast {
    /// YYYY-MM
    pub month: String,
    /// Spent up to the forecast date
    pub spent_minor: i64,
    /// Days left after it
    pub days_left: i64,
    /// Known bills still due
    pub bills: Vec<Bill>,
    /// 10th percentile of the month total
    pub low_minor: i64,
    /// Median of the month total
    pub mid_minor: i64,
    /// 90th percentile of the month total
    pub high_minor: i64,
    /// Days of history drawn from
    pub pool_days: i64,
}

/// How a past month's forecast turned out
#[derive(Debug, Serialize)]
pub struct Backtest {
    /// YYYY-MM
    pub month: String,
    /// Band forecast on the 15th
    pub low_minor: i64,
    /// Median forecast on the 15th
    pub mid_minor: i64,
    /// Top of the band
    pub high_minor: i64,
    /// What the month came to
    pub actual_minor: i64,
    /// Actual landed inside the band
    pub hit: bool,
}

/// Forecast plus its record on past months
#[derive(Debug, Serialize)]
pub struct Report {
    /// Current month, None with too little history
    pub current: Option<Forecast>,
    /// Past months, oldest first
    pub backtest: Vec<Backtest>,
}

/// Forecast the month of `as_of` and check the method against earlier months
///
/// # Errors
/// Returns an error if a query fails
pub fn report(conn: &Connection, as_of: NaiveDate) -> Result<Report> {
    let all = charges(conn, "1900-01-01")?;
    let mut backtest = Vec::new();
    let mut end = month_start(as_of) - Duration::days(1);
    for _ in 0..BACKTEST_MONTHS {
        let start = month_start(end);
        let Some(f) = forecast(&all, start + Duration::days(BACKTEST_DAY - 1)) else {
            break;
        };
        let actual = total(&all, start, end);
        backtest.push(Backtest {
            month: f.month,
            low_minor: f.low_minor,
            mid_minor: f.mid_minor,
            high_minor: f.high_minor,
            actual_minor: actual,
            hit: (f.low_minor..=f.high_minor).contains(&actual),
        });
        end = start - Duration::days(1);
    }
    backtest.reverse();
    Ok(Report {
        current: forecast(&all, as_of),
        backtest,
    })
}

/// Spending between two dates inclusive, refunded charges left out
fn total(all: &[Charge], from: NaiveDate, to: NaiveDate) -> i64 {
    let (from, to) = (iso(from), iso(to));
    all.iter()
        .filter(|c| !c.refunded && c.date >= from && c.date <= to)
        .filter_map(|c| c.report_minor)
        .map(i64::abs)
        .sum()
}

fn is_weekend(d: NaiveDate) -> bool {
    matches!(d.weekday(), Weekday::Sat | Weekday::Sun)
}

/// Forecast using only charges posted up to `as_of`
fn forecast(all: &[Charge], as_of: NaiveDate) -> Option<Forecast> {
    let first = all.iter().find_map(|c| date(&c.date))?;
    let pool_days = (as_of - first).num_days().min(POOL_DAYS);
    if pool_days < MIN_POOL_DAYS {
        return None;
    }
    let end = month_end(as_of);
    let since = iso(as_of - Duration::days(400));
    let known: Vec<Charge> = all
        .iter()
        .filter(|c| c.date >= since && c.date <= iso(as_of))
        .cloned()
        .collect();
    let series: Vec<_> = recurring::detect(&known, as_of)
        .into_iter()
        .filter(|s| s.active)
        .collect();

    let mut bills = Vec::new();
    for s in &series {
        /* A bill due a few days ago and not posted yet still counts */
        let Some(mut due) = s.next_date.as_deref().and_then(date) else {
            continue;
        };
        let step = date(&s.last_date).map_or(30, |l| (due - l).num_days().max(1));
        while due <= end {
            bills.push(Bill {
                merchant: s.merchant.clone(),
                date: iso(due.max(as_of)),
                amount_minor: s.amount_report_minor,
            });
            due += Duration::days(step);
        }
    }
    bills.sort_by(|a, b| a.date.cmp(&b.date));

    /* Day totals without the regular charges, quiet days count as zero */
    let regular: BTreeSet<&str> = series.iter().map(|s| s.merchant_key.as_str()).collect();
    let mut by_day: BTreeMap<NaiveDate, i64> = (0..pool_days)
        .map(|i| (as_of - Duration::days(i), 0))
        .collect();
    for c in known.iter().filter(|c| !c.refunded) {
        let is_regular = c
            .merchant_key
            .as_deref()
            .is_some_and(|k| regular.contains(k));
        if let (false, Some(d), Some(v)) = (is_regular, date(&c.date), c.report_minor) {
            if let Some(t) = by_day.get_mut(&d) {
                *t += v.abs();
            }
        }
    }
    let pool = |weekend: bool| -> Vec<i64> {
        by_day
            .iter()
            .filter(|(d, _)| is_weekend(**d) == weekend)
            .map(|(_, v)| *v)
            .collect()
    };
    let pools = [pool(false), pool(true)];

    let days_left = (end - as_of).num_days();
    let types: Vec<usize> = (1..=days_left)
        .map(|i| usize::from(is_weekend(as_of + Duration::days(i))))
        .collect();
    let spent = total(all, month_start(as_of), as_of);
    let fixed = spent + bills.iter().map(|b| b.amount_minor).sum::<i64>();
    let mut rng = Rng::new(u64::from(as_of.num_days_from_ce().unsigned_abs()));
    let mut totals: Vec<i64> = (0..DRAWS)
        .map(|_| {
            let day_to_day: i64 = types
                .iter()
                .map(|t| pools[*t][rng.below(pools[*t].len())])
                .sum();
            fixed + day_to_day
        })
        .collect();
    totals.sort_unstable();
    Some(Forecast {
        month: as_of.format("%Y-%m").to_string(),
        spent_minor: spent,
        days_left,
        bills,
        low_minor: percentile(&totals, 10),
        mid_minor: percentile(&totals, 50),
        high_minor: percentile(&totals, 90),
        pool_days,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::{ledger, txn};

    #[test]
    fn steady_spending_forecasts_exactly_and_adds_bills() {
        let c = ledger();
        let start = date("2026-07-01").unwrap();
        for i in 0..163 {
            /* Amounts alternate merchants so the daily habit is not a weekly series */
            let d = iso(start + Duration::days(i));
            txn(&c, &d, -1000, &format!("Shop {i}"), None);
        }
        for m in ["09", "10", "11"] {
            txn(&c, &format!("2026-{m}-20"), -5000, "Gym", None);
        }
        let r = report(&c, date("2026-12-10").unwrap()).unwrap();
        let f = r.current.unwrap();
        assert_eq!((f.spent_minor, f.days_left, f.bills.len()), (10_000, 21, 1));
        assert_eq!(
            (f.low_minor, f.mid_minor, f.high_minor),
            (36_000, 36_000, 36_000)
        );
        /* November 15 already knew the gym from two charges only, so it was missed by one bill */
        assert_eq!(r.backtest.last().unwrap().actual_minor, 35_000);
    }

    #[test]
    fn too_little_history_gives_none() {
        let c = ledger();
        txn(&c, "2026-12-01", -1000, "Shop", None);
        let r = report(&c, date("2026-12-10").unwrap()).unwrap();
        assert!(r.current.is_none() && r.backtest.is_empty());
    }
}
