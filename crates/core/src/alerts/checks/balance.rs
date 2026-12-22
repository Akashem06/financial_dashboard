/************************************************************************************************
 * @file   balance.rs
 *
 * @brief  Low balance check, overdrawn accounts and user low-balance lines
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Low balance check, overdrawn accounts and user low-balance lines

use crate::alerts::{fmt_money, Alert, Check, Ctx, Severity};
use crate::analysis::cashflow;
use crate::balances::{self, Coverage};
use anyhow::Result;

/// Full months of spending before the runway is trusted
const MIN_BURN_MONTHS: usize = 3;

/// Account balance today against zero or the user's line for it
pub struct LowBalance;

impl Check for LowBalance {
    fn id(&self) -> &'static str {
        "low_balance"
    }

    fn describe(&self) -> &'static str {
        "Chequing or savings below zero, or any account below its low_balance line"
    }

    fn run(&self, ctx: &Ctx<'_>) -> Result<Vec<Alert>> {
        let today = ctx.today_str();
        let month = ctx.today.format("%Y-%m");
        let mut out = Vec::new();
        for l in balances::load_ledgers(ctx.conn)? {
            let at = l.balance_at(&today);
            if at.coverage == Coverage::NotOpen {
                continue;
            }
            let bal = at.balance_minor;
            let line = ctx.cfg.low_balance.get(&l.name).copied();
            let cash = matches!(l.kind.as_str(), "chequing" | "savings");
            /* Overdrawn first, then the user's line */
            let (tag, severity, title, body) = if cash && bal < 0 {
                (
                    "overdrawn",
                    Severity::Critical,
                    format!("{} is overdrawn", l.name),
                    format!("Balance is {} today.", fmt_money(bal, &l.currency)),
                )
            } else if let Some(line) = line.filter(|line| bal < *line) {
                (
                    "low",
                    Severity::Warn,
                    format!("{} is below its low-balance line", l.name),
                    format!(
                        "Balance is {}, your line is {}.",
                        fmt_money(bal, &l.currency),
                        fmt_money(line, &l.currency)
                    ),
                )
            } else {
                continue;
            };
            out.push(Alert {
                kind: self.id().into(),
                dedup_key: format!("low:{}:{month}:{tag}", l.account_id),
                severity,
                title,
                body,
                data: serde_json::json!({
                    "account": l.name, "balance_minor": bal, "currency": l.currency, "line": line,
                }),
            });
        }
        Ok(out)
    }
}

/// Liquid money against typical monthly spending
pub struct Runway;

impl Check for Runway {
    fn id(&self) -> &'static str {
        "runway"
    }

    fn describe(&self) -> &'static str {
        "Cash on hand covers fewer months of typical spending than runway_months"
    }

    fn run(&self, ctx: &Ctx<'_>) -> Result<Vec<Alert>> {
        let any: bool =
            ctx.conn
                .query_row("SELECT EXISTS(SELECT 1 FROM transactions)", [], |r| {
                    r.get(0)
                })?;
        if !any {
            return Ok(Vec::new());
        }
        let f = cashflow::cashflow(ctx.conn, ctx.today)?;
        let Some(tenths) = f
            .runway_tenths
            .filter(|t| f.burn_months >= MIN_BURN_MONTHS && *t < ctx.cfg.runway_months * 10)
        else {
            return Ok(Vec::new());
        };
        let rc = ctx.report_currency();
        Ok(vec![Alert {
            kind: self.id().into(),
            dedup_key: format!("runway:{}", ctx.today.format("%Y-%m")),
            severity: Severity::Warn,
            title: format!("Cash covers about {}.{} months", tenths / 10, tenths % 10),
            body: format!(
                "{} on hand after card debt, against a typical month of {} (median of {} months). \
                 Income is not counted.",
                fmt_money(f.liquid_minor, &rc),
                fmt_money(f.burn_minor, &rc),
                f.burn_months
            ),
            data: serde_json::json!({
                "runway_tenths": tenths, "liquid_minor": f.liquid_minor, "burn_minor": f.burn_minor,
            }),
        }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::{ledger, txn};
    use crate::alerts::AlertConfig;
    use chrono::NaiveDate;

    #[test]
    fn overdrawn_and_line() {
        let c = ledger();
        c.execute(
            "INSERT INTO balance_snapshots(account_id, date, balance_minor, source)
             VALUES (1, '2026-12-01', 10000, 'manual')",
            [],
        )
        .unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let mut cfg = AlertConfig::default();
        let run = |cfg: &AlertConfig| {
            LowBalance
                .run(&Ctx {
                    conn: &c,
                    today,
                    cfg,
                })
                .unwrap()
        };

        assert!(run(&cfg).is_empty());
        cfg.low_balance.insert("Chequing".into(), 20000);
        assert_eq!(run(&cfg)[0].title, "Chequing is below its low-balance line");
        txn(&c, "2026-12-10", -15000, "Rent", None);
        let a = run(&cfg);
        assert_eq!(
            (a[0].severity, a[0].title.as_str()),
            (Severity::Critical, "Chequing is overdrawn")
        );
    }
}
