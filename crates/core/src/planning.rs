use anyhow::Result;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::query::{self, DateRange};

// ── Domain types ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncomePlan {
    pub id: i64,
    pub label: String,
    pub employer: String,
    /// "internship" | "fulltime" | "school"
    pub plan_type: String,
    pub start_date: String,
    pub end_date: Option<String>,
    /// "hourly" | "salary" | "stipend"
    pub pay_type: String,
    /// Hourly rate or annual salary, in cents of the plan's currency.
    pub rate_minor: i64,
    pub currency: String,
    pub hours_per_week: f64,
    /// None = open-ended (fulltime).  Defaults to 16 for calculations when None.
    pub total_weeks: Option<i64>,
    pub ot_hours_per_week: f64,
    /// Weekly housing stipend, in cents.
    pub housing_stipend_minor: i64,
    pub housing_stipend_taxable: bool,
    /// Federal income tax effective rate, basis points (2200 = 22.00%).
    pub federal_tax_bps: i64,
    /// State/provincial tax effective rate, basis points.
    pub state_tax_bps: i64,
    /// True for CA non-resident interns: no FICA.
    pub fica_exempt: bool,
    /// 401k / RRSP pre-tax contribution, basis points of gross excl. stipend.
    pub k401_bps: i64,
    /// School only: tuition in cents (CAD).
    pub tuition_minor: i64,
    /// School only: total fees (co-op fee, student services, etc.) in cents.
    pub fees_minor: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanExpense {
    pub id: i64,
    pub plan_id: i64,
    pub category: String,
    pub amount_per_month_minor: i64,
    pub currency: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PlanSummary {
    pub currency: String,
    // ── Income breakdown ──────────────────────────────────────────────────
    pub base_pay_minor: i64,
    pub ot_pay_minor: i64,
    pub housing_stipend_minor: i64,
    pub gross_excl_stipend_minor: i64,
    pub taxable_stipend_minor: i64,
    pub total_gross_minor: i64,
    // ── Tax breakdown ─────────────────────────────────────────────────────
    pub federal_tax_minor: i64,
    pub state_tax_minor: i64,
    /// Social Security + Medicare, zero when `fica_exempt`
    pub fica_tax_minor: i64,
    pub k401_deduction_minor: i64,
    pub total_deducted_minor: i64,
    // ── Outcome ───────────────────────────────────────────────────────────
    pub net_takehome_minor: i64,
    pub total_expenses_minor: i64,
    /// Negative for school terms (net cost).
    pub net_savings_minor: i64,
    pub savings_per_week_minor: i64,
    pub savings_per_month_minor: i64,
    // ── School-specific ───────────────────────────────────────────────────
    pub tuition_and_fees_minor: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PlanVsActual {
    pub category: String,
    pub planned_per_month_minor: i64,
    pub planned_currency: String,
    /// From ledger; always CAD minor units.
    pub actual_per_month_report_minor: i64,
    pub months_elapsed: f64,
}

// ── CRUD ──────────────────────────────────────────────────────────────────────

pub fn list_plans(conn: &Connection) -> Result<Vec<IncomePlan>> {
    let mut stmt = conn.prepare(
        "SELECT id, label, employer, plan_type, start_date, end_date,
                pay_type, rate_minor, currency, hours_per_week, total_weeks,
                ot_hours_per_week, housing_stipend_minor, housing_stipend_taxable,
                federal_tax_bps, state_tax_bps, fica_exempt, k401_bps,
                tuition_minor, fees_minor
         FROM income_plans
         ORDER BY start_date",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(IncomePlan {
                id: r.get(0)?,
                label: r.get(1)?,
                employer: r.get(2)?,
                plan_type: r.get(3)?,
                start_date: r.get(4)?,
                end_date: r.get(5)?,
                pay_type: r.get(6)?,
                rate_minor: r.get(7)?,
                currency: r.get(8)?,
                hours_per_week: r.get(9)?,
                total_weeks: r.get(10)?,
                ot_hours_per_week: r.get(11)?,
                housing_stipend_minor: r.get(12)?,
                housing_stipend_taxable: r.get::<_, i64>(13)? != 0,
                federal_tax_bps: r.get(14)?,
                state_tax_bps: r.get(15)?,
                fica_exempt: r.get::<_, i64>(16)? != 0,
                k401_bps: r.get(17)?,
                tuition_minor: r.get(18)?,
                fees_minor: r.get(19)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn get_plan(conn: &Connection, id: i64) -> Result<IncomePlan> {
    let plan = conn.query_row(
        "SELECT id, label, employer, plan_type, start_date, end_date,
                pay_type, rate_minor, currency, hours_per_week, total_weeks,
                ot_hours_per_week, housing_stipend_minor, housing_stipend_taxable,
                federal_tax_bps, state_tax_bps, fica_exempt, k401_bps,
                tuition_minor, fees_minor
         FROM income_plans WHERE id = ?1",
        [id],
        |r| {
            Ok(IncomePlan {
                id: r.get(0)?,
                label: r.get(1)?,
                employer: r.get(2)?,
                plan_type: r.get(3)?,
                start_date: r.get(4)?,
                end_date: r.get(5)?,
                pay_type: r.get(6)?,
                rate_minor: r.get(7)?,
                currency: r.get(8)?,
                hours_per_week: r.get(9)?,
                total_weeks: r.get(10)?,
                ot_hours_per_week: r.get(11)?,
                housing_stipend_minor: r.get(12)?,
                housing_stipend_taxable: r.get::<_, i64>(13)? != 0,
                federal_tax_bps: r.get(14)?,
                state_tax_bps: r.get(15)?,
                fica_exempt: r.get::<_, i64>(16)? != 0,
                k401_bps: r.get(17)?,
                tuition_minor: r.get(18)?,
                fees_minor: r.get(19)?,
            })
        },
    )?;
    Ok(plan)
}

/// Insert (id == 0) or update (id != 0) a plan.  Returns the saved row.
pub fn upsert_plan(conn: &Connection, plan: &IncomePlan) -> Result<IncomePlan> {
    if plan.id == 0 {
        conn.execute(
            "INSERT INTO income_plans
             (label, employer, plan_type, start_date, end_date, pay_type,
              rate_minor, currency, hours_per_week, effective_tax_bps, living_cost_weekly_minor,
              total_weeks, ot_hours_per_week, housing_stipend_minor, housing_stipend_taxable,
              federal_tax_bps, state_tax_bps, fica_exempt, k401_bps, tuition_minor, fees_minor)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,0,0,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
            params![
                plan.label,
                plan.employer,
                plan.plan_type,
                plan.start_date,
                plan.end_date,
                plan.pay_type,
                plan.rate_minor,
                plan.currency,
                plan.hours_per_week,
                plan.total_weeks,
                plan.ot_hours_per_week,
                plan.housing_stipend_minor,
                plan.housing_stipend_taxable as i64,
                plan.federal_tax_bps,
                plan.state_tax_bps,
                plan.fica_exempt as i64,
                plan.k401_bps,
                plan.tuition_minor,
                plan.fees_minor,
            ],
        )?;
        let new_id = conn.last_insert_rowid();
        get_plan(conn, new_id)
    } else {
        conn.execute(
            "UPDATE income_plans SET
              label=?2, employer=?3, plan_type=?4, start_date=?5, end_date=?6,
              pay_type=?7, rate_minor=?8, currency=?9, hours_per_week=?10,
              total_weeks=?11, ot_hours_per_week=?12, housing_stipend_minor=?13,
              housing_stipend_taxable=?14, federal_tax_bps=?15, state_tax_bps=?16,
              fica_exempt=?17, k401_bps=?18, tuition_minor=?19, fees_minor=?20
             WHERE id=?1",
            params![
                plan.id,
                plan.label,
                plan.employer,
                plan.plan_type,
                plan.start_date,
                plan.end_date,
                plan.pay_type,
                plan.rate_minor,
                plan.currency,
                plan.hours_per_week,
                plan.total_weeks,
                plan.ot_hours_per_week,
                plan.housing_stipend_minor,
                plan.housing_stipend_taxable as i64,
                plan.federal_tax_bps,
                plan.state_tax_bps,
                plan.fica_exempt as i64,
                plan.k401_bps,
                plan.tuition_minor,
                plan.fees_minor,
            ],
        )?;
        get_plan(conn, plan.id)
    }
}

pub fn delete_plan(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM income_plans WHERE id = ?1", [id])?;
    Ok(())
}

pub fn get_plan_expenses(conn: &Connection, plan_id: i64) -> Result<Vec<PlanExpense>> {
    let mut stmt = conn.prepare(
        "SELECT id, plan_id, category, amount_per_month_minor, currency
         FROM plan_expenses WHERE plan_id = ?1 ORDER BY id",
    )?;
    let rows = stmt
        .query_map([plan_id], |r| {
            Ok(PlanExpense {
                id: r.get(0)?,
                plan_id: r.get(1)?,
                category: r.get(2)?,
                amount_per_month_minor: r.get(3)?,
                currency: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn upsert_expense(
    conn: &Connection,
    plan_id: i64,
    category: &str,
    amount_per_month_minor: i64,
    currency: &str,
) -> Result<()> {
    conn.execute(
        "INSERT INTO plan_expenses(plan_id, category, amount_per_month_minor, currency)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(plan_id, category) DO UPDATE SET
           amount_per_month_minor = excluded.amount_per_month_minor,
           currency = excluded.currency",
        params![plan_id, category, amount_per_month_minor, currency],
    )?;
    Ok(())
}

pub fn delete_expense(conn: &Connection, plan_id: i64, category: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM plan_expenses WHERE plan_id = ?1 AND category = ?2",
        params![plan_id, category],
    )?;
    Ok(())
}

// ── Calculator ────────────────────────────────────────────────────────────────

/// Derive the term length in weeks.  Prefers the date range when end_date is set;
/// falls back to explicit total_weeks, then 16 as a default.
pub fn derived_weeks(plan: &IncomePlan) -> f64 {
    if let Some(ref end) = plan.end_date {
        let s = chrono::NaiveDate::parse_from_str(&plan.start_date, "%Y-%m-%d");
        let e = chrono::NaiveDate::parse_from_str(end, "%Y-%m-%d");
        if let (Ok(start), Ok(end)) = (s, e) {
            let w = (end - start).num_days() as f64 / 7.0;
            if w > 0.0 {
                return w;
            }
        }
    }
    plan.total_weeks.unwrap_or(16) as f64
}

/// Combined plan + its summary — used for the overview table.
#[derive(Debug, Serialize, Deserialize)]
pub struct PlanWithSummary {
    pub plan: IncomePlan,
    pub summary: PlanSummary,
}

pub fn all_plan_rows(conn: &Connection) -> Result<Vec<PlanWithSummary>> {
    list_plans(conn)?
        .into_iter()
        .map(|p| {
            let expenses = get_plan_expenses(conn, p.id)?;
            let summary = calculate_summary(&p, &expenses);
            Ok(PlanWithSummary { plan: p, summary })
        })
        .collect()
}

/// FICA on wages, 6.2% Social Security + 1.45% Medicare. Interns stay far below the SS wage base
const FICA_BPS: i64 = 765;

/// Pure function — no DB access.  All amounts in `plan.currency` minor units (cents).
pub fn calculate_summary(plan: &IncomePlan, expenses: &[PlanExpense]) -> PlanSummary {
    let weeks = derived_weeks(plan);
    let months = weeks / 4.0;

    let (
        base_pay,
        ot_pay,
        housing_stipend,
        taxable_stipend,
        gross_excl,
        total_gross,
        federal_tax,
        state_tax,
        fica_tax,
        k401,
        net_takehome,
        tuition_and_fees,
    ) = if plan.plan_type == "school" {
        let taf = (plan.tuition_minor + plan.fees_minor) as f64;
        (
            0f64, 0f64, 0f64, 0f64, 0f64, 0f64, 0f64, 0f64, 0f64, 0f64, 0f64, taf,
        )
    } else {
        // base_pay: rate_minor (cents/hr) × hours/wk × weeks = cents
        let base = plan.rate_minor as f64 * plan.hours_per_week * weeks;
        let ot = plan.rate_minor as f64 * 1.5 * plan.ot_hours_per_week * weeks;
        let stip = plan.housing_stipend_minor as f64 * months;
        let tax_stip = if plan.housing_stipend_taxable {
            stip
        } else {
            0.0
        };
        let gross = base + ot;
        let total = gross + tax_stip;
        let fed = total * plan.federal_tax_bps as f64 / 10_000.0;
        let state = total * plan.state_tax_bps as f64 / 10_000.0;
        let fica = if plan.fica_exempt {
            0.0
        } else {
            total * FICA_BPS as f64 / 10_000.0
        };
        let k4 = gross * plan.k401_bps as f64 / 10_000.0;
        let net = gross + stip - fed - state - fica - k4;
        (
            base, ot, stip, tax_stip, gross, total, fed, state, fica, k4, net, 0f64,
        )
    };

    let total_expenses: f64 = expenses
        .iter()
        .map(|e| e.amount_per_month_minor as f64 * months)
        .sum();

    let net_savings = net_takehome - total_expenses - tuition_and_fees;

    fn r(v: f64) -> i64 {
        v.round() as i64
    }

    PlanSummary {
        currency: plan.currency.clone(),
        base_pay_minor: r(base_pay),
        ot_pay_minor: r(ot_pay),
        housing_stipend_minor: r(housing_stipend),
        gross_excl_stipend_minor: r(gross_excl),
        taxable_stipend_minor: r(taxable_stipend),
        total_gross_minor: r(total_gross),
        federal_tax_minor: r(federal_tax),
        state_tax_minor: r(state_tax),
        fica_tax_minor: r(fica_tax),
        k401_deduction_minor: r(k401),
        total_deducted_minor: r(federal_tax + state_tax + fica_tax + k401),
        net_takehome_minor: r(net_takehome),
        total_expenses_minor: r(total_expenses),
        net_savings_minor: r(net_savings),
        savings_per_week_minor: if weeks > 0.0 {
            r(net_savings / weeks)
        } else {
            0
        },
        savings_per_month_minor: if months > 0.0 {
            r(net_savings / months)
        } else {
            0
        },
        tuition_and_fees_minor: r(tuition_and_fees),
    }
}

// ── Planned vs Actual ─────────────────────────────────────────────────────────

pub fn plan_vs_actual(
    conn: &Connection,
    plan: &IncomePlan,
    expenses: &[PlanExpense],
) -> Result<Vec<PlanVsActual>> {
    if expenses.is_empty() {
        return Ok(vec![]);
    }

    // Determine how many months of the plan have elapsed.
    let today = chrono::Local::now().naive_local().date();
    let start = chrono::NaiveDate::parse_from_str(&plan.start_date, "%Y-%m-%d")?;
    if start > today {
        return Ok(vec![]);
    }

    let end_str = plan.end_date.as_deref().unwrap_or("2099-12-31");
    let end = chrono::NaiveDate::parse_from_str(end_str, "%Y-%m-%d").unwrap_or(today);
    let clamped_end = end.min(today);

    let days_elapsed = (clamped_end - start).num_days().max(1) as f64;
    let months_elapsed = days_elapsed / 30.4375;

    // Query actual spending for the plan's elapsed date range.
    let range = DateRange {
        start: plan.start_date.clone(),
        end: clamped_end.format("%Y-%m-%d").to_string(),
    };
    let actual_spending = query::spending_by_category(conn, &range)?;

    let result = expenses
        .iter()
        .map(|exp| {
            let actual_report = actual_spending
                .iter()
                .find(|a| a.category.eq_ignore_ascii_case(&exp.category))
                .map(|a| a.amount_report_minor.unsigned_abs() as i64)
                .unwrap_or(0);

            let actual_per_month = if months_elapsed > 0.0 {
                (actual_report as f64 / months_elapsed).round() as i64
            } else {
                0
            };

            PlanVsActual {
                category: exp.category.clone(),
                planned_per_month_minor: exp.amount_per_month_minor,
                planned_currency: exp.currency.clone(),
                actual_per_month_report_minor: actual_per_month,
                months_elapsed,
            }
        })
        .collect();

    Ok(result)
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn intern1() -> IncomePlan {
        IncomePlan {
            id: 0,
            label: "Intern 1".into(),
            employer: "Acme".into(),
            plan_type: "internship".into(),
            start_date: "2027-01-04".into(),
            end_date: None, // fall through to total_weeks=16; date-derivation is tested separately
            pay_type: "hourly".into(),
            rate_minor: 4200, // $42.00/hr
            currency: "USD".into(),
            hours_per_week: 40.0,
            total_weeks: Some(16),
            ot_hours_per_week: 5.0,
            housing_stipend_minor: 50000, // $500/mo
            housing_stipend_taxable: false,
            federal_tax_bps: 2200,
            state_tax_bps: 700,
            fica_exempt: true,
            k401_bps: 0,
            tuition_minor: 0,
            fees_minor: 0,
        }
    }

    fn intern1_expenses() -> Vec<PlanExpense> {
        vec![
            PlanExpense {
                id: 0,
                plan_id: 0,
                category: "Rent".into(),
                amount_per_month_minor: 120000,
                currency: "USD".into(),
            },
            PlanExpense {
                id: 0,
                plan_id: 0,
                category: "Groceries".into(),
                amount_per_month_minor: 30000,
                currency: "USD".into(),
            },
            PlanExpense {
                id: 0,
                plan_id: 0,
                category: "Restaurants".into(),
                amount_per_month_minor: 20000,
                currency: "USD".into(),
            },
            PlanExpense {
                id: 0,
                plan_id: 0,
                category: "Entertainment".into(),
                amount_per_month_minor: 10000,
                currency: "USD".into(),
            },
            PlanExpense {
                id: 0,
                plan_id: 0,
                category: "Other".into(),
                amount_per_month_minor: 20000,
                currency: "USD".into(),
            },
        ]
    }

    #[test]
    fn intern1_summary_matches_hand_calc() {
        let s = calculate_summary(&intern1(), &intern1_expenses());
        // Base 42 × 40 × 16 | OT 42 × 1.5 × 5 × 16 | Stipend 500 × 4
        assert_eq!(s.base_pay_minor, 2_688_000); // $26,880.00
        assert_eq!(s.ot_pay_minor, 504_000);
        assert_eq!(s.housing_stipend_minor, 200_000); // $500/mo × 4 months
                                                      // Gross excl stipend = 26880 + 5040 = 31920
        assert_eq!(s.gross_excl_stipend_minor, 3_192_000);
        // Federal 22% of 31920 = 7022.40
        assert_eq!(s.federal_tax_minor, 702_240);
        // CA 7% of 31920 = 2234.40
        assert_eq!(s.state_tax_minor, 223_440);
        // Net = 31920 + 2000 - 7022.40 - 2234.40 = 24663.20 → 2466320
        assert_eq!(s.net_takehome_minor, 2_466_320);
        // Total expenses = 2000/mo × 4 months = 8000 → 800000
        assert_eq!(s.total_expenses_minor, 800_000);
        // Net savings = 24663.20 - 8000 = 16663.20 → 1666320
        assert_eq!(s.net_savings_minor, 1_666_320);
        assert_eq!(s.fica_tax_minor, 0);
    }

    #[test]
    fn fica_deducted_when_not_exempt() {
        let plan = IncomePlan {
            fica_exempt: false,
            ..intern1()
        };
        let s = calculate_summary(&plan, &intern1_expenses());
        // FICA 7.65% of 31920 = 2441.88
        assert_eq!(s.fica_tax_minor, 244_188);
        // Net = 24663.20 - 2441.88 = 22221.32
        assert_eq!(s.net_takehome_minor, 2_222_132);
        assert_eq!(s.total_deducted_minor, 702_240 + 223_440 + 244_188);
    }

    #[test]
    fn school_term_cost() {
        let plan = IncomePlan {
            id: 0,
            label: "Fall term".into(),
            employer: "University".into(),
            plan_type: "school".into(),
            start_date: "2026-09-01".into(),
            end_date: None, // fall through to total_weeks=16
            pay_type: "stipend".into(),
            rate_minor: 0,
            currency: "CAD".into(),
            hours_per_week: 0.0,
            total_weeks: Some(16),
            ot_hours_per_week: 0.0,
            housing_stipend_minor: 0,
            housing_stipend_taxable: false,
            federal_tax_bps: 0,
            state_tax_bps: 0,
            fica_exempt: false,
            k401_bps: 0,
            tuition_minor: 500_000, // $5,000
            fees_minor: 50_000,     // $500
        };
        let expenses = vec![
            PlanExpense {
                id: 0,
                plan_id: 0,
                category: "Rent".into(),
                amount_per_month_minor: 80000,
                currency: "CAD".into(),
            },
            PlanExpense {
                id: 0,
                plan_id: 0,
                category: "Groceries".into(),
                amount_per_month_minor: 25000,
                currency: "CAD".into(),
            },
            PlanExpense {
                id: 0,
                plan_id: 0,
                category: "Restaurants".into(),
                amount_per_month_minor: 15000,
                currency: "CAD".into(),
            },
            PlanExpense {
                id: 0,
                plan_id: 0,
                category: "Entertainment".into(),
                amount_per_month_minor: 10000,
                currency: "CAD".into(),
            },
            PlanExpense {
                id: 0,
                plan_id: 0,
                category: "Transport".into(),
                amount_per_month_minor: 5000,
                currency: "CAD".into(),
            },
            PlanExpense {
                id: 0,
                plan_id: 0,
                category: "Subscriptions".into(),
                amount_per_month_minor: 2000,
                currency: "CAD".into(),
            },
            PlanExpense {
                id: 0,
                plan_id: 0,
                category: "Shopping".into(),
                amount_per_month_minor: 8000,
                currency: "CAD".into(),
            },
            PlanExpense {
                id: 0,
                plan_id: 0,
                category: "Other".into(),
                amount_per_month_minor: 5000,
                currency: "CAD".into(),
            },
        ];
        let s = calculate_summary(&plan, &expenses);
        assert_eq!(s.tuition_and_fees_minor, 550_000); // $5,500
                                                       // total expenses: 1500/mo × 4 mo = 6000 → 600000
        assert_eq!(s.total_expenses_minor, 600_000);
        // net savings = 0 - 600000 - 550000 = -1150000  (net cost)
        assert_eq!(s.net_savings_minor, -1_150_000);
    }
}
