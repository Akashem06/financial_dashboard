/************************************************************************************************
 * @file   fx_cost.rs
 *
 * @brief  What currency conversions really cost against the Bank of Canada rate
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 *
 * @details Cost = value sent - value received, both at that day's published rate. That is all-in,
 *          it includes the fee and the hidden spread, so providers compare fairly. The published
 *          rate is one number per day, so a single conversion is off by the day's market move
 *          (a few tenths of a percent) and only the totals are meaningful.
 ************************************************************************************************/
//! What currency conversions really cost against the Bank of Canada rate

use crate::balances::days_between;
use crate::fx;
use crate::money::div_round_half_even;
use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;
use std::collections::BTreeMap;

/// Days between the two sides of a transfer between banks
const MAX_DAYS: i64 = 5;

/// Cost range in basis points that still looks like two sides of one transfer
const PLAUSIBLE_BPS: std::ops::RangeInclusive<i64> = -100..=600;

/// One side of a conversion
struct Leg {
    /// Bank name
    institution: String,
    /// Account row id
    account_id: i64,
    /// Posted date
    date: String,
    /// Native signed amount
    amount: i64,
    /// Native currency
    currency: String,
    /// Source id, shared by both sides at one provider
    external_id: Option<String>,
    /// Filed as a transfer, so it may pair with another bank
    is_transfer: bool,
}

/// One conversion and its cost
#[derive(Debug, Serialize)]
pub struct Conversion {
    /// Date it left
    pub date: String,
    /// Provider, or "A to B" between banks
    pub route: String,
    /// Currency sent
    pub from_currency: String,
    /// Amount sent, native, positive
    pub from_minor: i64,
    /// Currency received
    pub to_currency: String,
    /// Amount received, native
    pub to_minor: i64,
    /// Amount sent in the reporting currency
    pub volume_minor: i64,
    /// All-in cost in the reporting currency
    pub cost_minor: i64,
}

/// Totals for one provider or route
#[derive(Debug, Serialize)]
pub struct Route {
    /// Provider or "A to B"
    pub route: String,
    /// Conversions seen
    pub count: usize,
    /// Total sent, reporting currency
    pub volume_minor: i64,
    /// Total all-in cost, reporting currency
    pub cost_minor: i64,
    /// Cost as basis points of the volume
    pub cost_bps: i64,
}

/// Every conversion and the totals per route
#[derive(Debug, Serialize)]
pub struct Report {
    /// Cheapest route last
    pub routes: Vec<Route>,
    /// Newest first
    pub conversions: Vec<Conversion>,
}

fn bps(cost: i64, volume: i64) -> i64 {
    if volume == 0 {
        return 0;
    }
    div_round_half_even(i128::from(cost) * 10_000, i128::from(volume)) as i64
}

/// Find conversions and price them
///
/// # Errors
/// Returns an error if a query fails
pub fn report(conn: &Connection) -> Result<Report> {
    let legs = legs(conn)?;
    let mut used = vec![false; legs.len()];
    let mut conversions = Vec::new();

    /* Same provider, both sides carry one id */
    for i in 0..legs.len() {
        let a = &legs[i];
        let Some(id) = a.external_id.as_ref().filter(|_| a.amount < 0) else {
            continue;
        };
        let other = legs.iter().position(|b| {
            b.external_id.as_ref() == Some(id)
                && b.amount > 0
                && b.currency != a.currency
                && b.institution == a.institution
        });
        if let Some(j) = other {
            if let Some(c) = price(conn, a, &legs[j], a.institution.clone())? {
                (used[i], used[j]) = (true, true);
                conversions.push(c);
            }
        }
    }

    /* Between banks there is no shared id, take the closest plausible amount */
    for i in 0..legs.len() {
        let a = &legs[i];
        if used[i] || a.amount >= 0 || !a.is_transfer {
            continue;
        }
        let mut best: Option<(i64, usize, Conversion)> = None;
        for (j, b) in legs.iter().enumerate() {
            let apart = days_between(&a.date, &b.date);
            if used[j]
                || b.amount <= 0
                || !b.is_transfer
                || b.currency == a.currency
                || b.account_id == a.account_id
                || !(0..=MAX_DAYS).contains(&apart)
            {
                continue;
            }
            let route = format!("{} to {}", a.institution, b.institution);
            let Some(c) = price(conn, a, b, route)? else {
                continue;
            };
            let cost = bps(c.cost_minor, c.volume_minor);
            let better = best.as_ref().is_none_or(|(x, _, _)| cost.abs() < *x);
            if PLAUSIBLE_BPS.contains(&cost) && better {
                best = Some((cost.abs(), j, c));
            }
        }
        if let Some((_, j, c)) = best {
            used[j] = true;
            conversions.push(c);
        }
    }

    let mut by_route: BTreeMap<&str, (usize, i64, i64)> = BTreeMap::new();
    for c in &conversions {
        let e = by_route.entry(&c.route).or_default();
        *e = (e.0 + 1, e.1 + c.volume_minor, e.2 + c.cost_minor);
    }
    let mut routes: Vec<Route> = by_route
        .into_iter()
        .map(|(route, (count, volume, cost))| Route {
            route: route.to_owned(),
            count,
            volume_minor: volume,
            cost_minor: cost,
            cost_bps: bps(cost, volume),
        })
        .collect();
    routes.sort_by_key(|r| -r.cost_bps);
    conversions.sort_by(|a, b| b.date.cmp(&a.date));
    Ok(Report {
        routes,
        conversions,
    })
}

/// Rows that could be a side of a conversion, oldest first
fn legs(conn: &Connection) -> Result<Vec<Leg>> {
    let mut stmt = conn.prepare(
        "SELECT a.institution, t.account_id, t.posted_date, t.amount_minor, t.currency,
                t.external_id, COALESCE(c.kind = 'transfer', 0)
         FROM transactions t JOIN accounts a ON a.id = t.account_id
         LEFT JOIN categories c ON c.id = t.category_id
         WHERE t.transfer_group_id IS NULL AND (t.external_id IS NOT NULL OR c.kind = 'transfer')
         ORDER BY t.posted_date, t.id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Leg {
                institution: r.get(0)?,
                account_id: r.get(1)?,
                date: r.get(2)?,
                amount: r.get(3)?,
                currency: r.get(4)?,
                external_id: r.get(5)?,
                is_transfer: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Value both sides at the rate of the day the money left. None when a rate is missing
fn price(conn: &Connection, out: &Leg, inn: &Leg, route: String) -> Result<Option<Conversion>> {
    let sent = fx::to_report_minor(conn, -out.amount, &out.currency, &out.date)?;
    let got = fx::to_report_minor(conn, inn.amount, &inn.currency, &out.date)?;
    Ok(sent.zip(got).map(|(sent, got)| Conversion {
        date: out.date.clone(),
        route,
        from_currency: out.currency.clone(),
        from_minor: -out.amount,
        to_currency: inn.currency.clone(),
        to_minor: inn.amount,
        volume_minor: sent,
        cost_minor: sent - got,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::ledger;

    #[test]
    fn prices_one_provider_and_bank_to_bank() {
        let c = ledger();
        c.execute_batch(
            "INSERT INTO accounts(name, institution, kind, currency) VALUES
                 ('W CAD', 'Wise', 'savings', 'CAD'), ('W USD', 'Wise', 'savings', 'USD'),
                 ('US', 'US Bank', 'chequing', 'USD');
             INSERT INTO fx_rates(date, base, quote, rate_e8)
                 VALUES ('2026-12-01', 'USD', 'CAD', 140000000);
             INSERT INTO transactions(account_id, posted_date, amount_minor, currency,
                                      description_raw, fingerprint, external_id) VALUES
                 (2, '2026-12-01', -140000, 'CAD', 'x', 'a', 'B-1'),
                 (3, '2026-12-01', 99500, 'USD', 'x', 'b', 'B-1');
             INSERT INTO transactions(account_id, posted_date, amount_minor, currency,
                                      description_raw, fingerprint, category_id)
                 SELECT 1, '2026-12-02', -140000, 'CAD', 'y', 'c', id FROM categories
                 WHERE name = 'Transfer';
             INSERT INTO transactions(account_id, posted_date, amount_minor, currency,
                                      description_raw, fingerprint, category_id)
                 SELECT 4, '2026-12-03', 97500, 'USD', 'y', 'd', id FROM categories
                 WHERE name = 'Transfer';",
        )
        .unwrap();
        let r = report(&c).unwrap();
        let got: Vec<_> = r
            .routes
            .iter()
            .map(|r| (r.route.as_str(), r.cost_minor, r.cost_bps))
            .collect();
        assert_eq!(got, vec![("Bank to US Bank", 3500, 250), ("Wise", 700, 50)]);
    }
}
