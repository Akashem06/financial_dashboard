/************************************************************************************************
 * @file   budget.rs
 *
 * @brief  Budget pace check against the current plan or standing budget
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Budget pace check against the current plan or standing budget

use crate::alerts::{fmt_money, Alert, Check, Ctx, Severity};
use crate::budgets::{self, Line};
use anyhow::Result;

/// Projected spend at or above this percent of budget counts as off pace
const PACE_PCT: i64 = 125;

/// Month-to-date spend per category against its budget
pub struct BudgetPace;

/// How far over a category is, loudest first
enum Level {
    /// Spent more than the whole month's budget
    Over,
    /// Past the warning line
    Warn,
    /// Run rate projects past the budget, percent and amount
    Pace(i64, i64),
}

impl Check for BudgetPace {
    fn id(&self) -> &'static str {
        "budget_pace"
    }

    fn describe(&self) -> &'static str {
        "Month-to-date spend per category against the current plan or standing budget"
    }

    fn run(&self, ctx: &Ctx<'_>) -> Result<Vec<Alert>> {
        let rc = ctx.report_currency();
        let view = budgets::month(ctx.conn, ctx.today)?;
        let left = view.days_in_month - view.day;
        let month = ctx.today.format("%B");
        let ignored = |cat: &str| {
            ctx.cfg
                .budget_ignore
                .iter()
                .any(|i| i.eq_ignore_ascii_case(cat))
        };

        let mut out = Vec::new();
        for l in view.lines.iter().filter(|l| !ignored(&l.category)) {
            let Some(level) = level(l, ctx.cfg.budget_warn_pct) else {
                continue;
            };
            let cat = &l.category;
            let source = match l.plan_id {
                Some(_) => format!("plan \"{}\"", l.source),
                None => "your standing budget".into(),
            };
            let base = format!(
                "Spent {} of {} on {cat} in {month}, {left} days left. Budget from {source}.",
                fmt_money(l.spent_minor, &rc),
                fmt_money(l.budget_minor, &rc)
            );
            let (tag, severity, title, body) = match level {
                Level::Over => (
                    "over",
                    Severity::Warn,
                    format!("{cat} is over this month's budget"),
                    base,
                ),
                Level::Warn => (
                    "warn",
                    Severity::Info,
                    format!("{cat} at {}% of this month's budget", l.pct),
                    base,
                ),
                Level::Pace(pct, projected) => (
                    "pace",
                    Severity::Info,
                    format!("{cat} on pace for {pct}% of this month's budget"),
                    format!(
                        "{base} At this rate about {} by month end.",
                        fmt_money(projected, &rc)
                    ),
                ),
            };
            let owner = l.plan_id.map_or("standing".into(), |id| id.to_string());
            out.push(Alert {
                kind: self.id().into(),
                dedup_key: format!("budget:{owner}:{cat}:{}:{tag}", view.month),
                severity,
                title,
                body,
                data: serde_json::json!({
                    "category": cat, "spent_report_minor": l.spent_minor,
                    "budget_report_minor": l.budget_minor,
                    "day": view.day, "days_in_month": view.days_in_month,
                }),
            });
        }
        Ok(out)
    }
}

/// Pick the loudest level that applies
fn level(l: &Line, warn_pct: i64) -> Option<Level> {
    if l.spent_minor > l.budget_minor {
        return Some(Level::Over);
    }
    if l.pct >= warn_pct {
        return Some(Level::Warn);
    }
    let projected = l.projected_minor?;
    let pct = projected * 100 / l.budget_minor;
    (pct >= PACE_PCT).then_some(Level::Pace(pct, projected))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::{ledger, txn};
    use crate::alerts::AlertConfig;
    use chrono::NaiveDate;

    fn run_on(c: &rusqlite::Connection, today: &str) -> Vec<Alert> {
        let cfg = AlertConfig::default();
        let today = NaiveDate::parse_from_str(today, "%Y-%m-%d").unwrap();
        BudgetPace
            .run(&Ctx {
                conn: c,
                today,
                cfg: &cfg,
            })
            .unwrap()
    }

    fn plan(c: &rusqlite::Connection) {
        c.execute(
            "INSERT INTO income_plans(id, label, employer, start_date, end_date, pay_type,
                                      rate_minor, currency, hours_per_week, effective_tax_bps)
             VALUES (1, 'Term', 'School', '2026-09-01', '2026-12-31', 'stipend', 0, 'CAD', 0, 0)",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO plan_expenses(plan_id, category, amount_per_month_minor, currency)
             VALUES (1, 'Restaurants', 30000, 'CAD'), (1, 'Rent', 90000, 'CAD')",
            [],
        )
        .unwrap();
    }

    #[test]
    fn warns_over_and_skips_rent() {
        let c = ledger();
        plan(&c);
        txn(&c, "2026-12-01", -90000, "Landlord", Some("Rent"));
        txn(&c, "2026-12-05", -12000, "Taqueria", Some("Restaurants"));
        txn(&c, "2026-12-08", -13000, "Bistro", Some("Restaurants"));
        let a = run_on(&c, "2026-12-10");
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].title, "Restaurants at 83% of this month's budget");
        txn(&c, "2026-12-11", -9000, "Sushi", Some("Restaurants"));
        assert!(run_on(&c, "2026-12-12")[0].dedup_key.ends_with(":over"));
    }

    #[test]
    fn pace_needs_spread_out_spending() {
        let c = ledger();
        plan(&c);
        for d in ["02", "04", "06", "08"] {
            txn(
                &c,
                &format!("2026-12-{d}"),
                -3000,
                "Cafe",
                Some("Restaurants"),
            );
        }
        /* 120.00 by day 8 of 31 projects 465.00, 155% of 300.00 */
        let a = run_on(&c, "2026-12-08");
        assert_eq!(
            a[0].title,
            "Restaurants on pace for 155% of this month's budget"
        );
        assert!(run_on(&c, "2026-12-06").is_empty());
    }
}
