/************************************************************************************************
 * @file   budgets.rs
 *
 * @brief  Monthly budgets per category and how this month is tracking
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 *
 * @details The income plan covering today wins, a standing budget fills in any category it does
 *          not mention. Spending under a parent category includes its children.
 ************************************************************************************************/
//! Monthly budgets per category and how this month is tracking

use crate::alerts::checks::charges;
use crate::analysis::{iso, month_end, month_start};
use crate::money::{Currency, Money};
use crate::query::{self, DateRange};
use crate::{fx, planning};
use anyhow::{anyhow, bail, Result};
use chrono::{Datelike, NaiveDate};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashMap;

/// Pace needs this many days of the month before it means anything
const PACE_MIN_DAY: i64 = 7;

/// A standing budget
#[derive(Debug, Serialize)]
pub struct Budget {
    /// Category name
    pub category: String,
    /// Per calendar month, native
    pub amount_minor: i64,
    /// Native currency
    pub currency: String,
}

/// One category's month so far, reporting currency
#[derive(Debug, Serialize)]
pub struct Line {
    /// Category name
    pub category: String,
    /// Budget for the whole month
    pub budget_minor: i64,
    /// Spent so far, refunds netted
    pub spent_minor: i64,
    /// Percent of the budget spent
    pub pct: i64,
    /// Month total at this rate, None early in the month or when one charge dominates
    pub projected_minor: Option<i64>,
    /// Plan label, or "standing budget"
    pub source: String,
    /// Plan row id, None for a standing budget
    pub plan_id: Option<i64>,
}

/// The month so far across every budget
#[derive(Debug, Serialize)]
pub struct MonthView {
    /// YYYY-MM
    pub month: String,
    /// Days gone, today included
    pub day: i64,
    /// Days in the month
    pub days_in_month: i64,
    /// Most used budget first
    pub lines: Vec<Line>,
}

/// Every standing budget
///
/// # Errors
/// Returns an error if the query fails
pub fn list(conn: &Connection) -> Result<Vec<Budget>> {
    let mut stmt = conn.prepare(
        "SELECT c.name, b.amount_minor, b.currency FROM budgets b
         JOIN categories c ON c.id = b.category_id ORDER BY c.name",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Budget {
                category: r.get(0)?,
                amount_minor: r.get(1)?,
                currency: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Set a category's standing budget from a decimal amount, zero or blank removes it
///
/// # Errors
/// Returns an error for an unknown or non-expense category, or a bad amount
pub fn set(conn: &Connection, category: &str, amount: &str, currency: &str) -> Result<()> {
    let found: Option<(i64, String)> = conn
        .query_row(
            "SELECT id, kind FROM categories WHERE name = ?1",
            [category],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (id, kind) = found.ok_or_else(|| anyhow!("no category named {category:?}"))?;
    if kind != "expense" {
        bail!("{category} is not an expense category");
    }
    let cur: Currency = currency.parse()?;
    let minor = match amount.trim() {
        "" => 0,
        a => Money::from_decimal_str(a, cur)?.amount_minor,
    };
    if minor < 0 {
        bail!("a budget cannot be negative");
    }
    if minor == 0 {
        conn.execute("DELETE FROM budgets WHERE category_id = ?1", [id])?;
    } else {
        conn.execute(
            "INSERT OR REPLACE INTO budgets(category_id, amount_minor, currency) VALUES (?1, ?2, ?3)",
            rusqlite::params![id, minor, cur.code()],
        )?;
    }
    Ok(())
}

/// Category, native amount, currency, source label and plan id
type Target = (String, i64, String, String, Option<i64>);

/// Budgets in force on a date, plan lines first
fn targets(conn: &Connection, today: &str) -> Result<Vec<Target>> {
    let plan: Option<(i64, String)> = conn
        .query_row(
            "SELECT id, label FROM income_plans
             WHERE start_date <= ?1 AND (end_date IS NULL OR end_date >= ?1)
             ORDER BY start_date DESC LIMIT 1",
            [today],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let mut out: Vec<Target> = Vec::new();
    if let Some((id, label)) = plan {
        for e in planning::get_plan_expenses(conn, id)? {
            out.push((
                e.category,
                e.amount_per_month_minor,
                e.currency,
                label.clone(),
                Some(id),
            ));
        }
    }
    for b in list(conn)? {
        if !out.iter().any(|t| t.0.eq_ignore_ascii_case(&b.category)) {
            out.push((
                b.category,
                b.amount_minor,
                b.currency,
                "standing budget".into(),
                None,
            ));
        }
    }
    Ok(out)
}

/// Lower-case category name to its lower-case parent
fn parents(conn: &Connection) -> Result<HashMap<String, String>> {
    let mut stmt = conn.prepare(
        "SELECT LOWER(c.name), LOWER(p.name) FROM categories c JOIN categories p ON p.id = c.parent_id",
    )?;
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// How every budget is tracking in the month of `today`
///
/// # Errors
/// Returns an error if a query fails
pub fn month(conn: &Connection, today: NaiveDate) -> Result<MonthView> {
    let start = iso(month_start(today));
    let end = iso(today);
    let day = i64::from(today.day());
    let dim = i64::from(month_end(today).day());
    let spend = query::spending_by_category(
        conn,
        &DateRange {
            start: start.clone(),
            end: end.clone(),
        },
    )?;
    let month_charges = charges(conn, &start)?;
    let parents = parents(conn)?;
    let belongs = |cat: &str, target: &str| {
        let cat = cat.to_lowercase();
        let target = target.to_lowercase();
        cat == target || parents.get(&cat) == Some(&target)
    };

    let mut lines = Vec::new();
    for (category, native, currency, source, plan_id) in targets(conn, &end)? {
        let budget = fx::to_report_minor(conn, native, &currency, &end)?.filter(|b| *b > 0);
        let Some(budget) = budget else { continue };
        let spent: i64 = spend
            .iter()
            .filter(|s| belongs(&s.category, &category))
            .map(|s| -s.amount_report_minor)
            .sum::<i64>()
            .max(0);
        /* One big charge (a deposit, a flight) makes the run rate meaningless */
        let biggest = month_charges
            .iter()
            .filter(|c| c.category.as_deref().is_some_and(|c| belongs(c, &category)))
            .filter_map(|c| c.report_minor.map(i64::abs))
            .max()
            .unwrap_or(0);
        let steady = day >= PACE_MIN_DAY && biggest * 2 < spent;
        lines.push(Line {
            category,
            budget_minor: budget,
            spent_minor: spent,
            pct: spent * 100 / budget,
            projected_minor: steady.then(|| spent * dim / day),
            source,
            plan_id,
        });
    }
    lines.sort_by_key(|l| -l.pct);
    Ok(MonthView {
        month: today.format("%Y-%m").to_string(),
        day,
        days_in_month: dim,
        lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::{ledger, txn};
    use crate::categories;

    #[test]
    fn parent_budget_counts_children() {
        let c = ledger();
        categories::add(&c, "Food", "expense").unwrap();
        for k in ["Groceries", "Restaurants"] {
            categories::set_parent(&c, k, Some("Food")).unwrap();
        }
        set(&c, "Food", "300", "CAD").unwrap();
        assert!(set(&c, "Income", "5", "CAD").is_err());
        txn(&c, "2026-12-02", -6000, "Grocer", Some("Groceries"));
        txn(&c, "2026-12-03", -5000, "Bistro", Some("Restaurants"));
        txn(&c, "2026-12-04", -4000, "Cafe", Some("Restaurants"));
        let v = month(&c, NaiveDate::from_ymd_opt(2026, 12, 10).unwrap()).unwrap();
        assert_eq!((v.lines[0].spent_minor, v.lines[0].pct), (15_000, 50));
        assert_eq!(v.lines[0].projected_minor, Some(46_500));
        set(&c, "Food", "", "CAD").unwrap();
        assert!(list(&c).unwrap().is_empty());
    }
}
