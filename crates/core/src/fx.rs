/************************************************************************************************
 * @file   fx.rs
 *
 * @brief  Exchange rates from the Bank of Canada and conversion to the reporting currency
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Exchange rates from the Bank of Canada and conversion to the reporting currency

//!
//! Rates are stored as 1 unit of `base` = `rate_e8 / 1e8` CAD, e.g. 1.3450 USD/CAD is 134500000.
//! CAD is only the pivot, reports convert base to CAD to the reporting currency in one rounding.

use crate::money::{div_round_half_even, Currency, Money};
use crate::settings;
use anyhow::{anyhow, Result};
use rusqlite::{Connection, OptionalExtension};
use std::collections::BTreeSet;

/// Bank of Canada Valet API, free and keyless
const VALET_BASE: &str = "https://www.bankofcanada.ca/valet";

/// Currencies the Bank of Canada publishes a daily CAD rate for
const PUBLISHED: &[&str] = &[
    "AUD", "BRL", "CHF", "CNY", "EUR", "GBP", "HKD", "IDR", "INR", "JPY", "KRW", "MXN", "NOK",
    "NZD", "PEN", "RUB", "SAR", "SEK", "SGD", "TRY", "TWD", "USD", "ZAR",
];

/// Scale of stored rates, 1 unit of base = `rate_e8 / RATE_SCALE` CAD
pub const RATE_SCALE: i64 = 100_000_000;

/// Days an existing rate may lag before a refresh, covers weekends and holidays
const FRESH_DAYS: i64 = 1;

/// Whether the rate source covers a currency
pub fn is_published(code: &str) -> bool {
    PUBLISHED.contains(&code)
}

/// Currencies the ledger needs a rate for, CAD left out
///
/// # Errors
/// Returns an error if the query fails
pub fn currencies_in_use(conn: &Connection) -> Result<BTreeSet<String>> {
    let mut stmt = conn.prepare(
        "SELECT currency FROM accounts UNION SELECT currency FROM transactions
         UNION SELECT currency FROM income_plans UNION SELECT currency FROM plan_expenses",
    )?;
    let mut set: BTreeSet<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    set.insert(settings::reporting_currency(conn)?.to_string());
    set.remove("CAD");
    Ok(set)
}

/// Fetch daily rates for every currency in use over a date range. Returns new rows stored
///
/// # Errors
/// Returns an error if a request fails
pub fn fetch_rates(conn: &Connection, start_date: &str, end_date: &str) -> Result<usize> {
    let mut inserted = 0;
    for base in currencies_in_use(conn)?.iter().filter(|c| is_published(c)) {
        inserted += fetch_one(conn, base, start_date, end_date)?;
    }
    Ok(inserted)
}

/// Bring every currency up to date, from its last stored rate or the first day it is needed.
/// Returns new rows stored
///
/// # Errors
/// Returns an error if a request fails
pub fn refresh(conn: &Connection) -> Result<usize> {
    let today = chrono::Local::now().date_naive();
    let first_needed: Option<String> = conn.query_row(
        "SELECT MIN(d) FROM (SELECT MIN(posted_date) d FROM transactions
                             UNION SELECT MIN(date) FROM balance_snapshots)",
        [],
        |r| r.get(0),
    )?;
    let mut inserted = 0;
    for base in currencies_in_use(conn)?.iter().filter(|c| is_published(c)) {
        let last: Option<String> = conn.query_row(
            "SELECT MAX(date) FROM fx_rates WHERE base = ?1 AND quote = 'CAD'",
            [base],
            |r| r.get(0),
        )?;
        let end = today.format("%Y-%m-%d").to_string();
        let start = match (&last, &first_needed) {
            (Some(l), _) if crate::balances::days_between(l, &end) <= FRESH_DAYS => continue,
            (Some(l), _) => l.clone(),
            /* A week earlier, so a first day on a weekend still finds a rate */
            (None, Some(f)) => shift(f, -7),
            (None, None) => shift(&end, -365),
        };
        inserted += fetch_one(conn, base, &start, &end)?;
    }
    Ok(inserted)
}

fn shift(date: &str, days: i64) -> String {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map(|d| {
            (d + chrono::Duration::days(days))
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_else(|_| date.to_owned())
}

fn fetch_one(conn: &Connection, base: &str, start: &str, end: &str) -> Result<usize> {
    let series = format!("FX{base}CAD");
    let url = format!(
        "{VALET_BASE}/observations/{series}/json?start_date={start}&end_date={end}&order_dir=asc"
    );
    let body = ureq::get(&url)
        .call()
        .map_err(|e| anyhow!("Bank of Canada rates for {base}, {e}"))?
        .into_string()?;
    let v: serde_json::Value = serde_json::from_str(&body)?;
    let obs = v["observations"]
        .as_array()
        .ok_or_else(|| anyhow!("Bank of Canada sent no observations for {base}"))?;
    let mut inserted = 0;
    for o in obs {
        let (Some(date), Some(rate)) = (o["d"].as_str(), o[&series]["v"].as_str()) else {
            continue;
        };
        let Some(rate_e8) = parse_rate_e8(rate) else {
            continue;
        };
        inserted += conn.execute(
            "INSERT OR IGNORE INTO fx_rates(date, base, quote, rate_e8) VALUES (?1, ?2, 'CAD', ?3)",
            rusqlite::params![date, base, rate_e8],
        )?;
    }
    Ok(inserted)
}

/// "1.3450" to 134500000, integers only. None for a malformed or zero rate
fn parse_rate_e8(s: &str) -> Option<i64> {
    let (whole, frac) = s.trim().split_once('.').unwrap_or((s.trim(), ""));
    let frac = format!("{:0<8}", &frac.get(..frac.len().min(8))?);
    let v = whole
        .parse::<i64>()
        .ok()?
        .checked_mul(RATE_SCALE)?
        .checked_add(frac.parse().ok()?)?;
    (v > 0).then_some(v)
}

/// Look up the CAD rate (scaled by 1e8) for a base currency on a date.
/// Falls back to the most recent rate on or before `date` (weekends, holidays).
///
/// # Errors
/// Returns an error if the query fails
pub fn rate_e8_to_cad(conn: &Connection, base: &str, date: &str) -> Result<Option<i64>> {
    if base == "CAD" {
        return Ok(Some(RATE_SCALE));
    }
    let mut stmt = conn.prepare_cached(
        "SELECT rate_e8 FROM fx_rates
         WHERE base = ?1 AND quote = 'CAD' AND date <= ?2
         ORDER BY date DESC LIMIT 1",
    )?;
    Ok(stmt
        .query_row(rusqlite::params![base, date], |r| r.get(0))
        .optional()?)
}

/// Convert minor units between currencies through their CAD rates, rounding half-even once
fn cross(amount: i64, from: (Currency, i64), to: (Currency, i64)) -> i64 {
    let n = i128::from(amount) * i128::from(from.1) * i128::from(to.0.scale());
    let d = i128::from(to.1) * i128::from(from.0.scale());
    div_round_half_even(n, d) as i64
}

/// Convert money to another currency at a date. None when a rate is missing
///
/// # Errors
/// Returns an error if a query fails
pub fn convert(conn: &Connection, m: Money, to: Currency, date: &str) -> Result<Option<i64>> {
    if m.currency == to {
        return Ok(Some(m.amount_minor));
    }
    let from_rate = rate_e8_to_cad(conn, m.currency.code(), date)?;
    let to_rate = rate_e8_to_cad(conn, to.code(), date)?;
    Ok(from_rate
        .zip(to_rate)
        .map(|(f, t)| cross(m.amount_minor, (m.currency, f), (to, t))))
}

/// Convert an amount to the reporting currency at a date. None when a rate is missing
///
/// # Errors
/// Returns an error if a query fails
pub fn to_report_minor(
    conn: &Connection,
    amount_minor: i64,
    base: &str,
    date: &str,
) -> Result<Option<i64>> {
    let Ok(base) = base.parse::<Currency>() else {
        return Ok(None);
    };
    let to = settings::reporting_currency(conn)?;
    convert(conn, Money::new(amount_minor, base), to, date)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_cad(amount: i64, rate: i64) -> i64 {
        cross(amount, (Currency::USD, rate), (Currency::CAD, RATE_SCALE))
    }

    #[test]
    fn rounds_half_even_once() {
        /* 1.00 USD at 1.3450 CAD is 1.345, ties to even */
        assert_eq!(to_cad(100, 134_500_000), 134);
        assert_eq!(to_cad(1000, 134_567_000), 1346);
        /* 0.50 at 1.0100 is 0.505, ties to even */
        assert_eq!(to_cad(50, 101_000_000), 50);
        assert_eq!(to_cad(-150, 101_000_000), -152);
    }

    #[test]
    fn crosses_through_cad_and_scales_minor_units() {
        let jpy: Currency = "JPY".parse().unwrap();
        /* 1000 JPY at 0.009 CAD is 9.00 CAD, at 1.50 CAD per EUR that is 6.00 EUR */
        let eur = (Currency::EUR, 150_000_000);
        assert_eq!(cross(1000, (jpy, 900_000), eur), 600);
        assert_eq!(cross(600, eur, (jpy, 900_000)), 1000);
    }

    #[test]
    fn parses_rates_without_floats() {
        assert_eq!(parse_rate_e8("1.3450"), Some(134_500_000));
        assert_eq!(parse_rate_e8("0.00912"), Some(912_000));
        assert_eq!(parse_rate_e8("2"), Some(200_000_000));
        assert_eq!(parse_rate_e8("x"), None);
        assert_eq!(parse_rate_e8("0"), None);
    }
}
