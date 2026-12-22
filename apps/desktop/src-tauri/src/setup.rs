/************************************************************************************************
 * @file   setup.rs
 *
 * @brief  Commands behind the Setup and Analysis pages
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Commands behind the Setup and Analysis pages

use crate::{db_path, open, sync_summary, today};
use fin_core::analysis::{cashflow, distribution, forecast, fx_cost, places, recurring};
use fin_core::{accounts, anyhow, backup, budgets, categories, classify, pipeline, Currency};
use importers::{csv_generic, Registry};

/// Errors cross to the UI as text
fn text(e: anyhow::Error) -> String {
    format!("{e:#}")
}

fn currency(code: &str) -> Result<Currency, String> {
    code.parse().map_err(|e| format!("{e}"))
}

// ── Accounts ──────────────────────────────────────────────────────────────────

/// Every account with its latest import and known balance
#[tauri::command]
pub fn get_accounts() -> Result<Vec<accounts::Account>, String> {
    accounts::list(&open()?).map_err(text)
}

/// Add an account
#[tauri::command]
pub fn add_account(account: accounts::NewAccount) -> Result<i64, String> {
    accounts::add(&open()?, &account).map_err(text)
}

/// Record a known balance, a decimal amount, negative for debt
#[tauri::command]
pub fn set_account_balance(id: i64, date: String, amount: String) -> Result<(), String> {
    accounts::set_balance(&open()?, id, &date, &amount).map_err(text)
}

/// Update opening date, interest and archived flag
#[tauri::command]
pub fn set_account_details(
    id: i64,
    opened_on: Option<String>,
    interest_rate_bps: Option<i64>,
    archived: bool,
) -> Result<(), String> {
    accounts::set_details(
        &open()?,
        id,
        opened_on.as_deref(),
        interest_rate_bps,
        archived,
    )
    .map_err(text)
}

// ── CSV import ────────────────────────────────────────────────────────────────

/// What the app makes of a dropped file
#[derive(serde::Serialize)]
pub struct FileLook {
    /// Connector that already understands the file, no mapping needed
    connector: Option<String>,
    /// Guessed layout otherwise
    inspection: Option<csv_generic::Inspection>,
}

/// Recognize a file, or guess its CSV layout
#[tauri::command]
pub fn inspect_file(bytes: Vec<u8>, currency_code: String) -> Result<FileLook, String> {
    let registry = Registry::load(&open()?).map_err(text)?;
    if let Some(c) = registry.detect(&bytes) {
        return Ok(FileLook {
            connector: Some(c.id().to_owned()),
            inspection: None,
        });
    }
    let seen = csv_generic::inspect(&bytes, currency(&currency_code)?).map_err(text)?;
    Ok(FileLook {
        connector: None,
        inspection: Some(seen),
    })
}

/// Show what a mapping would import
#[tauri::command]
pub fn preview_csv(
    bytes: Vec<u8>,
    mapping: csv_generic::Mapping,
) -> Result<csv_generic::Preview, String> {
    csv_generic::preview(&bytes, &mapping).map_err(text)
}

/// Import a file into an account. With a mapping, save it under `profile_name` first
#[tauri::command]
pub fn import_bytes(
    account_id: i64,
    filename: String,
    bytes: Vec<u8>,
    mapping: Option<csv_generic::Mapping>,
    profile_name: Option<String>,
) -> Result<String, String> {
    let conn = open()?;
    let created = match &mapping {
        Some(m) => {
            let bad = csv_generic::preview(&bytes, m).map_err(text)?.errors;
            if let Some(first) = bad.first() {
                return Err(format!("{} rows do not fit, first is {first}", bad.len()));
            }
            let name = profile_name.unwrap_or_default();
            Some(csv_generic::save_profile(&conn, &name, m).map_err(text)?)
        }
        None => None,
    };
    let registry = Registry::load(&conn).map_err(text)?;
    let connector = match created {
        Some(id) => registry.get(&format!("csv:{id}")),
        None => registry.detect(&bytes),
    }
    .ok_or("this file is not a known format")?;
    let r = pipeline::import_file(&conn, connector, account_id, &filename, &bytes).map_err(text)?;
    if r.skipped_file_already_imported {
        return Ok("This file was already imported, nothing changed.".into());
    }
    let stats = classify::run(&conn).map_err(text)?;
    Ok(sync_summary(&conn, r.inserted, &stats))
}

// ── Categories and budgets ────────────────────────────────────────────────────

/// Every category with its parent and use
#[tauri::command]
pub fn get_category_tree() -> Result<Vec<categories::Category>, String> {
    categories::list(&open()?).map_err(text)
}

/// Add a category
#[tauri::command]
pub fn add_category(name: String, kind: String) -> Result<(), String> {
    categories::add(&open()?, &name, &kind).map_err(text)
}

/// Rename a category
#[tauri::command]
pub fn rename_category(from: String, to: String) -> Result<(), String> {
    categories::rename(&open()?, &from, &to).map_err(text)
}

/// Nest a category, null makes it top level
#[tauri::command]
pub fn set_category_parent(name: String, parent: Option<String>) -> Result<(), String> {
    categories::set_parent(&open()?, &name, parent.as_deref()).map_err(text)
}

/// Move everything into another category and delete this one
#[tauri::command]
pub fn merge_category(from: String, into: String) -> Result<(), String> {
    categories::merge(&open()?, &from, &into).map_err(text)
}

/// Standing budgets
#[tauri::command]
pub fn get_budgets() -> Result<Vec<budgets::Budget>, String> {
    budgets::list(&open()?).map_err(text)
}

/// Set a standing budget, blank removes it
#[tauri::command]
pub fn set_budget(category: String, amount: String, currency: String) -> Result<(), String> {
    budgets::set(&open()?, &category, &amount, &currency).map_err(text)
}

/// This month against every budget
#[tauri::command]
pub fn get_budget_month() -> Result<budgets::MonthView, String> {
    budgets::month(&open()?, today()).map_err(text)
}

// ── Backup ────────────────────────────────────────────────────────────────────

/// Copy the ledger into data/backups, returns the path
#[tauri::command]
pub fn backup_ledger() -> Result<String, String> {
    let path = backup::default_path(&db_path(), "fin", "db");
    backup::backup(&open()?, &path).map_err(text)?;
    Ok(path.display().to_string())
}

/// Write every transaction to a CSV in data/backups, returns the path
#[tauri::command]
pub fn export_ledger() -> Result<String, String> {
    let path = backup::default_path(&db_path(), "transactions", "csv");
    backup::export_csv(&open()?, &path).map_err(text)?;
    Ok(path.display().to_string())
}

// ── Analysis ──────────────────────────────────────────────────────────────────

/// Regular charges with yearly cost
#[tauri::command]
pub fn get_recurring() -> Result<Vec<recurring::Series>, String> {
    recurring::list(&open()?, today()).map_err(text)
}

/// Savings rate, burn and runway
#[tauri::command]
pub fn get_cashflow() -> Result<cashflow::Cashflow, String> {
    cashflow::cashflow(&open()?, today()).map_err(text)
}

/// Month-end forecast and its record
#[tauri::command]
pub fn get_forecast() -> Result<forecast::Report, String> {
    forecast::report(&open()?, today()).map_err(text)
}

/// Loan payoff at a monthly payment, native minor units
#[tauri::command]
pub fn get_debts(payment_minor: i64) -> Result<Vec<cashflow::Debt>, String> {
    cashflow::debts(&open()?, today(), payment_minor).map_err(text)
}

/// Shape of daily spending over the last year
#[tauri::command]
pub fn get_daily_stats() -> Result<Option<distribution::Distribution>, String> {
    distribution::daily(&open()?, today(), 365).map_err(text)
}

/// Conversion cost per provider
#[tauri::command]
pub fn get_fx_cost() -> Result<fx_cost::Report, String> {
    fx_cost::report(&open()?).map_err(text)
}

/// Cost of living per period
#[tauri::command]
pub fn get_periods() -> Result<Vec<places::PeriodCost>, String> {
    places::periods(&open()?, today()).map_err(text)
}

/// Spending per city
#[tauri::command]
pub fn get_cities() -> Result<Vec<places::CityCost>, String> {
    places::cities(&open()?, today()).map_err(text)
}

/// Add a named period
#[tauri::command]
pub fn add_period(name: String, start: String, end: String, kind: String) -> Result<i64, String> {
    places::add(&open()?, &name, &start, &end, &kind).map_err(text)
}

/// Remove a named period
#[tauri::command]
pub fn remove_period(id: i64) -> Result<(), String> {
    places::remove(&open()?, id).map_err(text)
}
