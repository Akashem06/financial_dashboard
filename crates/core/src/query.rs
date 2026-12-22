/// Read-only query API. All results are in reporting currency minor units unless noted.
/// This is the layer the CLI, desktop UI, and MCP server will call.
use crate::balances::{self, AccountLedger, Coverage};
use anyhow::Result;
use chrono::{Datelike, NaiveDate};
use rusqlite::Connection;
use serde::Serialize;

// ── Date range ────────────────────────────────────────────────────────────────

pub struct DateRange {
    pub start: String, // YYYY-MM-DD inclusive
    pub end: String,   // YYYY-MM-DD inclusive
}

impl DateRange {
    pub fn month(ym: &str) -> Self {
        // ym = "YYYY-MM"
        Self {
            start: format!("{ym}-01"),
            end: format!("{ym}-31"),
        }
    }

    pub fn year(y: &str) -> Self {
        Self {
            start: format!("{y}-01-01"),
            end: format!("{y}-12-31"),
        }
    }
}

// ── Results ───────────────────────────────────────────────────────────────────

#[derive(Serialize)]
pub struct CategorySpend {
    pub category: String,
    pub amount_report_minor: i64,
    pub tx_count: i64,
    pub has_missing_fx: bool,
}

#[derive(Serialize)]
pub struct BucketSpend {
    pub bucket: String,
    pub amount_report_minor: i64,
}

#[derive(Serialize)]
pub struct MerchantSpend {
    pub description: String,
    pub amount_report_minor: i64,
    pub visit_count: i64,
}

#[derive(Serialize)]
pub struct AccountBalance {
    pub name: String,
    pub kind: String,
    pub currency: String,
    pub balance_native: i64,
    pub balance_report: i64,
    pub fx_missing: bool,
    /// Whether the balance is inside our data range or held flat before it
    pub coverage: Coverage,
    /// First date we have data for this account
    pub coverage_start: Option<String>,
}

#[derive(Serialize)]
pub struct NetWorth {
    pub accounts: Vec<AccountBalance>,
    pub assets_report: i64,
    pub liabilities_report: i64,
    pub net_worth_report: i64,
    pub as_of: String,
    pub unconverted_currencies: Vec<String>,
    /// True when any account is extrapolated, so the total is a best guess
    pub partial: bool,
}

#[derive(Serialize)]
pub struct TxnRow {
    pub id: i64,
    pub posted_date: String,
    pub description_raw: String,
    pub amount_minor: i64,
    pub currency: String,
    pub category: Option<String>,
    pub account_name: String,
    pub transfer_group_id: Option<i64>,
    /// How the category was decided (override, rule, memory, source_map, learned, transfer, refund)
    pub category_source: Option<String>,
    /// Model or memory confidence in [0, 1], when one applies
    pub category_confidence: Option<f64>,
    /// Below-threshold model suggestion for an uncategorized row
    pub suggested_category: Option<String>,
    /// Cleaned merchant name from the connector
    pub merchant: Option<String>,
}

pub struct TxnFilter<'a> {
    pub limit: usize,
    pub offset: usize,
    pub search: Option<&'a str>,
    pub category: Option<&'a str>,
    pub start: Option<&'a str>,
    pub end: Option<&'a str>,
}

pub fn recent_transactions(conn: &Connection, f: TxnFilter<'_>) -> Result<Vec<TxnRow>> {
    let pattern = format!("%{}%", f.search.unwrap_or(""));
    let cat_pattern = format!("%{}%", f.category.unwrap_or(""));
    let start = f.start.unwrap_or("2000-01-01");
    let end = f.end.unwrap_or("2099-12-31");
    let mut stmt = conn.prepare(
        "SELECT t.id, t.posted_date, t.description_raw, t.amount_minor, t.currency,
                c.name, a.name, t.transfer_group_id, t.category_source,
                t.category_confidence, sc.name, t.merchant
         FROM transactions t
         JOIN accounts a ON a.id = t.account_id
         LEFT JOIN categories c ON c.id = t.category_id
         LEFT JOIN categories sc ON sc.id = t.suggested_category_id
         WHERE (?1 = '%' OR t.description_raw LIKE ?1)
           AND (?2 = '%' OR COALESCE(c.name,'Uncategorized') LIKE ?2)
           AND t.posted_date BETWEEN ?3 AND ?4
         ORDER BY t.posted_date DESC, t.id DESC
         LIMIT ?5 OFFSET ?6",
    )?;
    let rows = stmt
        .query_map(
            rusqlite::params![
                pattern,
                cat_pattern,
                start,
                end,
                f.limit as i64,
                f.offset as i64
            ],
            |r| {
                Ok(TxnRow {
                    id: r.get(0)?,
                    posted_date: r.get(1)?,
                    description_raw: r.get(2)?,
                    amount_minor: r.get(3)?,
                    currency: r.get(4)?,
                    category: r.get(5)?,
                    account_name: r.get(6)?,
                    transfer_group_id: r.get(7)?,
                    category_source: r.get(8)?,
                    category_confidence: r.get(9)?,
                    suggested_category: r.get(10)?,
                    merchant: r.get(11)?,
                })
            },
        )?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

// ── spending_by_category ──────────────────────────────────────────────────────

pub fn spending_by_category(conn: &Connection, range: &DateRange) -> Result<Vec<CategorySpend>> {
    // Pull all expense transactions in range, excluding transfers.
    let mut stmt = conn.prepare(
        "SELECT t.posted_date, t.amount_minor, t.currency,
                COALESCE(c.name, 'Uncategorized') AS cat
         FROM transactions t
         LEFT JOIN categories c ON c.id = t.category_id
         WHERE t.posted_date BETWEEN ?1 AND ?2
           AND (t.amount_minor < 0 OR t.refund_of_id IS NOT NULL)
           AND t.transfer_group_id IS NULL
           AND (c.kind IS NULL OR c.kind != 'transfer')
         ORDER BY cat, t.posted_date",
    )?;

    struct Row {
        date: String,
        amount: i64,
        currency: String,
        category: String,
    }

    let rows: Vec<Row> = stmt
        .query_map(rusqlite::params![range.start, range.end], |r| {
            Ok(Row {
                date: r.get(0)?,
                amount: r.get(1)?,
                currency: r.get(2)?,
                category: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    // Accumulate per category, converting to the reporting currency.
    let mut map: std::collections::HashMap<String, (i64, i64, bool)> =
        std::collections::HashMap::new(); // cat → (report_minor, count, missing_fx)

    for row in &rows {
        let cad = to_report(conn, row.amount, &row.currency, &row.date)?;
        let entry = map.entry(row.category.clone()).or_default();
        match cad {
            Some(v) => entry.0 += v,
            None => entry.2 = true,
        }
        entry.1 += 1;
    }

    let mut results: Vec<CategorySpend> = map
        .into_iter()
        .map(|(cat, (amt, cnt, missing))| CategorySpend {
            category: cat,
            amount_report_minor: amt,
            tx_count: cnt,
            has_missing_fx: missing,
        })
        .collect();

    // Sort most spent first (most negative).
    results.sort_by_key(|r| r.amount_report_minor);
    Ok(results)
}

// ── spending_trend ────────────────────────────────────────────────────────────

#[derive(Serialize)]
pub struct MonthlySpend {
    pub month: String, // "YYYY-MM"
    pub category: String,
    pub amount_report_minor: i64,
    pub tx_count: i64,
}

/// Monthly spending per category over a date range, converted to the reporting currency.
/// Returns rows sorted by (month ASC, category ASC).
pub fn spending_trend(conn: &Connection, start: &str, end: &str) -> Result<Vec<MonthlySpend>> {
    let mut stmt = conn.prepare(
        "SELECT t.posted_date, t.amount_minor, t.currency,
                strftime('%Y-%m', t.posted_date) AS month,
                COALESCE(c.name, 'Uncategorized') AS cat
         FROM transactions t
         LEFT JOIN categories c ON c.id = t.category_id
         WHERE t.posted_date BETWEEN ?1 AND ?2
           AND (t.amount_minor < 0 OR t.refund_of_id IS NOT NULL)
           AND t.transfer_group_id IS NULL
           AND (c.kind IS NULL OR c.kind != 'transfer')
         ORDER BY month, cat, t.posted_date",
    )?;

    struct Row {
        date: String,
        amount: i64,
        currency: String,
        month: String,
        category: String,
    }

    let rows: Vec<Row> = stmt
        .query_map(rusqlite::params![start, end], |r| {
            Ok(Row {
                date: r.get(0)?,
                amount: r.get(1)?,
                currency: r.get(2)?,
                month: r.get(3)?,
                category: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut map: std::collections::BTreeMap<(String, String), (i64, i64)> =
        std::collections::BTreeMap::new();

    for row in &rows {
        let cad = to_report(conn, row.amount, &row.currency, &row.date)?.unwrap_or(row.amount);
        let entry = map
            .entry((row.month.clone(), row.category.clone()))
            .or_default();
        entry.0 += cad;
        entry.1 += 1;
    }

    Ok(map
        .into_iter()
        .map(|((month, category), (amount, count))| MonthlySpend {
            month,
            category,
            amount_report_minor: amount,
            tx_count: count,
        })
        .collect())
}

// ── spending_by_bucket ────────────────────────────────────────────────────────

#[derive(Clone, Copy)]
pub enum Bucket {
    Day,
    Week,
    Month,
}

pub fn spending_by_bucket(
    conn: &Connection,
    range: &DateRange,
    bucket: Bucket,
) -> Result<Vec<BucketSpend>> {
    let mut stmt = conn.prepare(
        "SELECT t.posted_date, t.amount_minor, t.currency
         FROM transactions t
         WHERE t.posted_date BETWEEN ?1 AND ?2
           AND (t.amount_minor < 0 OR t.refund_of_id IS NOT NULL)
           AND t.transfer_group_id IS NULL
         ORDER BY t.posted_date",
    )?;

    struct Row {
        date: String,
        amount: i64,
        currency: String,
    }

    let rows: Vec<Row> = stmt
        .query_map(rusqlite::params![range.start, range.end], |r| {
            Ok(Row {
                date: r.get(0)?,
                amount: r.get(1)?,
                currency: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut map: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    for row in &rows {
        let key = bucket_key(&row.date, bucket);
        let cad = to_report(conn, row.amount, &row.currency, &row.date)?;
        *map.entry(key).or_default() += cad.unwrap_or(row.amount);
    }

    Ok(map
        .into_iter()
        .map(|(bucket, amount_report_minor)| BucketSpend {
            bucket,
            amount_report_minor,
        })
        .collect())
}

fn bucket_key(date: &str, bucket: Bucket) -> String {
    match bucket {
        Bucket::Day => date[..10.min(date.len())].to_string(),
        Bucket::Month => date[..7.min(date.len())].to_string(),
        Bucket::Week => {
            /* ISO week, the year is the ISO year so late December stays in order */
            match NaiveDate::parse_from_str(date, "%Y-%m-%d") {
                Ok(d) => format!("{}-W{:02}", d.iso_week().year(), d.iso_week().week()),
                Err(_) => date.to_string(),
            }
        }
    }
}

// ── top_merchants ─────────────────────────────────────────────────────────────

pub fn top_merchants(conn: &Connection, range: &DateRange, n: usize) -> Result<Vec<MerchantSpend>> {
    /* Group by merchant key, Wise descriptions embed the amount so raw text never repeats */
    let mut stmt = conn.prepare(
        "SELECT MAX(COALESCE(t.merchant, t.description_raw)), COUNT(*) AS cnt,
                SUM(t.amount_minor) AS total, t.currency
         FROM transactions t
         WHERE t.posted_date BETWEEN ?1 AND ?2
           AND (t.amount_minor < 0 OR t.refund_of_id IS NOT NULL)
           AND t.transfer_group_id IS NULL
         GROUP BY COALESCE(NULLIF(t.merchant_key, ''), t.description_raw), t.currency
         ORDER BY SUM(t.amount_minor) ASC",
    )?;

    struct Row {
        desc: String,
        count: i64,
        total: i64,
        currency: String,
    }

    let rows: Vec<Row> = stmt
        .query_map(rusqlite::params![range.start, range.end], |r| {
            Ok(Row {
                desc: r.get(0)?,
                count: r.get(1)?,
                total: r.get(2)?,
                currency: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    // Group by description (descriptions may repeat across currencies).
    let mut map: std::collections::HashMap<String, (i64, i64)> = std::collections::HashMap::new(); // desc → (report_total, visit_count)

    for row in &rows {
        // For merchant grouping use first transaction date as proxy for FX.
        let cad = to_report_approx(conn, row.total, &row.currency, &range.end)?;
        let entry = map.entry(row.desc.clone()).or_default();
        entry.0 += cad;
        entry.1 += row.count;
    }

    let mut results: Vec<MerchantSpend> = map
        .into_iter()
        .map(|(desc, (amt, cnt))| MerchantSpend {
            description: desc,
            amount_report_minor: amt,
            visit_count: cnt,
        })
        .collect();

    results.sort_by_key(|r| r.amount_report_minor);
    results.truncate(n);
    Ok(results)
}

// ── net_worth ─────────────────────────────────────────────────────────────────

/// Net worth in the reporting currency at the end of `as_of`, each account anchored to its nearest known balance
pub fn net_worth(conn: &Connection, as_of: &str) -> Result<NetWorth> {
    net_worth_from(conn, &balances::load_ledgers(conn)?, as_of)
}

/// Net worth from preloaded ledgers, so a series loads the DB once
fn net_worth_from(conn: &Connection, ledgers: &[AccountLedger], as_of: &str) -> Result<NetWorth> {
    let mut accounts = Vec::new();
    let (mut assets_report, mut liabilities_report) = (0i64, 0i64);
    let mut unconverted: Vec<String> = Vec::new();

    for l in ledgers {
        let at = l.balance_at(as_of);
        if at.coverage == Coverage::NotOpen {
            continue;
        }
        let (balance_report, fx_missing) =
            match to_report(conn, at.balance_minor, &l.currency, as_of)? {
                Some(v) => (v, false),
                None => {
                    if !unconverted.contains(&l.currency) {
                        unconverted.push(l.currency.clone());
                    }
                    (at.balance_minor, true)
                }
            };
        if balance_report >= 0 {
            assets_report += balance_report;
        } else {
            liabilities_report += balance_report;
        }
        accounts.push(AccountBalance {
            name: l.name.clone(),
            kind: l.kind.clone(),
            currency: l.currency.clone(),
            balance_native: at.balance_minor,
            balance_report,
            fx_missing,
            coverage: at.coverage,
            coverage_start: l.coverage_start().map(str::to_owned),
        });
    }

    Ok(NetWorth {
        partial: accounts
            .iter()
            .any(|a| a.coverage == Coverage::Extrapolated),
        accounts,
        assets_report,
        liabilities_report,
        net_worth_report: assets_report + liabilities_report,
        as_of: as_of.to_string(),
        unconverted_currencies: unconverted,
    })
}

/// Net worth at the end of every bucket from `start` to `end`, computed from the ledger.
/// History corrects itself whenever older data or balances are added.
pub fn net_worth_series(
    conn: &Connection,
    start: &str,
    end: &str,
    bucket: Bucket,
) -> Result<Vec<NetWorthPoint>> {
    let ledgers = balances::load_ledgers(conn)?;
    series_dates(start, end, bucket)
        .into_iter()
        .map(|d| {
            let nw = net_worth_from(conn, &ledgers, &d)?;
            Ok(NetWorthPoint {
                snapshot_date: d,
                assets_report_minor: nw.assets_report,
                liabilities_report_minor: nw.liabilities_report,
                net_worth_report_minor: nw.net_worth_report,
                partial: nw.partial,
            })
        })
        .collect()
}

/// Bucket end dates in `[start, end]`, always ending on `end`
fn series_dates(start: &str, end: &str, bucket: Bucket) -> Vec<String> {
    let p = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    let (Some(s), Some(e)) = (p(start), p(end)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut d = e;
    while d >= s {
        out.push(d);
        d = match bucket {
            Bucket::Day => d - chrono::Duration::days(1),
            Bucket::Week => d - chrono::Duration::days(7),
            /* Last day of the previous month */
            Bucket::Month => d.with_day(1).unwrap_or(d) - chrono::Duration::days(1),
        };
    }
    out.reverse();
    out.into_iter()
        .map(|d| d.format("%Y-%m-%d").to_string())
        .collect()
}

// ── FX helpers ────────────────────────────────────────────────────────────────

fn to_report(conn: &Connection, amount: i64, currency: &str, date: &str) -> Result<Option<i64>> {
    crate::fx::to_report_minor(conn, amount, currency, date)
}

fn to_report_approx(conn: &Connection, amount: i64, currency: &str, date: &str) -> Result<i64> {
    Ok(to_report(conn, amount, currency, date)?.unwrap_or(amount))
}

// ── net_worth_points ──────────────────────────────────────────────────────────

#[derive(Serialize)]
pub struct NetWorthPoint {
    pub snapshot_date: String,
    pub assets_report_minor: i64,
    pub liabilities_report_minor: i64,
    pub net_worth_report_minor: i64,
    /// True when any account is extrapolated at this date
    pub partial: bool,
}

/// Persist today's net worth as an audit trail (upsert, idempotent). The table is in CAD, so
/// nothing is written while reports use another currency
pub fn take_net_worth_snapshot(conn: &Connection, as_of: &str) -> Result<()> {
    if crate::settings::reporting_currency(conn)? != crate::Currency::CAD {
        return Ok(());
    }
    let nw = net_worth(conn, as_of)?;
    conn.execute(
        "INSERT OR REPLACE INTO net_worth_snapshots
         (snapshot_date, assets_cad_minor, liabilities_cad_minor, net_worth_cad_minor)
         VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![
            as_of,
            nw.assets_report,
            nw.liabilities_report,
            nw.net_worth_report
        ],
    )?;
    Ok(())
}

// ── income_trend ──────────────────────────────────────────────────────────────

#[derive(Serialize)]
pub struct MonthlyIncome {
    pub month: String,
    pub amount_report_minor: i64,
    pub tx_count: i64,
}

/// Monthly income (positive transactions, transfers excluded) in the reporting currency.
pub fn income_trend(conn: &Connection, start: &str, end: &str) -> Result<Vec<MonthlyIncome>> {
    let mut stmt = conn.prepare(
        "SELECT t.posted_date, t.amount_minor, t.currency,
                strftime('%Y-%m', t.posted_date) AS month
         FROM transactions t
         LEFT JOIN categories c ON c.id = t.category_id
         WHERE t.posted_date BETWEEN ?1 AND ?2
           AND t.amount_minor > 0
           AND t.refund_of_id IS NULL
           AND t.transfer_group_id IS NULL
           AND (c.kind IS NULL OR c.kind != 'transfer')
         ORDER BY month, t.posted_date",
    )?;

    struct Row {
        date: String,
        amount: i64,
        currency: String,
        month: String,
    }

    let rows: Vec<Row> = stmt
        .query_map(rusqlite::params![start, end], |r| {
            Ok(Row {
                date: r.get(0)?,
                amount: r.get(1)?,
                currency: r.get(2)?,
                month: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut map: std::collections::BTreeMap<String, (i64, i64)> = std::collections::BTreeMap::new();
    for row in &rows {
        let cad = to_report(conn, row.amount, &row.currency, &row.date)?.unwrap_or(row.amount);
        let entry = map.entry(row.month.clone()).or_default();
        entry.0 += cad;
        entry.1 += 1;
    }

    Ok(map
        .into_iter()
        .map(|(month, (amount, count))| MonthlyIncome {
            month,
            amount_report_minor: amount,
            tx_count: count,
        })
        .collect())
}

// ── Category & transaction editing ────────────────────────────────────────────

#[derive(Serialize)]
pub struct CategoryItem {
    pub id: i64,
    pub name: String,
    pub kind: String,
}

pub fn list_categories(conn: &Connection) -> Result<Vec<CategoryItem>> {
    let mut stmt = conn.prepare("SELECT id, name, kind FROM categories ORDER BY kind, name")?;
    let rows = stmt
        .query_map([], |r| {
            Ok(CategoryItem {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Save a hand label (or clear it with `None`) and re-run the categorize pass,
/// so the same merchant's other rows pick it up right away
pub fn set_transaction_category(
    conn: &Connection,
    txn_id: i64,
    category_name: Option<&str>,
) -> Result<crate::classify::RunStats> {
    crate::classify::set_override(conn, txn_id, category_name)?;
    crate::classify::run(conn)
}
