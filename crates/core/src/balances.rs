/************************************************************************************************
 * @file   balances.rs
 *
 * @brief  Account balance on any date, anchored to the nearest known balance
 *
 * @date   2026-12-18
 * @author Aryan Kashem
 ************************************************************************************************/
//! Account balance on any date, anchored to the nearest known balance

use crate::money::div_round_half_even;
use anyhow::Result;
use chrono::NaiveDate;
use rusqlite::Connection;
use serde::Serialize;
use std::collections::BTreeMap;

/// Days per year for simple daily interest
const DAYS_PER_YEAR: i128 = 365;

/// How much to trust a balance on a given date
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    /// Inside the range we have transactions or balances for
    Known,
    /// Before our first data point, the balance is the earliest known one held flat
    Extrapolated,
    /// Before `accounts.opened_on`, the account did not exist yet
    NotOpen,
}

/// A balance we know for certain at the end of a day
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    /// YYYY-MM-DD
    pub date: String,
    /// End-of-day balance in minor units
    pub balance_minor: i64,
    /// manual, reported or statement
    pub source: String,
}

/// Everything needed to compute one account's balance on any date, loaded once
#[derive(Debug, Clone)]
pub struct AccountLedger {
    pub account_id: i64,
    pub name: String,
    pub kind: String,
    pub currency: String,
    pub opened_on: Option<String>,
    pub interest_rate_bps: Option<i64>,
    /// Sorted by date, one per day (manual beats reported beats statement)
    pub anchors: Vec<Anchor>,
    /// Sum of transaction amounts per posted date
    pub daily: BTreeMap<String, i64>,
}

/// An account's balance on one date
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BalanceAt {
    pub balance_minor: i64,
    pub coverage: Coverage,
}

impl AccountLedger {
    /// First date we have any data for, transactions or anchors
    pub fn coverage_start(&self) -> Option<&str> {
        let t = self.daily.keys().next().map(String::as_str);
        let a = self.anchors.first().map(|a| a.date.as_str());
        match (t, a) {
            (Some(t), Some(a)) => Some(t.min(a)),
            (x, None) | (None, x) => x,
        }
    }

    /// Sum of transactions with `from < date <= to`
    fn delta(&self, from: &str, to: &str) -> i64 {
        use std::ops::Bound::{Excluded, Included};
        if from >= to {
            return 0;
        }
        self.daily
            .range::<str, _>((Excluded(from), Included(to)))
            .map(|(_, v)| v)
            .sum()
    }

    /// Simple daily interest on `balance` from `from` to `to`, zero without a rate.
    /// `interest = balance * bps * days / (10000 * 365)`, rounded half to even.
    fn interest(&self, balance: i64, from: &str, to: &str) -> i64 {
        let Some(bps) = self.interest_rate_bps.filter(|b| *b > 0) else {
            return 0;
        };
        let days = days_between(from, to).max(0) as i128;
        div_round_half_even(balance as i128 * bps as i128 * days, 10_000 * DAYS_PER_YEAR) as i64
    }

    /// Balance at the end of `as_of`.
    ///
    /// - Pick the nearest anchor, earlier one on a tie
    /// - Anchor before `as_of`, roll forward (anchor + later txns + loan interest)
    /// - Anchor after `as_of`, roll back (anchor - txns in between)
    /// - No anchors, sum every transaction up to `as_of`
    pub fn balance_at(&self, as_of: &str) -> BalanceAt {
        if self.opened_on.as_deref().is_some_and(|o| as_of < o) {
            return BalanceAt {
                balance_minor: 0,
                coverage: Coverage::NotOpen,
            };
        }
        let coverage = match self.coverage_start() {
            Some(start) if as_of < start => Coverage::Extrapolated,
            _ => Coverage::Known,
        };

        let split = self.anchors.partition_point(|a| a.date.as_str() <= as_of);
        let prev = split.checked_sub(1).map(|i| &self.anchors[i]);
        let next = self.anchors.get(split);
        let use_prev = match (prev, next) {
            (Some(p), Some(n)) => days_between(&p.date, as_of) <= days_between(as_of, &n.date),
            (Some(_), None) => true,
            _ => false,
        };

        let balance_minor = match (use_prev, prev, next) {
            (true, Some(p), _) => {
                p.balance_minor
                    + self.delta(&p.date, as_of)
                    + self.interest(p.balance_minor, &p.date, as_of)
            }
            (false, _, Some(n)) => n.balance_minor - self.delta(as_of, &n.date),
            _ => {
                use std::ops::Bound::{Included, Unbounded};
                self.daily
                    .range::<str, _>((Unbounded, Included(as_of)))
                    .map(|(_, v)| v)
                    .sum()
            }
        };
        BalanceAt {
            balance_minor,
            coverage,
        }
    }
}

/// Whole days from `a` to `b` (negative if `b` is earlier), 0 on a bad date
pub fn days_between(a: &str, b: &str) -> i64 {
    let p = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    match (p(a), p(b)) {
        (Some(a), Some(b)) => (b - a).num_days(),
        _ => 0,
    }
}

/// Load every non-archived account with its anchors and daily transaction sums
pub fn load_ledgers(conn: &Connection) -> Result<Vec<AccountLedger>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, kind, currency, opened_on, interest_rate_bps
         FROM accounts WHERE archived = 0 ORDER BY name",
    )?;
    let mut ledgers: Vec<AccountLedger> = stmt
        .query_map([], |r| {
            Ok(AccountLedger {
                account_id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                currency: r.get(3)?,
                opened_on: r.get(4)?,
                interest_rate_bps: r.get(5)?,
                anchors: Vec::new(),
                daily: BTreeMap::new(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    for l in &mut ledgers {
        l.anchors = load_anchors(conn, l.account_id)?;
        let mut stmt = conn.prepare(
            "SELECT posted_date, SUM(amount_minor) FROM transactions
             WHERE account_id = ?1 GROUP BY posted_date",
        )?;
        l.daily = stmt
            .query_map([l.account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(ledgers)
}

/// Load one account by id
pub fn load_ledger(conn: &Connection, account_id: i64) -> Result<Option<AccountLedger>> {
    Ok(load_ledgers(conn)?
        .into_iter()
        .find(|l| l.account_id == account_id))
}

/// Known balances for an account, one per day, highest-trust source winning
fn load_anchors(conn: &Connection, account_id: i64) -> Result<Vec<Anchor>> {
    let mut stmt = conn.prepare(
        "SELECT date, balance_minor, source FROM (
             SELECT date, balance_minor, source,
                    CASE source WHEN 'manual' THEN 0 ELSE 1 END AS rank
             FROM balance_snapshots
             WHERE account_id = ?1 AND source IN ('manual', 'reported')
             UNION ALL
             SELECT date, balance_minor, 'statement', 2
             FROM statement_balances WHERE account_id = ?1
         ) ORDER BY date, rank",
    )?;
    let all: Vec<Anchor> = stmt
        .query_map([account_id], |r| {
            Ok(Anchor {
                date: r.get(0)?,
                balance_minor: r.get(1)?,
                source: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut out: Vec<Anchor> = Vec::new();
    for a in all {
        if out.last().is_none_or(|l| l.date != a.date) {
            out.push(a);
        }
    }
    Ok(out)
}

/// Two consecutive known balances that the ledger cannot explain
#[derive(Debug, Serialize)]
pub struct Gap {
    pub account: String,
    pub currency: String,
    pub from: String,
    pub to: String,
    /// Change between the two known balances, net of loan interest
    pub expected_minor: i64,
    /// Change the ledger's transactions add up to
    pub ledger_minor: i64,
    /// expected - ledger, positive means money in that we have no transaction for
    pub missing_minor: i64,
}

/// Every pair of consecutive anchors whose difference the transactions do not match.
/// A gap means missing, duplicated or mis-dated transactions between those two dates.
pub fn reconciliation_gaps(conn: &Connection) -> Result<Vec<Gap>> {
    let mut gaps = Vec::new();
    for l in load_ledgers(conn)? {
        for w in l.anchors.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            let expected =
                b.balance_minor - a.balance_minor - l.interest(a.balance_minor, &a.date, &b.date);
            let ledger = l.delta(&a.date, &b.date);
            if expected != ledger {
                gaps.push(Gap {
                    account: l.name.clone(),
                    currency: l.currency.clone(),
                    from: a.date.clone(),
                    to: b.date.clone(),
                    expected_minor: expected,
                    ledger_minor: ledger,
                    missing_minor: expected - ledger,
                });
            }
        }
    }
    Ok(gaps)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ledger(anchors: &[(&str, i64)], txns: &[(&str, i64)]) -> AccountLedger {
        AccountLedger {
            account_id: 1,
            name: "A".into(),
            kind: "chequing".into(),
            currency: "CAD".into(),
            opened_on: None,
            interest_rate_bps: None,
            anchors: anchors
                .iter()
                .map(|(d, b)| Anchor {
                    date: (*d).into(),
                    balance_minor: *b,
                    source: "manual".into(),
                })
                .collect(),
            daily: txns.iter().map(|(d, v)| ((*d).into(), *v)).collect(),
        }
    }

    #[test]
    fn rolls_back_from_a_later_anchor() {
        /* Opening balance 1000 never imported, ledger only sees -100 and +50 */
        let l = ledger(
            &[("2026-03-01", 950)],
            &[("2026-01-10", -100), ("2026-02-10", 50)],
        );
        assert_eq!(l.balance_at("2026-02-01").balance_minor, 900);
        assert_eq!(l.balance_at("2026-01-15").balance_minor, 900);
        assert_eq!(l.balance_at("2026-01-05").balance_minor, 1000);
        assert_eq!(l.balance_at("2026-01-05").coverage, Coverage::Extrapolated);
        assert_eq!(l.balance_at("2026-01-10").coverage, Coverage::Known);
    }

    #[test]
    fn forward_and_backward_agree_when_complete() {
        let txns = [
            ("2026-01-05", -300),
            ("2026-01-20", 1200),
            ("2026-02-03", -75),
        ];
        let l = ledger(&[("2026-01-01", 500), ("2026-03-01", 1325)], &txns);
        for d in [
            "2026-01-01",
            "2026-01-19",
            "2026-01-31",
            "2026-02-15",
            "2026-03-01",
        ] {
            let forward = 500 + l.delta("2026-01-01", d);
            assert_eq!(l.balance_at(d).balance_minor, forward, "{d}");
        }
        assert!(l
            .anchors
            .windows(2)
            .all(|w| w[1].balance_minor - w[0].balance_minor == l.delta(&w[0].date, &w[1].date)));
    }

    #[test]
    fn not_open_before_opened_on() {
        let mut l = ledger(&[("2026-03-01", -2_560_000)], &[]);
        l.opened_on = Some("2025-09-01".into());
        assert_eq!(l.balance_at("2025-08-31").coverage, Coverage::NotOpen);
        let b = l.balance_at("2025-10-01");
        assert_eq!(
            (b.balance_minor, b.coverage),
            (-2_560_000, Coverage::Extrapolated)
        );
    }

    #[test]
    fn loan_accrues_simple_daily_interest() {
        let mut l = ledger(&[("2026-01-01", -1_000_000)], &[]);
        l.kind = "loan".into();
        l.interest_rate_bps = Some(730);
        /* 10000.00 at 7.30% for 100 days = 200.00 */
        assert_eq!(l.balance_at("2026-04-11").balance_minor, -1_020_000);
    }

    #[test]
    fn no_anchor_sums_from_zero() {
        let l = ledger(&[], &[("2026-01-01", 100), ("2026-01-03", -40)]);
        assert_eq!(l.balance_at("2026-01-02").balance_minor, 100);
        assert_eq!(l.balance_at("2026-02-01").balance_minor, 60);
    }

    proptest::proptest! {
        /// With complete data, rolling back from the last anchor equals rolling forward from the first
        #[test]
        fn anchoring_directions_agree(
            opening in -1_000_000i64..1_000_000,
            txns in proptest::collection::vec((0i64..120, -50_000i64..50_000), 0..40),
            probe in 0i64..120,
        ) {
            let base = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
            let day = |n: i64| (base + chrono::Duration::days(n)).format("%Y-%m-%d").to_string();
            let mut daily: BTreeMap<String, i64> = BTreeMap::new();
            for (d, v) in &txns {
                *daily.entry(day(d + 1)).or_default() += v;
            }
            let closing = opening + daily.values().sum::<i64>();
            let mut l = ledger(&[], &[]);
            l.daily = daily;

            l.anchors = vec![Anchor { date: day(0), balance_minor: opening, source: "manual".into() }];
            let forward = l.balance_at(&day(probe)).balance_minor;
            l.anchors = vec![Anchor { date: day(121), balance_minor: closing, source: "manual".into() }];
            let backward = l.balance_at(&day(probe)).balance_minor;
            proptest::prop_assert_eq!(forward, backward);
        }
    }
}
