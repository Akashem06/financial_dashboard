mod alerts_cmd;
mod analyze_cmd;
mod setup_cmd;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use fin_core::classify;
use fin_core::{secrets, settings, Money};
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(name = "fin", about = "Personal finance ledger")]
struct Cli {
    #[arg(long, env = "FIN_DB", default_value = "data/fin.db", global = true)]
    db: PathBuf,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Initialize a new ledger (creates DB, applies migrations)
    Init,

    /// Manage accounts
    Accounts {
        #[command(subcommand)]
        action: AccountsCmd,
    },

    /// Import a file into the ledger
    Import {
        path: PathBuf,
        /// Account name (must already exist — use `fin accounts add` first)
        #[arg(long)]
        account: String,
        /// Force a specific connector ID instead of auto-detecting
        #[arg(long)]
        connector: Option<String>,
    },

    /// Wipe derived tables and replay all raw imports
    Rebuild,

    /// Store a reported balance snapshot and show the diff vs computed
    Reconcile {
        account: String,
        #[arg(long)]
        balance: String,
        #[arg(long)]
        date: String,
    },

    /// Manage categorization rules
    Rules {
        #[command(subcommand)]
        action: RulesCmd,
    },

    /// Run the categorize pass; optionally review what is left, grouped by merchant
    Categorize {
        #[command(flatten)]
        opts: CategorizeOpts,
    },

    /// Show or edit how connector categories (Wise MCC, Plaid PFC) map to fin categories
    Srcmap {
        #[command(subcommand)]
        action: Option<SrcmapCmd>,
    },

    /// Detect and mark transfer pairs across accounts
    Transfers,

    /// Generate and display reports
    Report {
        #[command(subcommand)]
        kind: ReportKind,
    },

    /// Generate a synthetic demo database
    Demo {
        #[arg(long, default_value = "18")]
        months: u32,
        /// Overwrite existing DB without prompting
        #[arg(long)]
        force: bool,
    },

    /// Sync transactions from Wise (requires WISE_API_TOKEN env var)
    WiseSync {
        /// Fetch statements starting from this date (YYYY-MM-DD); defaults to 1 year ago
        #[arg(long)]
        since: Option<String>,
    },

    /// Run the alert checks, store new alerts and push them to your channels
    Check {
        /// Print what would be raised, store and send nothing
        #[arg(long)]
        dry_run: bool,
        /// Sync Wise and Plaid first (for the scheduled task)
        #[arg(long)]
        sync: bool,
        /// Store new alerts but do not push them
        #[arg(long)]
        no_send: bool,
    },

    /// Subscriptions, cash flow, forecast, cost of living and FX cost
    Analyze {
        /// Look at the ledger as of this date (YYYY-MM-DD), defaults to today
        #[arg(long, global = true)]
        as_of: Option<chrono::NaiveDate>,
        #[command(subcommand)]
        action: analyze_cmd::AnalyzeCmd,
    },

    /// Add, rename, nest and merge categories
    Category {
        #[command(subcommand)]
        action: setup_cmd::CategoryCmd,
    },

    /// Standing monthly budgets
    Budget {
        #[command(subcommand)]
        action: setup_cmd::BudgetCmd,
    },

    /// Named periods for comparing the cost of living
    Period {
        #[command(subcommand)]
        action: setup_cmd::PeriodCmd,
    },

    /// Teach fin a bank's CSV layout
    Csv {
        #[command(subcommand)]
        action: setup_cmd::CsvCmd,
    },

    /// Copy the whole ledger, to data/backups by default
    Backup { to: Option<PathBuf> },

    /// Write every transaction to a CSV, in data/backups by default
    Export { to: Option<PathBuf> },

    /// API tokens in Windows Credential Manager
    Secrets {
        #[command(subcommand)]
        action: SecretsCmd,
    },

    /// Show or set the currency reports are in, e.g. `fin currency EUR`
    Currency { code: Option<String> },

    /// Alert inbox, checks, thresholds and push channels
    Alerts {
        #[command(subcommand)]
        action: alerts_cmd::AlertsCmd,
    },

    /// Plaid bank account management (requires PLAID_CLIENT_ID, PLAID_SECRET, PLAID_ENV)
    Plaid {
        #[command(subcommand)]
        action: PlaidCmd,
    },

    /// Set a manual balance snapshot for an account (brokerage, debt, etc.)
    Balance {
        account: String,
        /// Amount in decimal (prefix with 'n' for negative, e.g. n10000.00, or just -10000.00 after --)
        #[arg(long, allow_hyphen_values = true)]
        amount: String,
        #[arg(long)]
        date: String,
    },

    /// Fetch daily FX rates from Bank of Canada and cache in the ledger
    FxFetch {
        /// Start date (YYYY-MM-DD); defaults to 1 year ago
        #[arg(long)]
        since: Option<String>,
        /// End date (YYYY-MM-DD); defaults to today
        #[arg(long)]
        until: Option<String>,
    },
}

#[derive(Subcommand)]
enum AccountsCmd {
    /// Add a new account
    Add {
        name: String,
        #[arg(long)]
        institution: String,
        #[arg(long, value_parser = valid_account_kind)]
        kind: String,
        #[arg(long, default_value = "CAD")]
        currency: String,
    },
    /// List all accounts with transaction stats
    List,
    /// Set account details used by net worth (open date, loan interest)
    Set {
        name: String,
        /// Date the account was opened (YYYY-MM-DD), it counts as nothing before this
        #[arg(long)]
        opened_on: Option<String>,
        /// Yearly simple interest in percent, e.g. 6.95, use 0 to clear
        #[arg(long)]
        interest_rate: Option<String>,
    },
}

#[derive(clap::Args)]
struct CategorizeOpts {
    /// Review uncategorized transactions one merchant at a time
    #[arg(long, short)]
    interactive: bool,
    /// Leave-one-out accuracy over your hand labels
    #[arg(long)]
    eval: bool,
    /// Set the model auto-apply threshold, in (0, 1]
    #[arg(long)]
    threshold: Option<f64>,
    /// List merchants you labeled more than one way
    #[arg(long)]
    conflicts: bool,
}

#[derive(Subcommand)]
enum SrcmapCmd {
    /// List every source key with its row count and mapping
    List,
    /// Map a source key to a category, omit the category to restore the default
    Set {
        /// Connector id (wise, plaid, cibc_us_checking)
        source: String,
        /// Source category text, or type:<TYPE>
        key: String,
        /// fin category name
        category: Option<String>,
    },
}

#[derive(Subcommand)]
enum RulesCmd {
    /// Add a new categorization rule
    Add {
        #[arg(long, default_value = "description")]
        field: String,
        #[arg(long, value_parser = valid_match_type)]
        r#match: String,
        #[arg(long)]
        pattern: String,
        #[arg(long)]
        category: String,
        #[arg(long, default_value = "10")]
        priority: i64,
    },
    /// List all rules
    List,
    /// Test a description against all rules and show which category matches
    Test { description: String },
    /// Load the built-in default ruleset (safe to re-run; uses INSERT OR IGNORE)
    Seed,
}

#[derive(Subcommand)]
enum ReportKind {
    /// Spending by category
    Spending {
        /// Month (YYYY-MM); defaults to current month
        #[arg(long)]
        month: Option<String>,
        /// Full year (YYYY) instead of a single month
        #[arg(long)]
        year: Option<String>,
    },
    /// Net worth across all accounts, in the reporting currency
    Networth {
        /// As-of date (YYYY-MM-DD); defaults to today
        #[arg(long)]
        date: Option<String>,
    },
    /// Top merchants by spend
    Merchants {
        #[arg(long)]
        month: Option<String>,
        #[arg(long)]
        year: Option<String>,
        /// Number of merchants to show (default 15)
        #[arg(long, default_value = "15")]
        top: usize,
    },
    /// Spending per week or day
    Buckets {
        #[arg(long)]
        month: Option<String>,
        #[arg(long)]
        year: Option<String>,
        /// Granularity: day, week, month (default week)
        #[arg(long, default_value = "week")]
        by: String,
        /// Show only the N worst buckets
        #[arg(long)]
        top: Option<usize>,
    },
    /// Net worth over time, computed from the ledger (~ marks extrapolated points)
    History {
        /// Start date (YYYY-MM-DD), defaults to one year ago
        #[arg(long)]
        from: Option<String>,
        /// End date (YYYY-MM-DD), defaults to today
        #[arg(long)]
        to: Option<String>,
        /// Granularity: day, week, month (default month)
        #[arg(long, default_value = "month")]
        by: String,
    },
    /// Known balances the transactions do not add up to (missing or duplicate rows)
    Gaps,
}

#[derive(Subcommand)]
enum SecretsCmd {
    /// Which tokens are set and where
    List,
    /// Save a token, read from stdin
    Set { name: String },
    /// Remove a token
    Remove { name: String },
    /// Copy tokens from .env into the credential store
    ImportEnv,
}

#[derive(Subcommand)]
enum PlaidCmd {
    /// Link a new bank account via browser OAuth
    Link,
    /// Sync transactions for all linked Plaid accounts
    Sync,
    /// List all linked Plaid items
    List,
    /// Revoke a linked item at Plaid and forget it, keeping its accounts and transactions
    Unlink {
        /// Plaid item id or institution name (see `fin plaid list`)
        item: String,
    },
}

fn valid_account_kind(s: &str) -> std::result::Result<String, String> {
    match s {
        "chequing" | "savings" | "credit_card" | "investment" | "loan" | "cash" => Ok(s.to_owned()),
        _ => {
            Err("must be one of: chequing, savings, credit_card, investment, loan, cash".to_owned())
        }
    }
}

fn valid_match_type(s: &str) -> std::result::Result<String, String> {
    match s {
        "contains" | "exact" | "regex" => Ok(s.to_owned()),
        _ => Err("must be one of: contains, exact, regex".to_owned()),
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Init => cmd_init(&cli.db),
        Command::Accounts { action } => cmd_accounts(&cli.db, action),
        Command::Import {
            path,
            account,
            connector,
        } => cmd_import(&cli.db, &path, &account, connector.as_deref()),
        Command::Rebuild => cmd_rebuild(&cli.db),
        Command::Reconcile {
            account,
            balance,
            date,
        } => cmd_reconcile(&cli.db, &account, &balance, &date),
        Command::Rules { action } => cmd_rules(&cli.db, action),
        Command::Categorize { opts } => cmd_categorize(&cli.db, opts),
        Command::Srcmap { action } => cmd_srcmap(&cli.db, action),
        Command::Transfers => cmd_transfers(&cli.db),
        Command::Report { kind } => cmd_report(&cli.db, kind),
        Command::Demo { months, force } => cmd_demo(&cli.db, months, force),
        Command::WiseSync { since } => cmd_wise_sync(&cli.db, since.as_deref()),
        Command::Plaid { action } => cmd_plaid(&cli.db, action),
        Command::Check {
            dry_run,
            sync,
            no_send,
        } => cmd_check(&cli.db, dry_run, sync, no_send),
        Command::Analyze { as_of, action } => {
            let conn = open_db(&cli.db)?;
            let rc = settings::reporting_currency(&conn)?;
            let day = as_of.unwrap_or_else(|| chrono::Local::now().date_naive());
            analyze_cmd::run(&conn, rc, day, action)
        }
        Command::Category { action } => setup_cmd::category(&open_db(&cli.db)?, action),
        Command::Budget { action } => {
            let conn = open_db(&cli.db)?;
            let rc = settings::reporting_currency(&conn)?;
            setup_cmd::budget(&conn, rc, action)
        }
        Command::Period { action } => setup_cmd::period(&open_db(&cli.db)?, action),
        Command::Csv { action } => setup_cmd::csv(&open_db(&cli.db)?, action),
        Command::Backup { to } => setup_cmd::save_copy(&open_db(&cli.db)?, &cli.db, to, false),
        Command::Export { to } => setup_cmd::save_copy(&open_db(&cli.db)?, &cli.db, to, true),
        Command::Secrets { action } => cmd_secrets(&cli.db, action),
        Command::Currency { code } => cmd_currency(&cli.db, code.as_deref()),
        Command::Alerts { action } => alerts_cmd::cmd_alerts(&open_db(&cli.db)?, action),
        Command::Balance {
            account,
            amount,
            date,
        } => cmd_balance(&cli.db, &account, &amount, &date),
        Command::FxFetch { since, until } => {
            cmd_fx_fetch(&cli.db, since.as_deref(), until.as_deref())
        }
    }
}

/// Open the ledger and apply pending migrations
fn open_db(db_path: &Path) -> Result<rusqlite::Connection> {
    let conn = fin_core::db::open(db_path)?;
    fin_core::db::migrate(&conn)?;
    Ok(conn)
}

fn cmd_init(db_path: &Path) -> Result<()> {
    if let Some(parent) = db_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let conn = open_db(db_path)?;
    fin_core::db::migrate(&conn)?;
    println!("Initialized ledger at {}", db_path.display());
    Ok(())
}

fn cmd_accounts(db_path: &Path, action: AccountsCmd) -> Result<()> {
    let conn = open_db(db_path)?;
    match action {
        AccountsCmd::Add {
            name,
            institution,
            kind,
            currency,
        } => {
            conn.execute(
                "INSERT INTO accounts(name, institution, kind, currency) VALUES (?1,?2,?3,?4)",
                rusqlite::params![name, institution, kind, currency],
            )
            .with_context(|| format!("account name {name:?} may already exist"))?;
            println!("Added account: {name}");
        }
        AccountsCmd::Set {
            name,
            opened_on,
            interest_rate,
        } => {
            let id: i64 = conn
                .query_row("SELECT id FROM accounts WHERE name = ?1", [&name], |r| {
                    r.get(0)
                })
                .with_context(|| format!("account {name:?} not found"))?;
            if let Some(d) = opened_on {
                chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d")
                    .with_context(|| format!("bad date {d:?}, use YYYY-MM-DD"))?;
                conn.execute(
                    "UPDATE accounts SET opened_on = ?1 WHERE id = ?2",
                    rusqlite::params![d, id],
                )?;
                println!("{name}: opened on {d}");
            }
            if let Some(r) = interest_rate {
                let bps = parse_bps(&r)?;
                conn.execute(
                    "UPDATE accounts SET interest_rate_bps = ?1 WHERE id = ?2",
                    rusqlite::params![(bps > 0).then_some(bps), id],
                )?;
                println!("{name}: interest {r}% ({bps} bps)");
            }
        }
        AccountsCmd::List => {
            let mut stmt = conn.prepare(
                "SELECT a.name, a.kind, a.currency,
                        COUNT(t.id)          AS tx_count,
                        MAX(t.posted_date)   AS last_date,
                        SUM(t.amount_minor)  AS balance_minor
                 FROM accounts a
                 LEFT JOIN transactions t ON t.account_id = a.id
                 WHERE a.archived = 0
                 GROUP BY a.id
                 ORDER BY a.name",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                ))
            })?;
            println!(
                "{:<30} {:<14} {:<5} {:>8}  {:>12}  Last date",
                "Name", "Kind", "Curr", "Txns", "Balance"
            );
            println!("{}", "-".repeat(85));
            for row in rows {
                let (name, kind, currency, count, last, balance) = row?;
                let bal_str = match balance {
                    Some(b) => format!(
                        "{}",
                        Money::new(b, currency.parse().unwrap_or(fin_core::Currency::CAD))
                    ),
                    None => "-".to_owned(),
                };
                println!(
                    "{:<30} {:<14} {:<5} {:>8}  {:>12}  {}",
                    name,
                    kind,
                    currency,
                    count,
                    bal_str,
                    last.unwrap_or_else(|| "-".to_owned())
                );
            }
        }
    }
    Ok(())
}

fn cmd_import(
    db_path: &Path,
    path: &Path,
    account_name: &str,
    connector_id: Option<&str>,
) -> Result<()> {
    let conn = open_db(db_path)?;
    let account_id: i64 = conn
        .query_row(
            "SELECT id FROM accounts WHERE name = ?1 AND archived = 0",
            [account_name],
            |r| r.get(0),
        )
        .with_context(|| {
            format!("account {account_name:?} not found — create it with `fin accounts add`")
        })?;

    setup_cmd::import(&conn, path, account_id, connector_id)
}

fn cmd_rebuild(db_path: &Path) -> Result<()> {
    let conn = open_db(db_path)?;
    print!("Rebuilding… ");
    let result = importers::rebuild(&conn)?;
    println!("done. {} transactions.", result.inserted);
    if result.labels_moved > 0 {
        println!(
            "Moved {} hand label(s) onto their replacement rows.",
            result.labels_moved
        );
    }
    print_run_stats(&classify::run(&conn)?);
    Ok(())
}

fn cmd_reconcile(db_path: &Path, account_name: &str, balance_str: &str, date: &str) -> Result<()> {
    let conn = open_db(db_path)?;
    let (account_id, currency_str): (i64, String) = conn
        .query_row(
            "SELECT id, currency FROM accounts WHERE name = ?1 AND archived = 0",
            [account_name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .with_context(|| format!("account {account_name:?} not found"))?;

    let currency: fin_core::Currency = currency_str
        .parse()
        .map_err(|_| anyhow::anyhow!("unknown currency {currency_str}"))?;
    let reported = Money::from_decimal_str(balance_str, currency)
        .map_err(|e| anyhow::anyhow!("invalid balance: {e}"))?;

    /* Computed from every other known balance, before this one is stored */
    let computed_minor = fin_core::balances::load_ledger(&conn, account_id)?
        .map(|l| l.balance_at(date).balance_minor)
        .unwrap_or(0);
    let computed = Money::new(computed_minor, currency);
    let diff = reported
        .checked_sub(computed)
        .map_err(|e| anyhow::anyhow!("{e}"))?;

    conn.execute(
        "INSERT OR REPLACE INTO balance_snapshots(account_id, date, balance_minor, source)
         VALUES (?1, ?2, ?3, 'reported')",
        rusqlite::params![account_id, date, reported.amount_minor],
    )?;

    println!("Account:  {account_name}");
    println!("Date:     {date}");
    println!("Reported: {reported}");
    println!("Computed: {computed}");
    println!("Diff:     {diff}");
    if diff.amount_minor == 0 {
        println!("Balanced");
    } else {
        println!("Off by {diff}");
    }
    Ok(())
}

fn cmd_rules(db_path: &Path, action: RulesCmd) -> Result<()> {
    let conn = open_db(db_path)?;
    match action {
        RulesCmd::Add {
            field,
            r#match,
            pattern,
            category,
            priority,
        } => {
            let cat_id: i64 = conn
                .query_row(
                    "SELECT id FROM categories WHERE name=?1",
                    [&category],
                    |r| r.get(0),
                )
                .with_context(|| format!("category {category:?} not found"))?;
            conn.execute(
                "INSERT INTO rules(priority,field,match_type,pattern,category_id) VALUES (?1,?2,?3,?4,?5)",
                rusqlite::params![priority, field, r#match, pattern, cat_id],
            )?;
            println!("Added rule: [{match}] {pattern:?} → {category} (priority {priority})", match = r#match);
        }
        RulesCmd::List => {
            let mut stmt = conn.prepare(
                "SELECT r.id, r.priority, r.field, r.match_type, r.pattern, c.name, r.enabled
                 FROM rules r JOIN categories c ON c.id = r.category_id
                 ORDER BY r.priority DESC, r.id",
            )?;
            println!(
                "{:>4} {:>8}  {:<12} {:<8} {:<30} {:<18} On",
                "ID", "Priority", "Field", "Match", "Pattern", "Category"
            );
            println!("{}", "-".repeat(90));
            for row in stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, i64>(6)?,
                ))
            })? {
                let (id, pri, field, match_type, pattern, cat, enabled) = row?;
                println!(
                    "{:>4} {:>8}  {:<12} {:<8} {:<30} {:<18} {}",
                    id,
                    pri,
                    field,
                    match_type,
                    pattern,
                    cat,
                    if enabled == 1 { "yes" } else { "no" }
                );
            }
        }
        RulesCmd::Test { description } => {
            match fin_core::categorize::test_rules(&conn, &description)? {
                Some((pattern, cat)) => println!("Matched rule {pattern:?} → {cat}"),
                None => println!("No rule matched"),
            }
        }
        RulesCmd::Seed => {
            let n = fin_core::categorize::seed_default_rules(&conn)?;
            println!("Seeded {n} new rules.");
            print_run_stats(&classify::run(&conn)?);
        }
    }
    Ok(())
}

fn cmd_categorize(db_path: &Path, opts: CategorizeOpts) -> Result<()> {
    let conn = open_db(db_path)?;
    if let Some(t) = opts.threshold {
        classify::set_auto_threshold(&conn, t)?;
        println!("Auto-apply threshold set to {t:.2}");
    }
    if opts.eval {
        return print_eval(&conn);
    }
    if opts.conflicts {
        return print_conflicts(&conn);
    }
    let stats = classify::run(&conn)?;
    print_run_stats(&stats);
    if opts.interactive {
        review_interactive(&conn)?;
    }
    Ok(())
}

/// Summary of one categorize pass
fn print_run_stats(s: &classify::RunStats) {
    println!(
        "Hand labels {}  Rules {}  Merchant memory {}  Source category {}  Model {}",
        s.overrides, s.rules, s.memory, s.source_map, s.learned
    );
    println!(
        "Transfers +{}  Refunds {}  Needs review {} ({} with a suggestion)",
        s.transfers, s.refunds, s.uncategorized, s.suggested
    );
    if s.uncategorized > 0 {
        println!("Run `fin categorize -i` to review by merchant.");
    }
}

/// Leave-one-out table over hand labels
fn print_eval(conn: &rusqlite::Connection) -> Result<()> {
    let r = classify::evaluate(conn)?;
    println!("Leave-one-out over {} hand labels\n", r.total);
    println!(
        "  {:<12} {:>9} {:>8} {:>9}",
        "stage", "predicted", "correct", "accuracy"
    );
    let mut predicted = 0;
    for st in &r.stages {
        predicted += st.predicted;
        let acc = if st.predicted == 0 {
            0.0
        } else {
            st.correct as f64 / st.predicted as f64
        };
        println!(
            "  {:<12} {:>9} {:>8} {:>8.1}%",
            st.stage,
            st.predicted,
            st.correct,
            acc * 100.0
        );
    }
    println!("  {:<12} {:>9}", "no guess", r.total - predicted);
    println!(
        "\n  {:<9} {:>9} {:>10}",
        "threshold", "coverage", "precision"
    );
    for t in &r.thresholds {
        println!(
            "  {:<9.2} {:>8.1}% {:>9.1}%",
            t.threshold,
            t.coverage * 100.0,
            t.precision * 100.0
        );
    }
    println!(
        "\nCurrent threshold {:.2}. Change it with `fin categorize --threshold <t>`.",
        classify::auto_threshold(conn)?
    );
    Ok(())
}

/// Merchants with disagreeing hand labels
fn print_conflicts(conn: &rusqlite::Connection) -> Result<()> {
    let list = classify::inconsistent_merchants(conn)?;
    if list.is_empty() {
        println!("No conflicting hand labels.");
        return Ok(());
    }
    println!("Merchants you labeled more than one way (memory skips these until one wins):\n");
    for m in list {
        let labels: Vec<String> = m.labels.iter().map(|(c, n)| format!("{c} x{n}")).collect();
        println!(
            "  {:<32} {}",
            truncate(&m.merchant_key, 32),
            labels.join(", ")
        );
    }
    Ok(())
}

/// Walk the review queue one merchant group at a time
fn review_interactive(conn: &rusqlite::Connection) -> Result<()> {
    use std::io::Write;
    let cats: Vec<(i64, String)> = conn
        .prepare("SELECT id, name FROM categories ORDER BY name")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut skipped: std::collections::HashSet<String> = std::collections::HashSet::new();

    loop {
        let queue = classify::review_queue(conn)?;
        let rows_left: i64 = queue.iter().map(|g| g.tx_count).sum();
        let Some(g) = queue.iter().find(|g| !skipped.contains(&g.merchant_key)) else {
            println!("Review queue is empty.");
            return Ok(());
        };

        println!("\n{} merchants, {} rows left", queue.len(), rows_left);
        println!(
            "  {}  ({} rows, {} to {}, {})",
            if g.merchant_key.is_empty() {
                "(no merchant)"
            } else {
                &g.merchant_key
            },
            g.tx_count,
            g.first_date,
            g.last_date,
            g.accounts
        );
        println!("  e.g. {}", g.sample_description);
        if let Some(src) = &g.source_category {
            println!("  Source category  {src}");
        }
        if let (Some(c), Some(conf)) = (&g.suggested_category, g.confidence) {
            println!("  Suggestion       {c} ({:.0}%)", conf * 100.0);
        }
        println!();
        for (i, (_, name)) in cats.iter().enumerate() {
            print!("  {:>2}) {:<18}", i + 1, name);
            if (i + 1) % 3 == 0 {
                println!();
            }
        }
        println!("\n\n  Enter) accept suggestion   number) pick   s) skip   q) quit");
        print!("> ");
        std::io::stdout().flush()?;

        let mut input = String::new();
        std::io::stdin().read_line(&mut input)?;
        let choice = match input.trim() {
            "q" | "Q" => return Ok(()),
            "s" | "S" => {
                skipped.insert(g.merchant_key.clone());
                continue;
            }
            "" => match &g.suggested_category {
                Some(c) => c.clone(),
                None => {
                    println!("  No suggestion, pick a number.");
                    continue;
                }
            },
            other => match other
                .parse::<usize>()
                .ok()
                .and_then(|i| cats.get(i.wrapping_sub(1)))
            {
                Some((_, name)) => name.clone(),
                None => {
                    println!("  Unknown input, enter a number, s, q or Enter.");
                    continue;
                }
            },
        };
        let n = classify::label_merchant(conn, &g.merchant_key, &choice)?;
        println!("  {n} row(s) labeled {choice}");
    }
}

fn cmd_srcmap(db_path: &Path, action: Option<SrcmapCmd>) -> Result<()> {
    let conn = open_db(db_path)?;
    match action.unwrap_or(SrcmapCmd::List) {
        SrcmapCmd::List => {
            println!("  {:<20} {:<36} {:>6}  category", "source", "key", "rows");
            for u in fin_core::source_map::usage(&conn)? {
                println!(
                    "  {:<20} {:<36} {:>6}  {}{}",
                    u.source,
                    truncate(&u.key, 36),
                    u.tx_count,
                    u.category.as_deref().unwrap_or("-"),
                    if u.is_user_edit { " (edited)" } else { "" }
                );
            }
        }
        SrcmapCmd::Set {
            source,
            key,
            category,
        } => {
            fin_core::source_map::set(&conn, &source, &key, category.as_deref())?;
            let stats = classify::run(&conn)?;
            print_run_stats(&stats);
        }
    }
    Ok(())
}

fn cmd_transfers(db_path: &Path) -> Result<()> {
    let conn = open_db(db_path)?;
    let n = fin_core::transfers::detect_transfers(&conn)?;
    println!("Detected {n} transfer transactions ({} pairs).", n / 2);
    Ok(())
}

fn cmd_report(db_path: &Path, kind: ReportKind) -> Result<()> {
    let conn = open_db(db_path)?;
    let rc = settings::reporting_currency(&conn)?;
    let rep = |minor: i64| native(minor, rc.code());
    match kind {
        ReportKind::Spending { month, year } => {
            let range = build_range(month.as_deref(), year.as_deref())?;
            let label = range_label(&range);
            let rows = fin_core::query::spending_by_category(&conn, &range)?;

            if rows.is_empty() {
                println!("No spending data for {label}.");
                return Ok(());
            }

            println!("Spending — {label}  (all amounts in {rc})");
            println!("{:<28} {:>10}  {:>5}", "Category", "Amount", "Txns");
            println!("{}", "-".repeat(52));
            let mut total = 0i64;
            for r in &rows {
                let flag = if r.has_missing_fx { "*" } else { "" };
                println!(
                    "{:<28} {:>10}  {:>5}  {}",
                    r.category,
                    rep(r.amount_report_minor),
                    r.tx_count,
                    flag
                );
                total += r.amount_report_minor;
            }
            println!("{}", "-".repeat(52));
            println!("{:<28} {:>10}", "Total", rep(total));
        }

        ReportKind::Networth { date } => {
            let as_of = date.unwrap_or_else(|| chrono::Local::now().format("%Y-%m-%d").to_string());
            let nw = fin_core::query::net_worth(&conn, &as_of)?;

            if !nw.unconverted_currencies.is_empty() {
                println!(
                    "Note: no FX rates for {}. Run `fin fx-fetch` for accurate totals.\n",
                    nw.unconverted_currencies.join(", ")
                );
            }

            println!("Net worth as of {}  (all amounts in {rc})", nw.as_of);
            println!("{}", "-".repeat(72));
            println!(
                "{:<30} {:<12} {:>12}  {:>14}",
                "Account",
                "Currency",
                "Native",
                rc.code()
            );
            println!("{}", "-".repeat(72));

            println!("ASSETS");
            for a in nw.accounts.iter().filter(|a| a.balance_report >= 0) {
                let fx_note = account_note(a);
                println!(
                    "  {:<28} {:<12} {:>12}  {:>14}{}",
                    a.name,
                    a.currency,
                    native(a.balance_native, &a.currency),
                    rep(a.balance_report),
                    fx_note
                );
            }
            println!("{:<44} {:>14}", "", rep(nw.assets_report));

            println!("LIABILITIES");
            for a in nw.accounts.iter().filter(|a| a.balance_report < 0) {
                let fx_note = account_note(a);
                println!(
                    "  {:<28} {:<12} {:>12}  {:>14}{}",
                    a.name,
                    a.currency,
                    native(a.balance_native, &a.currency),
                    rep(a.balance_report),
                    fx_note
                );
            }
            println!("{:<44} {:>14}", "", rep(nw.liabilities_report));

            println!("{}", "=".repeat(72));
            println!("{:<44} {:>14}", "NET WORTH", rep(nw.net_worth_report));
            if nw.partial {
                println!("\n~ before our first data for that account, its earliest known balance is held flat.");
                println!("  Add an older balance with `fin balance` or set `fin accounts set --opened-on`.");
            }
        }

        ReportKind::History { from, to, by } => {
            let today = chrono::Local::now().date_naive();
            let to = to.unwrap_or_else(|| today.format("%Y-%m-%d").to_string());
            let from = from.unwrap_or_else(|| {
                (today - chrono::Duration::days(365))
                    .format("%Y-%m-%d")
                    .to_string()
            });
            let bucket = match by.as_str() {
                "day" => fin_core::query::Bucket::Day,
                "week" => fin_core::query::Bucket::Week,
                "month" => fin_core::query::Bucket::Month,
                other => bail!("unknown --by {other:?}, use day, week or month"),
            };
            let points = fin_core::query::net_worth_series(&conn, &from, &to, bucket)?;
            println!(
                "{:<12} {:>14} {:>14} {:>14}",
                "Date", "Assets", "Liabilities", "Net worth"
            );
            println!("{}", "-".repeat(57));
            for p in &points {
                println!(
                    "{:<12} {:>14} {:>14} {:>14}{}",
                    p.snapshot_date,
                    rep(p.assets_report_minor),
                    rep(p.liabilities_report_minor),
                    rep(p.net_worth_report_minor),
                    if p.partial { " ~" } else { "" }
                );
            }
            if points.iter().any(|p| p.partial) {
                println!("\n~ at least one account is extrapolated at that date, see `fin report networth --date`.");
            }
        }

        ReportKind::Gaps => {
            let gaps = fin_core::balances::reconciliation_gaps(&conn)?;
            if gaps.is_empty() {
                println!("Every known balance matches the ledger.");
                return Ok(());
            }
            println!(
                "{:<22} {:<10} {:<10} {:>12} {:>12} {:>12}",
                "Account", "From", "To", "Expected", "Ledger", "Missing"
            );
            println!("{}", "-".repeat(82));
            for g in &gaps {
                println!(
                    "{:<22} {:<10} {:<10} {:>12} {:>12} {:>12}",
                    truncate(&g.account, 22),
                    g.from,
                    g.to,
                    native(g.expected_minor, &g.currency),
                    native(g.ledger_minor, &g.currency),
                    native(g.missing_minor, &g.currency)
                );
            }
            println!("\nMissing > 0 means money arrived that no transaction explains, < 0 means it left.");
        }

        ReportKind::Merchants { month, year, top } => {
            let range = build_range(month.as_deref(), year.as_deref())?;
            let label = range_label(&range);
            let rows = fin_core::query::top_merchants(&conn, &range, top)?;

            if rows.is_empty() {
                println!("No merchant data for {label}.");
                return Ok(());
            }

            println!("Top {top} merchants — {label}  ({rc})");
            println!("{:<45} {:>10}  {:>6}", "Description", "Amount", "Visits");
            println!("{}", "-".repeat(65));
            for r in &rows {
                println!(
                    "{:<45} {:>10}  {:>6}",
                    truncate(&r.description, 45),
                    rep(r.amount_report_minor),
                    r.visit_count
                );
            }
        }

        ReportKind::Buckets {
            month,
            year,
            by,
            top,
        } => {
            let range = build_range(month.as_deref(), year.as_deref())?;
            let label = range_label(&range);
            let bucket = match by.as_str() {
                "day" => fin_core::query::Bucket::Day,
                "week" => fin_core::query::Bucket::Week,
                "month" => fin_core::query::Bucket::Month,
                other => bail!("--by must be day, week, or month; got {other:?}"),
            };
            let mut rows = fin_core::query::spending_by_bucket(&conn, &range, bucket)?;

            // Sort worst first for top-N view.
            rows.sort_by_key(|r| r.amount_report_minor);
            if let Some(n) = top {
                rows.truncate(n);
                println!("Top {n} worst {by}s — {label}  ({rc})");
            } else {
                println!("Spending by {by} — {label}  ({rc})");
            }

            println!("{:<14} {:>12}", by.to_uppercase(), "Amount");
            println!("{}", "-".repeat(28));
            for r in &rows {
                println!("{:<14} {:>12}", r.bucket, rep(r.amount_report_minor));
            }
        }
    }
    Ok(())
}

// ── Report helpers ────────────────────────────────────────────────────────────

fn build_range(month: Option<&str>, year: Option<&str>) -> Result<fin_core::query::DateRange> {
    if let Some(y) = year {
        if y.len() != 4 {
            bail!("year must be YYYY, got {y:?}");
        }
        return Ok(fin_core::query::DateRange::year(y));
    }
    let m = month
        .map(|s| s.to_owned())
        .unwrap_or_else(|| chrono::Local::now().format("%Y-%m").to_string());
    if m.len() != 7 || !m.contains('-') {
        bail!("month must be YYYY-MM, got {m:?}");
    }
    Ok(fin_core::query::DateRange::month(&m))
}

fn range_label(r: &fin_core::query::DateRange) -> String {
    if r.end.ends_with("12-31") && r.start.ends_with("01-01") {
        // full year
        r.start[..4].to_string()
    } else if r.start[..7] == r.end[..7.min(r.end.len())] {
        // single month
        r.start[..7].to_string()
    } else {
        format!("{} – {}", r.start, r.end)
    }
}

/// Marker after an account row, * for missing FX, ~ for extrapolated
fn account_note(a: &fin_core::query::AccountBalance) -> &'static str {
    match (
        a.fx_missing,
        a.coverage == fin_core::balances::Coverage::Extrapolated,
    ) {
        (true, true) => "*~",
        (true, false) => "*",
        (false, true) => "~",
        (false, false) => "",
    }
}

/// Parse a percent like "6.95" into basis points (695), integers only
fn parse_bps(s: &str) -> Result<i64> {
    let (whole, frac) = s.trim().split_once('.').unwrap_or((s.trim(), ""));
    if frac.len() > 2
        || !whole
            .chars()
            .chain(frac.chars())
            .all(|c| c.is_ascii_digit())
        || whole.is_empty()
    {
        bail!("bad interest rate {s:?}, use a percent like 6.95");
    }
    let frac = format!("{frac:0<2}");
    Ok(whole.parse::<i64>()? * 100 + frac.parse::<i64>()?)
}

/// Amount with its currency, right aligned for tables
fn native(minor: i64, currency: &str) -> String {
    let c = currency.parse().unwrap_or(fin_core::Currency::CAD);
    format!("{currency} {:>8}", fin_core::money::format_minor(minor, c))
}

fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max {
        s
    } else {
        &s[..max]
    }
}

fn cmd_wise_sync(db_path: &Path, since: Option<&str>) -> Result<()> {
    load_dotenv_for_cli(db_path);
    let wise_token = secrets::require(secrets::WISE_TOKEN)?;
    let conn = open_db(db_path)?;
    refresh_rates(&conn);

    println!("Syncing Wise…");
    let result = importers::wise::run_sync(&conn, &wise_token, since)?;

    println!("Inserted: {}", result.inserted);
    print_run_stats(&result.stats);
    run_alerts_after_sync(&conn);
    Ok(())
}

/// Bring exchange rates up to date, a failure only means older rates are used
fn refresh_rates(conn: &rusqlite::Connection) {
    if let Err(e) = fin_core::fx::refresh(conn) {
        eprintln!("could not refresh exchange rates, {e}");
    }
}

/// `fin secrets`, values are read from stdin so they never land in shell history
fn cmd_secrets(db_path: &Path, action: SecretsCmd) -> Result<()> {
    match action {
        SecretsCmd::List => {
            load_dotenv_for_cli(db_path);
            for name in secrets::USER_SECRETS {
                let state = if std::env::var(name).is_ok() {
                    "set in .env or the environment"
                } else if secrets::get(name)?.is_some() {
                    "set in the credential store"
                } else {
                    "not set"
                };
                println!("{name:<18} {state}");
            }
        }
        SecretsCmd::Set { name } => {
            known_secret(&name)?;
            println!("Paste the value and press Enter");
            let mut v = String::new();
            std::io::stdin().read_line(&mut v)?;
            secrets::set(&name, &v)?;
            println!("Saved {name} to the credential store.");
        }
        SecretsCmd::Remove { name } => {
            known_secret(&name)?;
            secrets::remove(&name)?;
            println!("Removed {name} from the credential store.");
        }
        SecretsCmd::ImportEnv => {
            load_dotenv_for_cli(db_path);
            for name in secrets::USER_SECRETS {
                if let Ok(v) = std::env::var(name) {
                    secrets::set(name, &v)?;
                    println!("Copied {name} to the credential store.");
                }
            }
            println!("You can now delete those lines from .env, it is not changed for you.");
        }
    }
    Ok(())
}

fn known_secret(name: &str) -> Result<()> {
    if !secrets::USER_SECRETS.contains(&name) {
        bail!(
            "unknown secret {name:?}, one of {}",
            secrets::USER_SECRETS.join(", ")
        );
    }
    Ok(())
}

/// `fin currency`, show or change what reports convert to
fn cmd_currency(db_path: &Path, code: Option<&str>) -> Result<()> {
    let conn = open_db(db_path)?;
    if let Some(c) = code {
        settings::set_reporting_currency(&conn, c)?;
        refresh_rates(&conn);
    }
    println!("Reports are in {}.", settings::reporting_currency(&conn)?);
    Ok(())
}

/// Run the checks after a sync, a failure here never fails the sync
fn run_alerts_after_sync(conn: &rusqlite::Connection) {
    match fin_core::alerts::run(conn, chrono::Local::now().date_naive(), true) {
        Ok(r) => alerts_cmd::print_report(&r),
        Err(e) => eprintln!("alert checks failed, {e}"),
    }
}

/// `fin check`, optionally syncing every source first
fn cmd_check(db_path: &Path, dry_run: bool, sync: bool, no_send: bool) -> Result<()> {
    if sync {
        load_dotenv_for_cli(db_path);
        let conn = open_db(db_path)?;
        /* A failed source is reported, the checks still run on what we have */
        refresh_rates(&conn);
        if let Some(token) = secrets::get(secrets::WISE_TOKEN)? {
            match importers::wise::run_sync(&conn, &token, None) {
                Ok(r) => println!("Wise +{} rows", r.inserted),
                Err(e) => eprintln!("Wise sync failed, {e}"),
            }
        }
        let items: i64 = conn.query_row("SELECT COUNT(*) FROM plaid_items", [], |r| r.get(0))?;
        if items > 0 {
            match plaid_creds()
                .and_then(|(id, secret, env)| importers::plaid::run_sync(&conn, &id, &secret, &env))
            {
                Ok(r) => println!("Plaid +{} rows", r.inserted),
                Err(e) => eprintln!("Plaid sync failed, {e}"),
            }
        }
    }
    alerts_cmd::cmd_check(&open_db(db_path)?, dry_run, no_send)
}

fn cmd_balance(db_path: &Path, account_name: &str, amount_str: &str, date: &str) -> Result<()> {
    let conn = open_db(db_path)?;
    let (account_id, currency_str): (i64, String) = conn
        .query_row(
            "SELECT id, currency FROM accounts WHERE name = ?1 AND archived = 0",
            [account_name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .with_context(|| {
            format!("account {account_name:?} not found — create it first with `fin accounts add`")
        })?;

    let currency: fin_core::Currency = currency_str
        .parse()
        .map_err(|_| anyhow::anyhow!("unknown currency {currency_str}"))?;
    let balance = Money::from_decimal_str(amount_str, currency)
        .map_err(|e| anyhow::anyhow!("invalid amount: {e}"))?;

    conn.execute(
        "INSERT OR REPLACE INTO balance_snapshots(account_id, date, balance_minor, source)
         VALUES (?1, ?2, ?3, 'manual')",
        rusqlite::params![account_id, date, balance.amount_minor],
    )?;

    println!("Set balance for {account_name:?}: {balance} as of {date}");
    Ok(())
}

fn cmd_fx_fetch(db_path: &Path, since: Option<&str>, until: Option<&str>) -> Result<()> {
    let conn = open_db(db_path)?;
    let start = since.map(|s| s.to_owned()).unwrap_or_else(|| {
        (chrono::Local::now() - chrono::Duration::days(365))
            .format("%Y-%m-%d")
            .to_string()
    });
    let end = until
        .map(|s| s.to_owned())
        .unwrap_or_else(|| chrono::Local::now().format("%Y-%m-%d").to_string());

    println!("Fetching FX rates {start} → {end}…");
    let n = fin_core::fx::fetch_rates(&conn, &start, &end)?;
    println!("Inserted {n} new rate rows .");
    Ok(())
}

fn plaid_creds() -> Result<(String, String, String)> {
    let client_id = secrets::require(secrets::PLAID_CLIENT_ID)?;
    let secret = secrets::require(secrets::PLAID_SECRET)?;
    let env = std::env::var("PLAID_ENV").unwrap_or_else(|_| "production".into());
    Ok((client_id, secret, env))
}

fn cmd_plaid(db_path: &Path, action: PlaidCmd) -> Result<()> {
    load_dotenv_for_cli(db_path);
    let (client_id, secret, env) = plaid_creds()?;
    let conn = open_db(db_path)?;
    fin_core::db::migrate(&conn)?;

    match action {
        PlaidCmd::Link => {
            println!("Starting Plaid Link flow (env: {env})…");
            let result = importers::plaid::run_link(&client_id, &secret, &env)?;
            println!("Linked: {} (item: {})", result.institution, result.item_id);
            print!("Discovering accounts… ");
            importers::plaid::store_item(&conn, &client_id, &secret, &env, &result)?;
            println!("Done. Run `fin plaid sync` to import transactions.");
        }
        PlaidCmd::Sync => {
            println!("Syncing Plaid transactions…");
            let r = importers::plaid::run_sync(&conn, &client_id, &secret, &env)?;
            println!("Inserted: {}", r.inserted);
            print_run_stats(&r.stats);
            run_alerts_after_sync(&conn);
        }
        PlaidCmd::Unlink { item } => {
            let institution = importers::plaid::unlink(&conn, &client_id, &secret, &env, &item)?;
            println!("Unlinked {institution}. Run `fin plaid link` to connect it again.");
        }
        PlaidCmd::List => {
            let mut stmt = conn.prepare(
                "SELECT institution, item_id, last_synced,
                        (SELECT COUNT(*) FROM plaid_account_map m WHERE m.plaid_item_id = p.id) AS accts
                 FROM plaid_items p ORDER BY institution"
            )?;
            println!(
                "{:<30} {:<46} {:<20} Accts",
                "Institution", "Item ID", "Last synced"
            );
            println!("{}", "-".repeat(100));
            for row in stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })? {
                let (inst, item_id, last, accts) = row?;
                println!(
                    "{:<30} {:<46} {:<20} {}",
                    inst,
                    item_id,
                    last.unwrap_or_else(|| "never".into()),
                    accts
                );
            }
        }
    }
    Ok(())
}

fn load_dotenv_for_cli(_db_path: &Path) {
    // Mirror the Tauri load_dotenv logic so CLI picks up .env too.
    let Some(root) = workspace_root_for_cli() else {
        return;
    };
    let env_path = root.join(".env");
    let Ok(content) = std::fs::read_to_string(&env_path) else {
        return;
    };
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            let v = v.trim().trim_matches('"').trim_matches('\'');
            if std::env::var(k).is_err() {
                unsafe {
                    std::env::set_var(k, v);
                }
            }
        }
    }
}

fn workspace_root_for_cli() -> Option<std::path::PathBuf> {
    // Walk up from current exe until we find Cargo.toml (workspace root)
    let mut p = std::env::current_exe().ok()?;
    for _ in 0..8 {
        p.pop();
        if p.join("Cargo.toml").exists() {
            return Some(p);
        }
    }
    None
}

fn cmd_demo(db_path: &Path, months: u32, force: bool) -> Result<()> {
    // Guard against overwriting a real DB.
    if db_path.exists() && !force {
        let conn = open_db(db_path)?;
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))
            .unwrap_or(0);
        if count > 0 {
            bail!(
                "{} already has data. Use --force to overwrite, or point to a different --db path.",
                db_path.display()
            );
        }
    }

    // Fresh DB.
    if db_path.exists() {
        std::fs::remove_file(db_path)?;
    }
    if let Some(parent) = db_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let conn = open_db(db_path)?;
    fin_core::db::migrate(&conn)?;

    println!("Generating {months} months of demo data…");
    let summary = fin_core::demo::generate(&conn, months)?;

    println!("Done.");
    println!("  Accounts:     Demo Chequing, Demo Credit Card");
    println!("  Transactions: {}", summary.total_transactions);
    println!(
        "  Transfers:    {} transactions ({} pairs)",
        summary.transfers_detected,
        summary.transfers_detected / 2
    );
    println!("  Categorized:  {}", summary.categorized);
    println!(
        "  Chequing balance: {}",
        Money::new(summary.chequing_final_balance, fin_core::Currency::CAD)
    );
    println!();
    println!("Try:");
    println!("  fin accounts list");
    println!("  fin report spending --month 2026-03");
    Ok(())
}
