/************************************************************************************************
 * @file   analyze_cmd.rs
 *
 * @brief  `fin analyze` commands, subscriptions, cash flow, forecast, places and FX cost
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! `fin analyze` commands, subscriptions, cash flow, forecast, places and FX cost

use crate::native;
use anyhow::{Context, Result};
use chrono::NaiveDate;
use clap::Subcommand;
use fin_core::analysis::{cashflow, distribution, forecast, fx_cost, places, recurring};
use fin_core::db::Connection;
use fin_core::{Currency, Money};

/// Questions the analysis can answer
#[derive(Subcommand)]
pub enum AnalyzeCmd {
    /// Subscriptions and other regular charges, with yearly cost
    Recurring,
    /// Savings rate, burn and runway
    Cashflow,
    /// Month-end spending forecast and how it did on past months
    Forecast,
    /// Cost per day by period and by city
    Places,
    /// What currency conversions cost against the Bank of Canada rate
    FxCost,
    /// Shape of daily spending over the last year
    Days,
    /// Loan payoff date at a monthly payment
    Debt {
        /// Payment in the loan's currency
        payment: String,
    },
}

/// Basis points as "12.3%"
fn pct(bps: i64) -> String {
    let sign = if bps < 0 { "-" } else { "" };
    format!("{sign}{}.{}%", bps.abs() / 100, bps.abs() % 100 / 10)
}

pub fn run(conn: &Connection, rc: Currency, as_of: NaiveDate, cmd: AnalyzeCmd) -> Result<()> {
    let m = |v: i64| native(v, rc.code());
    match cmd {
        AnalyzeCmd::Recurring => {
            let all = recurring::list(conn, as_of)?;
            for s in &all {
                println!(
                    "{:<28} {} {:<16} {} a year  {}",
                    s.merchant.chars().take(28).collect::<String>(),
                    native(s.amount_minor, &s.currency),
                    s.cadence,
                    m(s.yearly_report_minor),
                    s.next_date
                        .as_ref()
                        .map_or("looks cancelled".into(), |d| format!("next {d}"))
                );
            }
            let yearly = all.iter().filter(|s| s.active);
            let yearly: i64 = yearly.map(|s| s.yearly_report_minor).sum();
            println!("Active total {} a year", m(yearly));
        }
        AnalyzeCmd::Cashflow => {
            let f = cashflow::cashflow(conn, as_of)?;
            for x in &f.months {
                println!(
                    "{}  in {}  out {}  saved {}  {}{}",
                    x.month,
                    m(x.income_minor),
                    m(x.spend_minor),
                    m(x.saved_minor),
                    x.savings_rate_bps.map(pct).unwrap_or_default(),
                    if x.complete { "" } else { "  (partial)" }
                );
            }
            println!(
                "Typical month {} (median of {}), mean {}",
                m(f.burn_minor),
                f.burn_months,
                m(f.burn_mean_minor)
            );
            if let Some(t) = f.runway_tenths {
                println!(
                    "Cash {} lasts about {}.{} months with no income",
                    m(f.liquid_minor),
                    t / 10,
                    t % 10
                );
            }
            if let Some(r) = f.savings_rate_bps {
                println!("Savings rate over the last full months {}", pct(r));
            }
        }
        AnalyzeCmd::Forecast => {
            let r = forecast::report(conn, as_of)?;
            let Some(f) = &r.current else {
                println!("Needs at least 30 days of history.");
                return Ok(());
            };
            println!(
                "{} likely ends at {}, 80% between {} and {}",
                f.month,
                m(f.mid_minor),
                m(f.low_minor),
                m(f.high_minor)
            );
            println!("Spent {} with {} days left", m(f.spent_minor), f.days_left);
            for b in &f.bills {
                println!("  due {}  {}  {}", b.date, m(b.amount_minor), b.merchant);
            }
            for b in &r.backtest {
                println!(
                    "  {} from the 15th, {} to {}, actual {}  {}",
                    b.month,
                    m(b.low_minor),
                    m(b.high_minor),
                    m(b.actual_minor),
                    if b.hit { "inside" } else { "missed" }
                );
            }
        }
        AnalyzeCmd::Places => {
            for p in places::periods(conn, as_of)? {
                println!(
                    "#{} {:<18} {} to {}  {} a day, {} without rent",
                    p.period.id,
                    p.period.name,
                    p.period.start_date,
                    p.period.end_date,
                    m(p.per_day_minor),
                    m(p.per_day_no_rent_minor)
                );
            }
            for c in places::cities(conn, as_of)?.iter().take(15) {
                println!(
                    "{:<22} {:>3} days  {} typical day  {} total",
                    c.city,
                    c.days,
                    m(c.median_day_minor),
                    m(c.total_minor)
                );
            }
        }
        AnalyzeCmd::FxCost => {
            let report = fx_cost::report(conn)?;
            for c in report.conversions.iter().rev() {
                println!(
                    "{}  {} to {}  cost {}  {}",
                    c.date,
                    native(c.from_minor, &c.from_currency),
                    native(c.to_minor, &c.to_currency),
                    m(c.cost_minor),
                    c.route
                );
            }
            for r in report.routes {
                println!(
                    "{:<24} {:>3} conversions  {} sent  {} cost  {}.{:02}%",
                    r.route,
                    r.count,
                    m(r.volume_minor),
                    m(r.cost_minor),
                    r.cost_bps / 100,
                    r.cost_bps.abs() % 100
                );
            }
        }
        AnalyzeCmd::Days => {
            let d = distribution::daily(conn, as_of, 365)?.context("nothing spent yet")?;
            println!(
                "{} days, {} with no spending. Typical day {}, average {}, 90% are under {}",
                d.days,
                d.zero_days,
                m(d.median_minor),
                m(d.mean_minor),
                m(d.p90_minor)
            );
            println!("The top tenth of days hold {}% of it", d.top_tenth_pct);
            if let Some(w) = &d.weekend {
                println!(
                    "Weekday {}, weekend {}, p = {}% ({} days of {})",
                    m(w.weekday_median_minor),
                    m(w.weekend_median_minor),
                    w.p_pct,
                    w.days,
                    w.accounts.join(", ")
                );
            }
            for w in d.worst {
                println!("  {}  {}  {}", w.date, m(w.amount_minor), w.top_merchant);
            }
        }
        AnalyzeCmd::Debt { payment } => {
            let payment = Money::from_decimal_str(&payment, Currency::CAD)?.amount_minor;
            for d in cashflow::debts(conn, as_of, payment)? {
                let end =
                    d.payoff
                        .map_or("never, the payment does not cover interest".into(), |p| {
                            format!(
                                "paid off {} after {} payments, {} interest",
                                p.date,
                                p.months,
                                native(p.interest_minor, &d.currency)
                            )
                        });
                println!("{} {}  {end}", d.account, native(d.owed_minor, &d.currency));
            }
        }
    }
    Ok(())
}
