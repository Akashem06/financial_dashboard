/************************************************************************************************
 * @file   cashflow.rs
 *
 * @brief  Savings rate, burn, runway and loan payoff
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Savings rate, burn, runway and loan payoff

use super::{date, iso, median_i64, month_start};
use crate::balances::Coverage;
use crate::money::div_round_half_even;
use crate::query;
use anyhow::{bail, Result};
use chrono::{Duration, Months, NaiveDate};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::BTreeMap;

/// Full months the burn median covers
const BURN_MONTHS: usize = 6;

/// Full months the savings rate covers
const RATE_MONTHS: usize = 12;

/// Payoff gives up after this many months
const MAX_MONTHS: u32 = 1200;

/// One month of money in and out, transfers excluded
#[derive(Debug, Serialize)]
pub struct Month {
    /// YYYY-MM
    pub month: String,
    /// Money in
    pub income_minor: i64,
    /// Money out, positive, refunds netted
    pub spend_minor: i64,
    /// Income minus spending
    pub saved_minor: i64,
    /// Saved share of income in basis points, None without income
    pub savings_rate_bps: Option<i64>,
    /// False for the current month and the month the ledger starts in
    pub complete: bool,
}

/// Cash position and how long it lasts
#[derive(Debug, Serialize)]
pub struct Cashflow {
    /// Oldest first
    pub months: Vec<Month>,
    /// Median monthly spending over the last full months. The median keeps one tuition or flight
    /// month from defining normal
    pub burn_minor: i64,
    /// Mean over the same months, far above the median means lumpy spending
    pub burn_mean_minor: i64,
    /// Full months behind the burn numbers
    pub burn_months: usize,
    /// Chequing, savings and cash, minus credit card debt
    pub liquid_minor: i64,
    /// Tenths of a month liquid money lasts at the median burn with no income
    pub runway_tenths: Option<i64>,
    /// Saved share of all income over the last full months, basis points
    pub savings_rate_bps: Option<i64>,
}

fn rate_bps(saved: i64, income: i64) -> Option<i64> {
    (income > 0).then(|| div_round_half_even(i128::from(saved) * 10_000, i128::from(income)) as i64)
}

/// Monthly cash flow, burn and runway as of a date
///
/// # Errors
/// Returns an error if a query fails
pub fn cashflow(conn: &Connection, as_of: NaiveDate) -> Result<Cashflow> {
    let end = iso(as_of);
    let first: Option<String> =
        conn.query_row("SELECT MIN(posted_date) FROM transactions", [], |r| {
            r.get(0)
        })?;
    let Some(first) = first.as_deref().and_then(date) else {
        bail!("no transactions yet");
    };
    let mut by_month: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    let mut m = month_start(first);
    while m <= as_of {
        by_month.insert(m.format("%Y-%m").to_string(), (0, 0));
        m = month_start(m + Duration::days(32));
    }
    for i in query::income_trend(conn, "1900-01-01", &end)? {
        by_month.entry(i.month).or_default().0 += i.amount_report_minor;
    }
    for s in query::spending_trend(conn, "1900-01-01", &end)? {
        by_month.entry(s.month).or_default().1 -= s.amount_report_minor;
    }
    let partial = [
        as_of.format("%Y-%m").to_string(),
        first.format("%Y-%m").to_string(),
    ];
    let months: Vec<Month> = by_month
        .into_iter()
        .map(|(month, (income, spend))| Month {
            complete: !partial.contains(&month),
            month,
            income_minor: income,
            spend_minor: spend,
            saved_minor: income - spend,
            savings_rate_bps: rate_bps(income - spend, income),
        })
        .collect();

    let full: Vec<&Month> = months.iter().rev().filter(|m| m.complete).collect();
    let recent: Vec<i64> = full
        .iter()
        .take(BURN_MONTHS)
        .map(|m| m.spend_minor)
        .collect();
    let burn = median_i64(&recent);
    let year = &full[..full.len().min(RATE_MONTHS)];
    let income: i64 = year.iter().map(|m| m.income_minor).sum();
    let saved: i64 = year.iter().map(|m| m.saved_minor).sum();

    let liquid: i64 = query::net_worth(conn, &end)?
        .accounts
        .iter()
        .filter(|a| {
            matches!(
                a.kind.as_str(),
                "chequing" | "savings" | "cash" | "credit_card"
            )
        })
        .filter(|a| a.coverage != Coverage::NotOpen && !a.fx_missing)
        .map(|a| a.balance_report)
        .sum();
    Ok(Cashflow {
        runway_tenths: (burn > 0).then(|| liquid.max(0) * 10 / burn),
        burn_minor: burn,
        burn_mean_minor: recent.iter().sum::<i64>() / recent.len().max(1) as i64,
        burn_months: recent.len(),
        liquid_minor: liquid,
        savings_rate_bps: rate_bps(saved, income),
        months,
    })
}

// ── Debt ──────────────────────────────────────────────────────────────────────

/// When a loan is gone at a fixed monthly payment
#[derive(Debug, PartialEq, Serialize)]
pub struct Payoff {
    /// Payments needed
    pub months: u32,
    /// Date of the last one
    pub date: String,
    /// Total interest paid, native
    pub interest_minor: i64,
}

/// A loan and its payoff
#[derive(Debug, Serialize)]
pub struct Debt {
    /// Account name
    pub account: String,
    /// Native currency
    pub currency: String,
    /// Amount owed, native, positive
    pub owed_minor: i64,
    /// Yearly interest in basis points, None when not set
    pub interest_rate_bps: Option<i64>,
    /// None when the payment never covers the interest
    pub payoff: Option<Payoff>,
}

/// Every loan still owed and when it ends at `payment` a month, native minor units
///
/// # Errors
/// Returns an error for a payment that is not positive, or if a query fails
pub fn debts(conn: &Connection, as_of: NaiveDate, payment: i64) -> Result<Vec<Debt>> {
    if payment <= 0 {
        bail!("the monthly payment must be above zero");
    }
    Ok(crate::balances::load_ledgers(conn)?
        .iter()
        .filter(|l| l.kind == "loan")
        .map(|l| (l, l.balance_at(&iso(as_of)).balance_minor))
        .filter(|(_, b)| *b < 0)
        .map(|(l, b)| Debt {
            account: l.name.clone(),
            currency: l.currency.clone(),
            owed_minor: -b,
            interest_rate_bps: l.interest_rate_bps,
            payoff: payoff(-b, l.interest_rate_bps.unwrap_or(0), payment, as_of),
        })
        .collect())
}

/// Month by month, interest first and then the payment. `interest = owed * bps / (10000 * 12)`
fn payoff(mut owed: i64, bps: i64, payment: i64, from: NaiveDate) -> Option<Payoff> {
    let mut interest_total = 0;
    for n in 1..=MAX_MONTHS {
        let interest = div_round_half_even(i128::from(owed) * i128::from(bps), 120_000) as i64;
        if interest >= payment {
            return None;
        }
        interest_total += interest;
        owed += interest - payment;
        if owed <= 0 {
            return Some(Payoff {
                months: n,
                date: iso(from.checked_add_months(Months::new(n))?),
                interest_minor: interest_total,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::{ledger, txn};

    #[test]
    fn burn_is_the_median_of_full_months() {
        let c = ledger();
        c.execute(
            "INSERT INTO balance_snapshots(account_id, date, balance_minor, source)
             VALUES (1, '2026-12-10', 450000, 'manual')",
            [],
        )
        .unwrap();
        txn(&c, "2026-08-20", -100, "Start", None);
        txn(&c, "2026-09-02", -100_000, "A", None);
        txn(&c, "2026-10-02", -2_000_000, "Tuition", None);
        txn(&c, "2026-11-02", -90_000, "B", None);
        txn(&c, "2026-11-03", 120_000, "Pay", Some("Income"));
        let f = cashflow(&c, date("2026-12-10").unwrap()).unwrap();
        assert_eq!((f.burn_minor, f.burn_months), (100_000, 3));
        assert_eq!(f.runway_tenths, Some(45));
        let nov = f.months.iter().find(|m| m.month == "2026-11").unwrap();
        assert_eq!(nov.savings_rate_bps, Some(2500));
        assert!(!f.months[0].complete && !f.months.last().unwrap().complete);
    }

    #[test]
    fn payoff_with_and_without_interest() {
        let d = date("2026-12-19").unwrap();
        let p = payoff(100_000, 0, 30_000, d).unwrap();
        assert_eq!(
            (p.months, p.date.as_str(), p.interest_minor),
            (4, "2027-04-19", 0)
        );
        /* 1000.00 at 12% is 10.00 the first month, then 7.10, 4.17 and 1.21 */
        assert_eq!(
            payoff(100_000, 1200, 30_000, d).unwrap().interest_minor,
            2248
        );
        assert_eq!(payoff(100_000, 1200, 1000, d), None);
    }
}
