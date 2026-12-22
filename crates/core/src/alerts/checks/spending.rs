/************************************************************************************************
 * @file   spending.rs
 *
 * @brief  Spending checks, unusual charges, possible duplicates, recurring charges
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Spending checks, unusual charges, possible duplicates, recurring charges

use super::{charges, median, Charge};
use crate::alerts::{fmt_money, Alert, Check, Ctx, Severity};
use anyhow::Result;
use chrono::NaiveDate;
use std::collections::BTreeMap;

/// Days of category history an unusual charge is compared against
const HISTORY_DAYS: i64 = 365;

/// Scales MAD so the modified z-score matches a standard z-score on normal data (0.6745)
const MAD_TO_Z: f64 = 0.6745;

/// Days of history the duplicate check uses to spot habitual amounts
const HABIT_DAYS: i64 = 120;

/// Same amount at the same merchant this many times counts as a habit (the pair itself included)
const HABIT_COUNT: usize = 3;

/// Days between charges that read as monthly
const MONTHLY_DAYS: std::ops::RangeInclusive<i64> = 26..=35;

/// A new monthly pattern is reported if its latest charge is this recent
const NEW_RECURRING_DAYS: i64 = 35;

fn parse(d: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()
}

fn days(a: &str, b: &str) -> i64 {
    match (parse(a), parse(b)) {
        (Some(a), Some(b)) => (b - a).num_days(),
        _ => i64::MAX,
    }
}

// ── Unusual ───────────────────────────────────────────────────────────────────

/// Charges far above what the category usually costs
pub struct Unusual;

impl Check for Unusual {
    fn id(&self) -> &'static str {
        "unusual_charge"
    }

    fn describe(&self) -> &'static str {
        "Recent charges far above their category's usual size (modified z-score on log amount)"
    }

    fn run(&self, ctx: &Ctx<'_>) -> Result<Vec<Alert>> {
        let cfg = ctx.cfg;
        let all = charges(ctx.conn, &ctx.days_ago(HISTORY_DAYS + cfg.lookback_days))?;
        let recent_from = ctx.days_ago(cfg.lookback_days);
        let mut out = Vec::new();

        for c in all.iter().filter(|c| c.date >= recent_from) {
            let (Some(cat), Some(cad)) = (c.category.as_deref(), c.report_minor) else {
                continue;
            };
            if cad.abs() < cfg.unusual_min_report {
                continue;
            }
            /* Past charges in the same category, within a year before this one */
            let mut hist: Vec<f64> = all
                .iter()
                .filter(|h| h.category.as_deref() == Some(cat))
                .filter(|h| (1..=HISTORY_DAYS).contains(&days(&h.date, &c.date)))
                .filter_map(|h| h.report_minor)
                .map(|m| (m.abs().max(1) as f64).ln())
                .collect();
            if hist.len() < cfg.unusual_min_history {
                continue;
            }
            let Some(score) = robust_z((cad.abs() as f64).ln(), &mut hist) else {
                continue;
            };
            if score.z < cfg.unusual_z {
                continue;
            }
            out.push(Alert {
                kind: self.id().into(),
                dedup_key: format!("unusual:{}", c.fingerprint),
                severity: Severity::Info,
                title: format!("Unusually large {cat} charge"),
                body: format!(
                    "{} at {} on {} ({}), about {:.1}x your typical {cat} charge of {}.",
                    fmt_money(c.amount_minor.abs(), &c.currency),
                    c.merchant,
                    c.date,
                    c.account,
                    score.ratio,
                    fmt_money(score.typical_minor, &ctx.report_currency())
                ),
                data: serde_json::json!({
                    "category": cat, "merchant": c.merchant, "date": c.date,
                    "amount_minor": c.amount_minor, "currency": c.currency, "z": score.z,
                }),
            });
        }
        Ok(out)
    }
}

/// How far one value sits from a sample, robustly
struct RobustScore {
    /// Modified z-score, 0.6745 * (x - median) / MAD
    z: f64,
    /// exp(x - median), how many times the typical size it is
    ratio: f64,
    /// exp(median) in minor units, the typical size
    typical_minor: i64,
}

/// Modified z-score of `x` against `sample` (Iglewicz and Hoaglin). On log amounts, so it reads
/// as "how many times bigger than usual". None when MAD is 0 (all past charges identical)
fn robust_z(x: f64, sample: &mut [f64]) -> Option<RobustScore> {
    let m = median(sample);
    let mut dev: Vec<f64> = sample.iter().map(|v| (v - m).abs()).collect();
    let mad = median(&mut dev);
    (mad > 1e-9).then(|| RobustScore {
        z: MAD_TO_Z * (x - m) / mad,
        ratio: (x - m).exp(),
        typical_minor: m.exp().round() as i64,
    })
}

// ── Duplicate ─────────────────────────────────────────────────────────────────

/// Same amount at the same merchant within a day
pub struct Duplicate;

impl Check for Duplicate {
    fn id(&self) -> &'static str {
        "duplicate_charge"
    }

    fn describe(&self) -> &'static str {
        "Two charges of the same amount at the same merchant within a day"
    }

    fn run(&self, ctx: &Ctx<'_>) -> Result<Vec<Alert>> {
        let history = charges(ctx.conn, &ctx.days_ago(HABIT_DAYS))?;
        let from = ctx.days_ago(ctx.cfg.lookback_days);
        let recent: Vec<&Charge> = history.iter().filter(|c| c.date >= from).collect();
        let mut out = Vec::new();
        for (i, a) in recent.iter().enumerate() {
            for b in &recent[i + 1..] {
                let small = a
                    .report_minor
                    .is_some_and(|m| m.abs() < ctx.cfg.duplicate_min_report);
                if small || !same_charge(a, b) || habitual(a, &history) {
                    continue;
                }
                out.push(Alert {
                    kind: self.id().into(),
                    dedup_key: format!("dup:{}:{}", a.fingerprint, b.fingerprint),
                    severity: Severity::Info,
                    title: "Possible duplicate charge".into(),
                    body: format!(
                        "{} at {} twice, on {} and {} ({}). If both are real there is nothing to do.",
                        fmt_money(a.amount_minor.abs(), &a.currency),
                        a.merchant,
                        a.date,
                        b.date,
                        a.account
                    ),
                    data: serde_json::json!({
                        "merchant": a.merchant, "amount_minor": a.amount_minor,
                        "currency": a.currency, "dates": [a.date, b.date],
                    }),
                });
            }
        }
        Ok(out)
    }
}

/// Paying the same amount at a merchant this often (fares, a usual coffee) is a habit, not a
/// double charge
fn habitual(a: &Charge, history: &[Charge]) -> bool {
    history
        .iter()
        .filter(|h| h.account_id == a.account_id && h.amount_minor == a.amount_minor)
        .filter(|h| h.merchant_key == a.merchant_key)
        .count()
        >= HABIT_COUNT
}

fn same_charge(a: &Charge, b: &Charge) -> bool {
    a.account_id == b.account_id
        && a.amount_minor == b.amount_minor
        && a.merchant_key.is_some()
        && a.merchant_key == b.merchant_key
        && days(&a.date, &b.date).abs() <= 1
        && !a.refunded
        && !b.refunded
}

// ── Recurring ─────────────────────────────────────────────────────────────────

/// New monthly charges and price increases on existing ones
pub struct Recurring;

impl Check for Recurring {
    fn id(&self) -> &'static str {
        "recurring_charge"
    }

    fn describe(&self) -> &'static str {
        "A merchant newly charging monthly, or a monthly charge going up"
    }

    fn run(&self, ctx: &Ctx<'_>) -> Result<Vec<Alert>> {
        let all = charges(ctx.conn, &ctx.days_ago(400))?;
        let mut series: BTreeMap<(String, String), Vec<&Charge>> = BTreeMap::new();
        for c in &all {
            if let Some(k) = &c.merchant_key {
                series
                    .entry((k.clone(), c.currency.clone()))
                    .or_default()
                    .push(c);
            }
        }
        let new_from = ctx.days_ago(NEW_RECURRING_DAYS);
        let price_from = ctx.days_ago(ctx.cfg.lookback_days);
        let mut out = Vec::new();
        for ((key, cur), s) in &series {
            let run = monthly_run(s);
            if run < 2 {
                continue;
            }
            let last = s[s.len() - 1];
            let prev = s[s.len() - 2];
            /* Exactly three charges a month apart, close in size */
            if run == 2 && last.date >= new_from && similar(&s[s.len() - 3..], 20) {
                out.push(Alert {
                    kind: self.id().into(),
                    dedup_key: format!("recur:{key}:{cur}"),
                    severity: Severity::Info,
                    title: "New monthly charge detected".into(),
                    body: format!(
                        "{} charged {} on {}, {} and {}. About {} a year.",
                        last.merchant,
                        fmt_money(last.amount_minor.abs(), cur),
                        s[s.len() - 3].date,
                        prev.date,
                        last.date,
                        fmt_money(last.amount_minor.abs() * 12, cur)
                    ),
                    data: serde_json::json!({ "merchant": last.merchant, "amount_minor": last.amount_minor }),
                });
            }
            /* Steady price before, then a rise of at least 5% and 0.50 */
            let (now, before) = (last.amount_minor.abs(), prev.amount_minor.abs());
            let rise = now - before;
            if last.date >= price_from
                && similar(&s[s.len() - 3..s.len() - 1], 5)
                && rise >= (before * 5 / 100).max(50)
            {
                out.push(Alert {
                    kind: self.id().into(),
                    dedup_key: format!("price:{key}:{cur}:{now}"),
                    severity: Severity::Info,
                    title: "A monthly charge went up".into(),
                    body: format!(
                        "{} charged {}, up from {} ({}% more, about {} a year).",
                        last.merchant,
                        fmt_money(now, cur),
                        fmt_money(before, cur),
                        rise * 100 / before.max(1),
                        fmt_money(rise * 12, cur)
                    ),
                    data: serde_json::json!({ "merchant": last.merchant, "from": before, "to": now }),
                });
            }
        }
        Ok(out)
    }
}

/// Number of monthly gaps in a row at the end of a date-sorted series
fn monthly_run(s: &[&Charge]) -> usize {
    s.windows(2)
        .rev()
        .take_while(|w| MONTHLY_DAYS.contains(&days(&w[0].date, &w[1].date)))
        .count()
}

/// Largest amount within `pct` percent of the smallest
fn similar(s: &[&Charge], pct: i64) -> bool {
    let amounts = s.iter().map(|c| c.amount_minor.abs());
    let (lo, hi) = (
        amounts.clone().min().unwrap_or(0),
        amounts.max().unwrap_or(0),
    );
    hi * 100 <= lo * (100 + pct)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::{ledger, txn};
    use crate::alerts::AlertConfig;

    fn run(check: &dyn Check, c: &rusqlite::Connection, today: &str) -> Vec<Alert> {
        let cfg = AlertConfig::default();
        let today = NaiveDate::parse_from_str(today, "%Y-%m-%d").unwrap();
        check
            .run(&Ctx {
                conn: c,
                today,
                cfg: &cfg,
            })
            .unwrap()
    }

    #[test]
    fn robust_z_ignores_one_outlier_in_history() {
        /* One past 400.00 dinner barely moves the median and MAD */
        let mut hist: Vec<f64> = [20, 25, 30, 22, 28, 35, 18, 24, 26, 400]
            .iter()
            .map(|v| (*v as f64).ln())
            .collect();
        let s = robust_z((200f64).ln(), &mut hist).unwrap();
        assert!(s.z > 3.5, "z {}", s.z);
        assert_eq!(s.typical_minor, 25);
    }

    #[test]
    fn flags_large_restaurant_charge() {
        let c = ledger();
        for (i, amt) in [
            2000i64, 2500, 3000, 2200, 2800, 3500, 1800, 2400, 2600, 2100,
        ]
        .iter()
        .enumerate()
        {
            txn(
                &c,
                &format!("2026-11-{:02}", i + 1),
                -amt,
                "Cafe",
                Some("Restaurants"),
            );
        }
        txn(&c, "2026-12-15", -18000, "Steakhouse", Some("Restaurants"));
        let a = run(&Unusual, &c, "2026-12-19");
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].title, "Unusually large Restaurants charge");
    }

    #[test]
    fn duplicate_same_day_same_amount() {
        let c = ledger();
        txn(&c, "2026-12-10", -1299, "Shop", None);
        txn(&c, "2026-12-11", -1299, "Shop", None);
        txn(&c, "2026-12-11", -1300, "Shop", None);
        assert_eq!(run(&Duplicate, &c, "2026-12-19").len(), 1);
        /* A third 12.99 makes it a habit */
        txn(&c, "2026-11-20", -1299, "Shop", None);
        assert!(run(&Duplicate, &c, "2026-12-19").is_empty());
    }

    #[test]
    fn new_subscription_then_price_rise() {
        let c = ledger();
        for d in ["2026-09-03", "2026-10-03", "2026-11-03"] {
            txn(&c, d, -1099, "Stream", None);
        }
        let a = run(&Recurring, &c, "2026-11-10");
        assert_eq!(a[0].title, "New monthly charge detected");
        txn(&c, "2026-12-03", -1299, "Stream", None);
        let a = run(&Recurring, &c, "2026-12-10");
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].title, "A monthly charge went up");
    }
}
