/************************************************************************************************
 * @file   setup_cmd.rs
 *
 * @brief  `fin category`, `budget`, `period`, `csv`, `backup` and `export` commands
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! `fin category`, `budget`, `period`, `csv`, `backup` and `export` commands

use crate::{native, print_run_stats};
use anyhow::{bail, Context, Result};
use clap::Subcommand;
use fin_core::analysis::places;
use fin_core::db::Connection;
use fin_core::pipeline::import_file;
use fin_core::{backup, budgets, categories, classify, Currency};
use importers::{csv_generic, Registry};
use std::path::{Path, PathBuf};

/// Category tree edits
#[derive(Subcommand)]
pub enum CategoryCmd {
    /// List categories with their parent and row count
    List,
    /// Add a category
    Add {
        name: String,
        /// expense, income or transfer
        #[arg(long, default_value = "expense")]
        kind: String,
    },
    /// Rename a category everywhere
    Rename { from: String, to: String },
    /// Nest under a parent, omit the parent to make it top level
    Parent {
        name: String,
        parent: Option<String>,
    },
    /// Move everything into another category and delete this one
    Merge { from: String, into: String },
}

/// Standing monthly budgets
#[derive(Subcommand)]
pub enum BudgetCmd {
    /// This month against every budget
    Show,
    /// Set a monthly budget, 0 removes it
    Set {
        category: String,
        amount: String,
        #[arg(long, default_value = "CAD")]
        currency: String,
    },
}

/// Named stretches of time to compare the cost of living
#[derive(Subcommand)]
pub enum PeriodCmd {
    /// Add a period, e.g. `fin period add Madrid 2026-09-01 2026-12-20 --kind term`
    Add {
        name: String,
        start: String,
        end: String,
        /// term, coop, trip or custom
        #[arg(long, default_value = "custom")]
        kind: String,
    },
    /// Remove a period by id
    Remove { id: i64 },
}

/// Saved CSV mappings for banks without a connector
#[derive(Subcommand)]
pub enum CsvCmd {
    /// Guess the layout of a CSV and show what it would import
    Preview {
        path: PathBuf,
        #[arg(long, default_value = "CAD")]
        currency: String,
    },
    /// Save the guessed layout under a name, `fin import` then recognizes the bank's files
    Save {
        path: PathBuf,
        name: String,
        #[arg(long, default_value = "CAD")]
        currency: String,
    },
    /// List saved mappings
    List,
    /// Delete an unused mapping
    Remove { id: i64 },
}

pub fn category(conn: &Connection, cmd: CategoryCmd) -> Result<()> {
    match cmd {
        CategoryCmd::List => {
            for c in categories::list(conn)? {
                let parent = c.parent.map(|p| format!("under {p}")).unwrap_or_default();
                println!("{:<22} {:<9} {:>5}  {parent}", c.name, c.kind, c.tx_count);
            }
        }
        CategoryCmd::Add { name, kind } => categories::add(conn, &name, &kind)?,
        CategoryCmd::Rename { from, to } => categories::rename(conn, &from, &to)?,
        CategoryCmd::Parent { name, parent } => {
            categories::set_parent(conn, &name, parent.as_deref())?;
        }
        CategoryCmd::Merge { from, into } => categories::merge(conn, &from, &into)?,
    }
    Ok(())
}

pub fn budget(conn: &Connection, rc: Currency, cmd: BudgetCmd) -> Result<()> {
    match cmd {
        BudgetCmd::Set {
            category,
            amount,
            currency,
        } => budgets::set(conn, &category, &amount, &currency)?,
        BudgetCmd::Show => {
            let v = budgets::month(conn, chrono::Local::now().date_naive())?;
            println!("{}, day {} of {}", v.month, v.day, v.days_in_month);
            for l in v.lines {
                let pace = l
                    .projected_minor
                    .map(|p| format!("heading for {}", native(p, rc.code())))
                    .unwrap_or_default();
                println!(
                    "{:<18} {} of {}  {:>4}%  {pace}  ({})",
                    l.category,
                    native(l.spent_minor, rc.code()),
                    native(l.budget_minor, rc.code()),
                    l.pct,
                    l.source
                );
            }
        }
    }
    Ok(())
}

pub fn period(conn: &Connection, cmd: PeriodCmd) -> Result<()> {
    match cmd {
        PeriodCmd::Add {
            name,
            start,
            end,
            kind,
        } => {
            places::add(conn, &name, &start, &end, &kind)?;
            println!("Added {name}. See `fin analyze places`.");
        }
        PeriodCmd::Remove { id } => places::remove(conn, id)?,
    }
    Ok(())
}

pub fn csv(conn: &Connection, cmd: CsvCmd) -> Result<()> {
    match cmd {
        CsvCmd::Preview { path, currency } => {
            guess(&path, &currency)?;
        }
        CsvCmd::Save {
            path,
            name,
            currency,
        } => {
            let mapping = guess(&path, &currency)?;
            csv_generic::save_profile(conn, &name, &mapping)?;
            println!("Saved mapping {name:?}. `fin import` now recognizes these files.");
        }
        CsvCmd::List => {
            for p in csv_generic::profiles(conn)? {
                println!("{:>3}  {:<24} {} file(s)", p.id, p.name, p.imports);
            }
        }
        CsvCmd::Remove { id } => csv_generic::delete_profile(conn, id)?,
    }
    Ok(())
}

/// Print the guessed layout and its preview, an error if it does not fit every row
fn guess(path: &Path, currency: &str) -> Result<csv_generic::Mapping> {
    let bytes = read(path)?;
    let cur: Currency = currency.parse()?;
    let seen = csv_generic::inspect(&bytes, cur)?;
    let Some(m) = seen.mapping else {
        bail!("no date and amount columns found, map it by hand on the Setup page");
    };
    let col = |i: usize| seen.columns[i].as_str();
    println!("Date         {} ({})", col(m.date), m.date_format);
    println!("Description  {}", col(m.description[0]));
    println!("Amount       {:?}", m.amount);
    let p = csv_generic::preview(&bytes, &m)?;
    for r in &p.rows {
        println!(
            "  {}  {}  {}",
            r.date,
            native(r.amount_minor, cur.code()),
            r.description
        );
    }
    println!(
        "{} transactions, {} in, {} out, {} blank rows skipped",
        p.count,
        native(p.total_in, cur.code()),
        native(p.total_out, cur.code()),
        p.skipped
    );
    println!("Check that purchases are negative. If not, map it by hand on the Setup page.");
    if let Some(e) = p.errors.first() {
        bail!("{} rows do not fit, first is {e}", p.errors.len());
    }
    if seen.date_ambiguous {
        bail!("day and month could be swapped in this file, pick the layout on the Setup page");
    }
    Ok(m)
}

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("could not read {}", path.display()))
}

/// Import one file, detecting the connector unless `connector_id` names one
pub fn import(
    conn: &Connection,
    path: &Path,
    account_id: i64,
    connector_id: Option<&str>,
) -> Result<()> {
    let bytes = read(path)?;
    let filename = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let registry = Registry::load(conn)?;
    let connector = match connector_id {
        Some(id) => registry
            .get(id)
            .with_context(|| format!("unknown connector {id:?}"))?,
        None => registry.detect(&bytes).with_context(|| {
            format!(
                "{filename} is not a known format. Map it with `fin csv save` or on the Setup page"
            )
        })?,
    };
    println!("Using connector {}", connector.id());
    let r = import_file(conn, connector, account_id, &filename, &bytes)?;
    if r.skipped_file_already_imported {
        println!("File already imported, nothing to do.");
        return Ok(());
    }
    println!(
        "Inserted: {}   Skipped (duplicate): {}",
        r.inserted, r.skipped_duplicate
    );
    if r.inserted > 0 {
        print_run_stats(&classify::run(conn)?);
    }
    Ok(())
}

/// Back the ledger up, or export it as CSV
pub fn save_copy(conn: &Connection, db: &Path, to: Option<PathBuf>, csv: bool) -> Result<()> {
    let (prefix, ext) = if csv {
        ("transactions", "csv")
    } else {
        ("fin", "db")
    };
    let target = to.unwrap_or_else(|| backup::default_path(db, prefix, ext));
    if csv {
        let n = backup::export_csv(conn, &target)?;
        println!("Wrote {n} transactions to {}", target.display());
    } else {
        backup::backup(conn, &target)?;
        println!("Backed up to {}", target.display());
    }
    Ok(())
}
