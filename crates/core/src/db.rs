use anyhow::{bail, Result};
/// Ledger connection type, re-exported so clients need no direct rusqlite dependency
pub use rusqlite::Connection;
use std::path::Path;

const MIGRATIONS: &[(&str, i64)] = &[
    (
        include_str!("../migrations/0000_init_schema_version.sql"),
        0,
    ),
    (include_str!("../migrations/0001_init.sql"), 1),
    (include_str!("../migrations/0002_category_rule_id.sql"), 2),
    (include_str!("../migrations/0003_unique_constraints.sql"), 3),
    (include_str!("../migrations/0004_income_plan_detail.sql"), 4),
    (include_str!("../migrations/0005_plaid_items.sql"), 5),
    (include_str!("../migrations/0006_net_worth_history.sql"), 6),
    (include_str!("../migrations/0007_category_learning.sql"), 7),
    (include_str!("../migrations/0008_balances.sql"), 8),
    (include_str!("../migrations/0009_alerts.sql"), 9),
    (include_str!("../migrations/0010_onboarding.sql"), 10),
    (include_str!("../migrations/0011_budgets.sql"), 11),
];

/// Open the ledger, creating its folder if needed
pub fn open(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let conn = Connection::open(path)?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")?;
    Ok(conn)
}

const DEFAULT_CATEGORIES: &[(&str, &str)] = &[
    ("Rent", "expense"),
    ("Groceries", "expense"),
    ("Restaurants", "expense"),
    ("Transport", "expense"),
    ("Travel", "expense"),
    ("Subscriptions", "expense"),
    ("Shopping", "expense"),
    ("Health", "expense"),
    ("Education", "expense"),
    ("Fees", "expense"),
    ("Income", "income"),
    ("Investment", "transfer"),
    ("Family", "transfer"),
    ("Transfer", "transfer"),
    ("Other", "expense"),
];

pub fn migrate(conn: &Connection) -> Result<()> {
    // Bootstrap: 0000 must always run first (creates schema_migrations).
    conn.execute_batch(MIGRATIONS[0].0)?;

    for (sql, version) in &MIGRATIONS[1..] {
        let already: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
            [version],
            |r| r.get(0),
        )?;
        if already {
            continue;
        }
        conn.execute_batch(sql)?;
        // version is inserted by the migration SQL itself (last line of each file).
        // Verify it was recorded.
        let recorded: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
            [version],
            |r| r.get(0),
        )?;
        if !recorded {
            bail!("migration {version} did not insert its version into schema_migrations");
        }
    }

    seed_categories(conn)?;
    Ok(())
}

/// Seed the default categories into an empty ledger. Never again after that, or a category the
/// user renamed or merged away would come back
fn seed_categories(conn: &Connection) -> Result<()> {
    let any: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM categories)", [], |r| r.get(0))?;
    if any {
        return Ok(());
    }
    for (name, kind) in DEFAULT_CATEGORIES {
        conn.execute(
            "INSERT INTO categories(name, kind, builtin) VALUES (?1, ?2, ?1)",
            [name, kind],
        )?;
    }
    Ok(())
}
