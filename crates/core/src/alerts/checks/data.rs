/************************************************************************************************
 * @file   data.rs
 *
 * @brief  Data quality checks, stale accounts, reconciliation gaps, review backlog
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Data quality checks, stale accounts, reconciliation gaps, review backlog

use crate::alerts::{fmt_money, Alert, Check, Ctx, Severity};
use crate::balances;
use anyhow::Result;
use chrono::{Datelike, NaiveDate};

/// Accounts with no import for a while
pub struct Stale;

impl Check for Stale {
    fn id(&self) -> &'static str {
        "stale_account"
    }

    fn describe(&self) -> &'static str {
        "Accounts with no import in stale_days, once per stretch"
    }

    fn run(&self, ctx: &Ctx<'_>) -> Result<Vec<Alert>> {
        let mut stmt = ctx.conn.prepare(
            "SELECT a.id, a.name, MAX(date(r.imported_at))
             FROM accounts a JOIN raw_imports r ON r.account_id = a.id
             WHERE a.archived = 0 GROUP BY a.id",
        )?;
        let rows: Vec<(i64, String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut out = Vec::new();
        for (id, name, last) in rows {
            let Ok(last_d) = NaiveDate::parse_from_str(&last, "%Y-%m-%d") else {
                continue;
            };
            let days = (ctx.today - last_d).num_days();
            if days <= ctx.cfg.stale_days {
                continue;
            }
            out.push(Alert {
                kind: self.id().into(),
                dedup_key: format!("stale:{id}:{last}"),
                severity: Severity::Info,
                title: format!("{name} hasn't synced in {days} days"),
                body: format!(
                    "Last import was {last}. Its balance, net worth and alerts are only as fresh as that."
                ),
                data: serde_json::json!({ "account": name, "last_import": last, "days": days }),
            });
        }
        Ok(out)
    }
}

/// Known balances the transactions between them do not add up to
pub struct Gaps;

impl Check for Gaps {
    fn id(&self) -> &'static str {
        "reconciliation_gap"
    }

    fn describe(&self) -> &'static str {
        "Two known balances that the transactions between them do not explain"
    }

    fn run(&self, _ctx: &Ctx<'_>) -> Result<Vec<Alert>> {
        Ok(balances::reconciliation_gaps(_ctx.conn)?
            .into_iter()
            .map(|g| Alert {
                kind: self.id().into(),
                dedup_key: format!("gap:{}:{}:{}", g.account, g.from, g.to),
                severity: Severity::Warn,
                title: format!("{} balance doesn't match its transactions", g.account),
                body: format!(
                    "Between {} and {} the known balance moved {}, the transactions add up to {}. \
                     {} is unexplained, likely a missing or duplicated transaction.",
                    g.from,
                    g.to,
                    fmt_money(g.expected_minor, &g.currency),
                    fmt_money(g.ledger_minor, &g.currency),
                    fmt_money(g.missing_minor, &g.currency)
                ),
                data: serde_json::to_value(&g).unwrap_or_default(),
            })
            .collect())
    }
}

/// Too many transactions waiting for a category
pub struct ReviewBacklog;

impl Check for ReviewBacklog {
    fn id(&self) -> &'static str {
        "review_backlog"
    }

    fn describe(&self) -> &'static str {
        "Uncategorized transactions past review_backlog, at most once a week"
    }

    fn run(&self, ctx: &Ctx<'_>) -> Result<Vec<Alert>> {
        let n: i64 = ctx.conn.query_row(
            "SELECT COUNT(*) FROM transactions
             WHERE category_id IS NULL AND transfer_group_id IS NULL",
            [],
            |r| r.get(0),
        )?;
        if n < ctx.cfg.review_backlog {
            return Ok(Vec::new());
        }
        let w = ctx.today.iso_week();
        Ok(vec![Alert {
            kind: self.id().into(),
            dedup_key: format!("review:{}-W{:02}", w.year(), w.week()),
            severity: Severity::Info,
            title: format!("{n} transactions need a category"),
            body: "Open Transactions, Needs review. Labeling one row teaches the whole merchant."
                .into(),
            data: serde_json::json!({ "count": n }),
        }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::{ledger, txn};
    use crate::alerts::AlertConfig;

    #[test]
    fn backlog_counts_uncategorized_once_a_week() {
        let c = ledger();
        let cfg = AlertConfig {
            review_backlog: 2,
            ..AlertConfig::default()
        };
        let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        txn(&c, "2026-12-01", -100, "A", None);
        assert!(ReviewBacklog
            .run(&Ctx {
                conn: &c,
                today,
                cfg: &cfg
            })
            .unwrap()
            .is_empty());
        txn(&c, "2026-12-02", -100, "B", None);
        let a = ReviewBacklog
            .run(&Ctx {
                conn: &c,
                today,
                cfg: &cfg,
            })
            .unwrap();
        assert_eq!(a[0].dedup_key, "review:2026-W51");
    }

    #[test]
    fn stale_after_threshold() {
        let c = ledger();
        c.execute(
            "INSERT INTO raw_imports(account_id, connector, filename, sha256, bytes, imported_at)
             VALUES (1, 'x', 'f', 'h', x'00', '2026-12-01 10:00:00')",
            [],
        )
        .unwrap();
        let cfg = AlertConfig::default();
        let at = |d| {
            Stale
                .run(&Ctx {
                    conn: &c,
                    today: d,
                    cfg: &cfg,
                })
                .unwrap()
        };
        assert!(at(NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()).is_empty());
        let a = at(NaiveDate::from_ymd_opt(2026, 12, 19).unwrap());
        assert_eq!(a[0].title, "Chequing hasn't synced in 18 days");
    }
}
