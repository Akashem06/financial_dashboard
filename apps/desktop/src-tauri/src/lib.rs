mod setup;

use fin_core::alerts::{self, notify, AlertConfig};
use fin_core::{classify, db, fx, planning, query, secrets, settings};
use std::path::PathBuf;

/// Read KEY=VALUE pairs from `.env` in the workspace root and set them as env vars.
/// Silently ignores missing file or malformed lines.
fn load_dotenv() {
    let Some(env_path) = workspace_root().map(|r| r.join(".env")) else {
        return;
    };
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

fn workspace_root() -> Option<PathBuf> {
    let mut p = std::env::current_exe().ok()?;
    p.pop();
    p.pop();
    p.pop(); // exe → debug → target → workspace
    Some(p)
}

fn db_path() -> PathBuf {
    // 1. Explicit override
    if let Ok(p) = std::env::var("FIN_DB") {
        return PathBuf::from(p);
    }
    // 2. Relative to the executable: target/debug/fin-desktop.exe → up 3 → workspace root
    //    fin-desktop.exe → debug/ → target/ → workspace/
    if let Ok(exe) = std::env::current_exe() {
        let mut p = exe;
        p.pop(); // debug/
        p.pop(); // target/
        p.pop(); // workspace root
        p.push("data/fin.db");
        if p.exists() {
            return p;
        }
    }
    // 3. cwd fallback (workspace root when running `cargo run` directly)
    PathBuf::from("data/fin.db")
}

// ── Commands ──────────────────────────────────────────────────────────────────

#[tauri::command]
fn get_net_worth(date: Option<String>) -> Result<query::NetWorth, String> {
    let as_of = date.unwrap_or_else(|| chrono::Local::now().format("%Y-%m-%d").to_string());
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    let nw = query::net_worth(&conn, &as_of).map_err(|e| e.to_string())?;
    // Best-effort snapshot — ignore errors (table may not exist on old DBs before migration).
    let _ = query::take_net_worth_snapshot(&conn, &as_of);
    Ok(nw)
}

#[tauri::command]
fn get_net_worth_history(start: String, end: String) -> Result<Vec<query::NetWorthPoint>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    query::net_worth_series(&conn, &start, &end, query::Bucket::Month).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_income_trend(start: String, end: String) -> Result<Vec<query::MonthlyIncome>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    query::income_trend(&conn, &start, &end).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_spending(start: String, end: String) -> Result<Vec<query::CategorySpend>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    let range = query::DateRange { start, end };
    query::spending_by_category(&conn, &range).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_spending_trend(start: String, end: String) -> Result<Vec<query::MonthlySpend>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    query::spending_trend(&conn, &start, &end).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_spending_buckets(
    start: String,
    end: String,
    bucket: String,
) -> Result<Vec<query::BucketSpend>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    let range = query::DateRange { start, end };
    let b = match bucket.as_str() {
        "day" => query::Bucket::Day,
        "week" => query::Bucket::Week,
        _ => query::Bucket::Month,
    };
    query::spending_by_bucket(&conn, &range, b).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_top_merchants(
    start: String,
    end: String,
    n: usize,
) -> Result<Vec<query::MerchantSpend>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    let range = query::DateRange { start, end };
    query::top_merchants(&conn, &range, n).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_transactions(
    limit: usize,
    offset: usize,
    search: Option<String>,
    category: Option<String>,
    start: Option<String>,
    end: Option<String>,
) -> Result<Vec<query::TxnRow>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    query::recent_transactions(
        &conn,
        query::TxnFilter {
            limit,
            offset,
            search: search.as_deref(),
            category: category.as_deref(),
            start: start.as_deref(),
            end: end.as_deref(),
        },
    )
    .map_err(|e| e.to_string())
}

/// What one unit of each currency in use is worth in the reporting currency, for display only
#[derive(serde::Serialize)]
struct FxView {
    /// Reporting currency code
    reporting: String,
    /// Code to units of the reporting currency
    rates: std::collections::BTreeMap<String, f64>,
}

#[tauri::command]
fn get_fx_rates() -> Result<FxView, String> {
    let err = |e: fin_core::anyhow::Error| e.to_string();
    let conn = open()?;
    /* Best effort, stored rates are used when offline */
    let _ = fx::refresh(&conn);
    let date = today().format("%Y-%m-%d").to_string();
    let to = settings::reporting_currency(&conn).map_err(err)?;
    let mut view = FxView {
        reporting: to.to_string(),
        rates: Default::default(),
    };
    view.rates.insert(to.to_string(), 1.0);
    let Some(to_cad) = fx::rate_e8_to_cad(&conn, to.code(), &date).map_err(err)? else {
        return Ok(view);
    };
    let mut codes = fx::currencies_in_use(&conn).map_err(err)?;
    codes.insert("CAD".into());
    for c in codes {
        if let Some(r) = fx::rate_e8_to_cad(&conn, &c, &date).map_err(err)? {
            view.rates.insert(c, r as f64 / to_cad as f64);
        }
    }
    Ok(view)
}

/// App settings the UI needs
#[derive(serde::Serialize)]
struct SettingsView {
    /// Reporting currency code
    reporting_currency: String,
    /// Every supported ISO code
    currencies: Vec<&'static str>,
    /// Codes that can be used for reports
    reportable: Vec<&'static str>,
    /// Secret name to whether it is set
    secrets: std::collections::BTreeMap<&'static str, bool>,
}

#[tauri::command]
fn get_settings() -> Result<SettingsView, String> {
    load_dotenv();
    let conn = open()?;
    let currencies = fin_core::Currency::all();
    Ok(SettingsView {
        reporting_currency: settings::reporting_currency(&conn)
            .map_err(|e| e.to_string())?
            .to_string(),
        reportable: currencies
            .iter()
            .copied()
            .filter(|c| *c == "CAD" || fx::is_published(c))
            .collect(),
        currencies,
        secrets: secrets::USER_SECRETS
            .iter()
            .map(|n| (*n, matches!(secrets::get(n), Ok(Some(_)))))
            .collect(),
    })
}

#[tauri::command]
fn set_reporting_currency(code: String) -> Result<(), String> {
    let conn = open()?;
    settings::set_reporting_currency(&conn, &code).map_err(|e| e.to_string())?;
    let _ = fx::refresh(&conn);
    Ok(())
}

/// Save an API token to the credential store, an empty value removes it
#[tauri::command]
fn set_secret(name: String, value: String) -> Result<(), String> {
    if !secrets::USER_SECRETS.contains(&name.as_str()) {
        return Err(format!("unknown secret {name}"));
    }
    if value.trim().is_empty() {
        secrets::remove(&name)
    } else {
        secrets::set(&name, &value)
    }
    .map_err(|e| e.to_string())
}

// ── Category / transaction editing ───────────────────────────────────────────

#[tauri::command]
fn get_categories() -> Result<Vec<query::CategoryItem>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    query::list_categories(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_transaction_category(
    txn_id: i64,
    category_name: Option<String>,
) -> Result<classify::RunStats, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    query::set_transaction_category(&conn, txn_id, category_name.as_deref())
        .map_err(|e| e.to_string())
}

/// Uncategorized transactions grouped by merchant
#[tauri::command]
fn get_review_queue() -> Result<Vec<classify::ReviewGroup>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    classify::review_queue(&conn).map_err(|e| e.to_string())
}

/// Label every uncategorized row of one merchant
#[tauri::command]
fn label_merchant(merchant_key: String, category_name: String) -> Result<usize, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    classify::label_merchant(&conn, &merchant_key, &category_name).map_err(|e| e.to_string())
}

/// Merchants whose hand labels disagree
#[tauri::command]
fn get_inconsistent_merchants() -> Result<Vec<classify::InconsistentMerchant>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    classify::inconsistent_merchants(&conn).map_err(|e| e.to_string())
}

/// Known balances the ledger cannot explain (missing or duplicate transactions)
#[tauri::command]
fn get_reconciliation_gaps() -> Result<Vec<fin_core::balances::Gap>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    fin_core::balances::reconciliation_gaps(&conn).map_err(|e| e.to_string())
}

/// One-line sync result for the UI
fn sync_summary(conn: &db::Connection, inserted: usize, s: &classify::RunStats) -> String {
    /* Checks run after every sync, a failure there never fails the sync */
    let alerts = match alerts::run(conn, today(), true) {
        Ok(r) if !r.new.is_empty() => format!("  New alerts: {}", r.new.len()),
        Ok(_) => String::new(),
        Err(e) => format!("  Alert checks failed: {e}"),
    };
    format!(
        "Inserted: {inserted}  Auto-categorized: {}  Needs review: {}{alerts}",
        s.memory + s.source_map + s.learned + s.rules,
        s.uncategorized
    )
}

// ── Alerts commands ───────────────────────────────────────────────────────────

fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

/// Open and migrate the ledger, errors as strings for the UI
fn open() -> Result<db::Connection, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    Ok(conn)
}

/// Inbox, open alerts only unless `all`
#[tauri::command]
fn get_alerts(all: bool) -> Result<Vec<alerts::StoredAlert>, String> {
    alerts::inbox(&open()?, today(), all).map_err(|e| e.to_string())
}

/// Open alert count for the nav badge
#[tauri::command]
fn get_alert_count() -> Result<i64, String> {
    alerts::unread_count(&open()?, today()).map_err(|e| e.to_string())
}

/// Dismiss one alert, or all when id is null
#[tauri::command]
fn ack_alert(id: Option<i64>) -> Result<usize, String> {
    alerts::ack(&open()?, id).map_err(|e| e.to_string())
}

/// Hide an alert for some days
#[tauri::command]
fn snooze_alert(id: i64, days: i64) -> Result<usize, String> {
    let until = today() + chrono::Duration::days(days);
    alerts::snooze(&open()?, id, until).map_err(|e| e.to_string())
}

/// Run every check now, store and push new alerts
#[tauri::command]
fn run_alert_checks() -> Result<alerts::RunReport, String> {
    alerts::run(&open()?, today(), true).map_err(|e| e.to_string())
}

/// Every push channel
#[tauri::command]
fn get_alert_channels() -> Result<Vec<notify::Channel>, String> {
    notify::list_channels(&open()?).map_err(|e| e.to_string())
}

/// Add or update a push channel by name
#[tauri::command]
fn save_alert_channel(channel: notify::Channel) -> Result<(), String> {
    notify::save_channel(&open()?, &channel).map_err(|e| e.to_string())
}

/// Remove a push channel
#[tauri::command]
fn delete_alert_channel(name: String) -> Result<bool, String> {
    notify::remove_channel(&open()?, &name).map_err(|e| e.to_string())
}

/// Send a test message through a channel
#[tauri::command]
fn test_alert_channel(name: String) -> Result<(), String> {
    notify::test_channel(&open()?, &name).map_err(|e| e.to_string())
}

/// Alert thresholds
#[tauri::command]
fn get_alert_config() -> Result<AlertConfig, String> {
    AlertConfig::load(&open()?).map_err(|e| e.to_string())
}

/// Save alert thresholds
#[tauri::command]
fn set_alert_config(config: AlertConfig) -> Result<(), String> {
    config.save(&open()?).map_err(|e| e.to_string())
}

// ── Planning commands ─────────────────────────────────────────────────────────

#[tauri::command]
fn get_income_plans() -> Result<Vec<planning::IncomePlan>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    planning::list_plans(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn create_or_update_plan(plan: planning::IncomePlan) -> Result<planning::IncomePlan, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    planning::upsert_plan(&conn, &plan).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_income_plan(id: i64) -> Result<(), String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    planning::delete_plan(&conn, id).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_plan_expenses(plan_id: i64) -> Result<Vec<planning::PlanExpense>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    planning::get_plan_expenses(&conn, plan_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn upsert_plan_expense(
    plan_id: i64,
    category: String,
    amount_per_month_minor: i64,
    currency: String,
) -> Result<(), String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    planning::upsert_expense(&conn, plan_id, &category, amount_per_month_minor, &currency)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_plan_expense(plan_id: i64, category: String) -> Result<(), String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    planning::delete_expense(&conn, plan_id, &category).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_plan_summary(plan_id: i64) -> Result<planning::PlanSummary, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    let plan = planning::get_plan(&conn, plan_id).map_err(|e| e.to_string())?;
    let expenses = planning::get_plan_expenses(&conn, plan_id).map_err(|e| e.to_string())?;
    Ok(planning::calculate_summary(&plan, &expenses))
}

#[tauri::command]
fn get_plan_vs_actual(plan_id: i64) -> Result<Vec<planning::PlanVsActual>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    let plan = planning::get_plan(&conn, plan_id).map_err(|e| e.to_string())?;
    let expenses = planning::get_plan_expenses(&conn, plan_id).map_err(|e| e.to_string())?;
    planning::plan_vs_actual(&conn, &plan, &expenses).map_err(|e| e.to_string())
}

/// Plaid client id, secret and environment
fn plaid_creds() -> Result<(String, String, String), String> {
    let get = |n| secrets::require(n).map_err(|e| e.to_string());
    let env = std::env::var("PLAID_ENV").unwrap_or_else(|_| "production".into());
    Ok((
        get(secrets::PLAID_CLIENT_ID)?,
        get(secrets::PLAID_SECRET)?,
        env,
    ))
}

#[tauri::command]
fn plaid_create_link_token() -> Result<String, String> {
    load_dotenv();
    let (client_id, secret, env) = plaid_creds()?;
    importers::plaid::create_link_token(&client_id, &secret, &env).map_err(|e| e.to_string())
}

#[tauri::command]
fn plaid_exchange_token(public_token: String, institution: String) -> Result<String, String> {
    load_dotenv();
    let (client_id, secret, env) = plaid_creds()?;
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    importers::plaid::exchange_and_store(
        &conn,
        &client_id,
        &secret,
        &env,
        &public_token,
        &institution,
    )
    .map_err(|e| e.to_string())?;
    Ok(format!("Linked {institution}"))
}

#[tauri::command]
fn plaid_sync() -> Result<String, String> {
    load_dotenv();
    let (client_id, secret, env) = plaid_creds()?;
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    let r =
        importers::plaid::run_sync(&conn, &client_id, &secret, &env).map_err(|e| e.to_string())?;
    Ok(sync_summary(&conn, r.inserted, &r.stats))
}

#[tauri::command]
fn wise_sync(since: Option<String>) -> Result<String, String> {
    load_dotenv();
    let wise_token = secrets::require(secrets::WISE_TOKEN).map_err(|e| e.to_string())?;
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    let result = importers::wise::run_sync(&conn, &wise_token, since.as_deref())
        .map_err(|e| e.to_string())?;
    Ok(sync_summary(&conn, result.inserted, &result.stats))
}

#[tauri::command]
fn get_all_plan_summaries() -> Result<Vec<planning::PlanWithSummary>, String> {
    let conn = db::open(&db_path()).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    planning::all_plan_rows(&conn).map_err(|e| e.to_string())
}

/// Returns the resolved DB path and migration versions — use from devtools to diagnose path issues.
#[tauri::command]
fn get_db_info() -> Result<String, String> {
    let path = db_path();
    let conn = db::open(&path).map_err(|e| e.to_string())?;
    db::migrate(&conn).map_err(|e| e.to_string())?;
    let versions: String = {
        let mut stmt = conn
            .prepare("SELECT version FROM schema_migrations ORDER BY version")
            .map_err(|e| e.to_string())?;
        let vs: Vec<String> = stmt
            .query_map([], |r| r.get::<_, i64>(0))
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .map(|v| v.to_string())
            .collect();
        vs.join(", ")
    };
    Ok(format!("db={} versions=[{}]", path.display(), versions))
}

// ── App setup ─────────────────────────────────────────────────────────────────

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_spending_trend,
            get_net_worth_history,
            get_income_trend,
            get_db_info,
            get_all_plan_summaries,
            get_net_worth,
            plaid_create_link_token,
            plaid_exchange_token,
            plaid_sync,
            get_spending,
            get_spending_buckets,
            get_top_merchants,
            get_transactions,
            get_fx_rates,
            wise_sync,
            get_review_queue,
            label_merchant,
            get_inconsistent_merchants,
            get_reconciliation_gaps,
            get_settings,
            setup::get_accounts,
            setup::add_account,
            setup::set_account_balance,
            setup::set_account_details,
            setup::inspect_file,
            setup::preview_csv,
            setup::import_bytes,
            setup::get_category_tree,
            setup::add_category,
            setup::rename_category,
            setup::set_category_parent,
            setup::merge_category,
            setup::get_budgets,
            setup::set_budget,
            setup::get_budget_month,
            setup::backup_ledger,
            setup::export_ledger,
            setup::get_recurring,
            setup::get_cashflow,
            setup::get_forecast,
            setup::get_debts,
            setup::get_daily_stats,
            setup::get_fx_cost,
            setup::get_periods,
            setup::get_cities,
            setup::add_period,
            setup::remove_period,
            set_reporting_currency,
            set_secret,
            get_alerts,
            get_alert_count,
            ack_alert,
            snooze_alert,
            run_alert_checks,
            get_alert_channels,
            save_alert_channel,
            delete_alert_channel,
            test_alert_channel,
            get_alert_config,
            set_alert_config,
            get_categories,
            set_transaction_category,
            get_income_plans,
            create_or_update_plan,
            delete_income_plan,
            get_plan_expenses,
            upsert_plan_expense,
            delete_plan_expense,
            get_plan_summary,
            get_plan_vs_actual,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
