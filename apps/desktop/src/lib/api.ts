// Tauri IPC wrapper — falls back to mock data when running outside Tauri (npm run dev)
import type { NetWorth, CategorySpend, TxnRow, MerchantSpend, MonthlySpend, MonthlyIncome, NetWorthPoint, IncomePlan, PlanExpense, PlanSummary, PlanVsActual, ReviewGroup, StoredAlert, AlertChannel, AlertConfig, AlertRunReport, AppSettings, Account, Category, Budget, BudgetMonth, FileLook, CsvMapping, CsvPreview, Series, Cashflow, ForecastReport, Debt, DailyStats, FxCost, PeriodCost, CityCost } from './types.js';

export interface TxnQuery {
  limit: number;
  offset: number;
  search?: string;
  category?: string;
  start?: string;
  end?: string;
}

// Cache Tauri invoke to distinguish "not in Tauri" (use mock) from command errors (surface them).
type TauriInvoke = (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
let _tauri: TauriInvoke | null | undefined;

async function getTauri(): Promise<TauriInvoke | null> {
  if (_tauri !== undefined) return _tauri;
  try {
    const mod = await import('@tauri-apps/api/core');
    /* The package imports fine in a plain browser, only the app injects the internals */
    _tauri = '__TAURI_INTERNALS__' in window ? (mod.invoke as unknown as TauriInvoke) : null;
  } catch {
    _tauri = null;
  }
  return _tauri;
}

async function invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  const ti = await getTauri();
  if (!ti) return mockFallback<T>(cmd, args);
  return ti(cmd, args) as Promise<T>;
}

async function mockFallback<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  const mock = await import('./mock.js');
  switch (cmd) {
    case 'get_alerts':
      return mock.alerts as unknown as T;
    case 'get_alert_count':
      return mock.alerts.length as unknown as T;
    case 'get_alert_channels':
      return [] as unknown as T;
    case 'get_alert_config':
      return mock.alertConfig as unknown as T;
    case 'run_alert_checks':
      return { new: [], repeats: mock.alerts.length, errors: [], delivery: { sent: 0, failed: 0, last_error: null } } as unknown as T;
    case 'ack_alert':
    case 'snooze_alert':
    case 'save_alert_channel':
    case 'delete_alert_channel':
    case 'test_alert_channel':
    case 'set_alert_config':
      return undefined as unknown as T;
    case 'get_net_worth':
      return mock.netWorth as unknown as T;
    case 'get_spending_trend':
    case 'get_income_trend':
    case 'get_net_worth_history':
      return [] as unknown as T;
    case 'get_spending': {
      const key = String(args.start ?? '').slice(0, 7);
      return (mock.spending[key] ?? []) as unknown as T;
    }
    case 'get_transactions': {
      const cat = args.category as string | undefined;
      const data = cat
        ? mock.recentTxns.filter(t => t.category === cat)
        : mock.recentTxns;
      return data as unknown as T;
    }
    case 'get_fx_rates':
      return { reporting: 'CAD', rates: { CAD: 1, USD: 1.4257, EUR: 1.5734 } } as unknown as T;
    case 'get_db_info':
      return 'mock mode — not in Tauri' as unknown as T;
    case 'wise_sync':
    case 'plaid_sync':
      return 'Mock: sync unavailable in browser' as unknown as T;
    case 'plaid_create_link_token':
      return 'mock-link-token' as unknown as T;
    case 'plaid_exchange_token':
      return 'Mock: exchange unavailable in browser' as unknown as T;
    case 'get_categories':
      return [] as unknown as T;
    case 'set_transaction_category':
      return undefined as unknown as T;
    case 'get_review_queue':
      return [] as unknown as T;
    case 'label_merchant':
      return 0 as unknown as T;
    case 'get_all_plan_summaries':
      return [] as unknown as T;
    case 'get_income_plans':
      return [] as unknown as T;
    case 'create_or_update_plan':
      return args.plan as unknown as T;
    case 'delete_income_plan':
      return undefined as unknown as T;
    case 'get_plan_expenses':
      return [] as unknown as T;
    case 'upsert_plan_expense':
      return undefined as unknown as T;
    case 'delete_plan_expense':
      return undefined as unknown as T;
    case 'get_plan_summary':
      return zeroPlanSummary() as unknown as T;
    case 'get_plan_vs_actual':
      return [] as unknown as T;
    default:
      return (mock.byCommand[cmd] ?? []) as unknown as T;
  }
}

function zeroPlanSummary(): PlanSummary {
  return {
    currency: 'CAD',
    base_pay_minor: 0, ot_pay_minor: 0, housing_stipend_minor: 0,
    gross_excl_stipend_minor: 0, taxable_stipend_minor: 0, total_gross_minor: 0,
    federal_tax_minor: 0, state_tax_minor: 0, fica_tax_minor: 0, k401_deduction_minor: 0,
    total_deducted_minor: 0, net_takehome_minor: 0, total_expenses_minor: 0,
    net_savings_minor: 0, savings_per_week_minor: 0, savings_per_month_minor: 0,
    tuition_and_fees_minor: 0,
  };
}

// ── Public API ────────────────────────────────────────────────────────────────

export function getNetWorth(date?: string): Promise<NetWorth> {
  return invoke<NetWorth>('get_net_worth', date ? { date } : {});
}

export function getSpending(start: string, end: string): Promise<CategorySpend[]> {
  return invoke<CategorySpend[]>('get_spending', { start, end });
}

export function getSpendingTrend(start: string, end: string): Promise<MonthlySpend[]> {
  return invoke<MonthlySpend[]>('get_spending_trend', { start, end });
}

export function getIncomeTrend(start: string, end: string): Promise<MonthlyIncome[]> {
  return invoke<MonthlyIncome[]>('get_income_trend', { start, end });
}

export function getNetWorthHistory(start: string, end: string): Promise<NetWorthPoint[]> {
  return invoke<NetWorthPoint[]>('get_net_worth_history', { start, end });
}


export function getTransactions(q: TxnQuery): Promise<TxnRow[]> {
  return invoke<TxnRow[]>('get_transactions', {
    limit: q.limit,
    offset: q.offset,
    search: q.search ?? null,
    category: q.category ?? null,
    start: q.start ?? null,
    end: q.end ?? null,
  });
}

export function getTopMerchants(start: string, end: string, n: number): Promise<MerchantSpend[]> {
  return invoke<MerchantSpend[]>('get_top_merchants', { start, end, n });
}

export function wiseSync(since?: string): Promise<string> {
  return invoke<string>('wise_sync', { since: since ?? null });
}

export function plaidCreateLinkToken(): Promise<string> {
  return invoke<string>('plaid_create_link_token');
}

export function plaidExchangeToken(publicToken: string, institution: string): Promise<string> {
  return invoke<string>('plaid_exchange_token', { publicToken, institution });
}

export function plaidSync(): Promise<string> {
  return invoke<string>('plaid_sync');
}

export function getDbInfo(): Promise<string> {
  return invoke<string>('get_db_info');
}

/** Today's rates, 1 unit of a code = rates[code] units of the reporting currency */
export interface FxRates { reporting: string; rates: Record<string, number>; }

export function getFxRates(): Promise<FxRates> {
  return invoke<FxRates>('get_fx_rates');
}

// ── Category / transaction editing ───────────────────────────────────────────

export interface CategoryItem { id: number; name: string; kind: string; }

export function getCategories(): Promise<CategoryItem[]> {
  return invoke<CategoryItem[]>('get_categories');
}

export function setTransactionCategory(txnId: number, categoryName: string | null): Promise<void> {
  return invoke<void>('set_transaction_category', { txnId, categoryName });
}

/** Uncategorized transactions grouped by merchant, biggest groups first */
export function getReviewQueue(): Promise<ReviewGroup[]> {
  return invoke<ReviewGroup[]>('get_review_queue');
}

/** Label every uncategorized row of a merchant, returns rows labeled */
export function labelMerchant(merchantKey: string, categoryName: string): Promise<number> {
  return invoke<number>('label_merchant', { merchantKey, categoryName });
}

// ── Planning API ──────────────────────────────────────────────────────────────

export interface PlanWithSummary { plan: IncomePlan; summary: PlanSummary; }

export function getAllPlanSummaries(): Promise<PlanWithSummary[]> {
  return invoke<PlanWithSummary[]>('get_all_plan_summaries');
}

export function getIncomePlans(): Promise<IncomePlan[]> {
  return invoke<IncomePlan[]>('get_income_plans');
}

export function createOrUpdatePlan(plan: IncomePlan): Promise<IncomePlan> {
  return invoke<IncomePlan>('create_or_update_plan', { plan });
}

export function deleteIncomePlan(id: number): Promise<void> {
  return invoke<void>('delete_income_plan', { id });
}

export function getPlanExpenses(planId: number): Promise<PlanExpense[]> {
  return invoke<PlanExpense[]>('get_plan_expenses', { planId });
}

export function upsertPlanExpense(
  planId: number,
  category: string,
  amountPerMonthMinor: number,
  currency: string,
): Promise<void> {
  return invoke<void>('upsert_plan_expense', { planId, category, amountPerMonthMinor, currency });
}

export function deletePlanExpense(planId: number, category: string): Promise<void> {
  return invoke<void>('delete_plan_expense', { planId, category });
}

export function getPlanSummary(planId: number): Promise<PlanSummary> {
  return invoke<PlanSummary>('get_plan_summary', { planId });
}

export function getPlanVsActual(planId: number): Promise<PlanVsActual[]> {
  return invoke<PlanVsActual[]>('get_plan_vs_actual', { planId });
}

// ── Helpers ───────────────────────────────────────────────────────────────────

// ── Alerts ──────────────────────────────────────────────────────────────────

export function getAlerts(all = false): Promise<StoredAlert[]> {
  return invoke<StoredAlert[]>('get_alerts', { all });
}

export function getAlertCount(): Promise<number> {
  return invoke<number>('get_alert_count');
}

/** Dismiss one alert, or every open one when id is null */
export function ackAlert(id: number | null): Promise<number> {
  return invoke<number>('ack_alert', { id });
}

export function snoozeAlert(id: number, days: number): Promise<number> {
  return invoke<number>('snooze_alert', { id, days });
}

export function runAlertChecks(): Promise<AlertRunReport> {
  return invoke<AlertRunReport>('run_alert_checks');
}

export function getAlertChannels(): Promise<AlertChannel[]> {
  return invoke<AlertChannel[]>('get_alert_channels');
}

export function saveAlertChannel(channel: AlertChannel): Promise<void> {
  return invoke<void>('save_alert_channel', { channel });
}

export function deleteAlertChannel(name: string): Promise<boolean> {
  return invoke<boolean>('delete_alert_channel', { name });
}

export function testAlertChannel(name: string): Promise<void> {
  return invoke<void>('test_alert_channel', { name });
}

export function getAlertConfig(): Promise<AlertConfig> {
  return invoke<AlertConfig>('get_alert_config');
}

export function setAlertConfig(config: AlertConfig): Promise<void> {
  return invoke<void>('set_alert_config', { config });
}

/** Tell the nav badge the inbox changed */
export function alertsChanged(): void {
  window.dispatchEvent(new Event('alerts-changed'));
}

// ── Setup and analysis, see src-tauri/src/setup.rs ───────────────────────────

export function getSettings(): Promise<AppSettings> {
  return invoke<AppSettings>('get_settings');
}

export function setReportingCurrency(code: string): Promise<void> {
  return invoke<void>('set_reporting_currency', { code });
}

export function setSecret(name: string, value: string): Promise<void> {
  return invoke<void>('set_secret', { name, value });
}

export function getAccounts(): Promise<Account[]> {
  return invoke<Account[]>('get_accounts');
}

export function addAccount(account: { name: string; institution: string; kind: string; currency: string }): Promise<number> {
  return invoke<number>('add_account', { account });
}

export function setAccountBalance(id: number, date: string, amount: string): Promise<void> {
  return invoke<void>('set_account_balance', { id, date, amount });
}

export function setAccountDetails(id: number, openedOn: string | null, interestRateBps: number | null, archived: boolean): Promise<void> {
  return invoke<void>('set_account_details', { id, openedOn, interestRateBps, archived });
}

export function inspectFile(bytes: number[], currencyCode: string): Promise<FileLook> {
  return invoke<FileLook>('inspect_file', { bytes, currencyCode });
}

export function previewCsv(bytes: number[], mapping: CsvMapping): Promise<CsvPreview> {
  return invoke<CsvPreview>('preview_csv', { bytes, mapping });
}

export function importBytes(accountId: number, filename: string, bytes: number[], mapping: CsvMapping | null, profileName: string | null): Promise<string> {
  return invoke<string>('import_bytes', { accountId, filename, bytes, mapping, profileName });
}

export function getCategoryTree(): Promise<Category[]> {
  return invoke<Category[]>('get_category_tree');
}

export function addCategory(name: string, kind: string): Promise<void> {
  return invoke<void>('add_category', { name, kind });
}

export function renameCategory(from: string, to: string): Promise<void> {
  return invoke<void>('rename_category', { from, to });
}

export function setCategoryParent(name: string, parent: string | null): Promise<void> {
  return invoke<void>('set_category_parent', { name, parent });
}

export function mergeCategory(from: string, into: string): Promise<void> {
  return invoke<void>('merge_category', { from, into });
}

export function getBudgets(): Promise<Budget[]> {
  return invoke<Budget[]>('get_budgets');
}

export function setBudget(category: string, amount: string, currency: string): Promise<void> {
  return invoke<void>('set_budget', { category, amount, currency });
}

export function getBudgetMonth(): Promise<BudgetMonth> {
  return invoke<BudgetMonth>('get_budget_month');
}

export function backupLedger(): Promise<string> {
  return invoke<string>('backup_ledger');
}

export function exportLedger(): Promise<string> {
  return invoke<string>('export_ledger');
}

export function getRecurring(): Promise<Series[]> {
  return invoke<Series[]>('get_recurring');
}

export function getCashflow(): Promise<Cashflow> {
  return invoke<Cashflow>('get_cashflow');
}

export function getForecast(): Promise<ForecastReport> {
  return invoke<ForecastReport>('get_forecast');
}

export function getDebts(paymentMinor: number): Promise<Debt[]> {
  return invoke<Debt[]>('get_debts', { paymentMinor });
}

export function getDailyStats(): Promise<DailyStats | null> {
  return invoke<DailyStats | null>('get_daily_stats');
}

export function getFxCost(): Promise<FxCost> {
  return invoke<FxCost>('get_fx_cost');
}

export function getPeriods(): Promise<PeriodCost[]> {
  return invoke<PeriodCost[]>('get_periods');
}

export function getCities(): Promise<CityCost[]> {
  return invoke<CityCost[]>('get_cities');
}

export function addPeriod(name: string, start: string, end: string, kind: string): Promise<number> {
  return invoke<number>('add_period', { name, start, end, kind });
}

export function removePeriod(id: number): Promise<void> {
  return invoke<void>('remove_period', { id });
}

export function monthRange(year: number, month: number): { start: string; end: string } {
  const y = String(year);
  const m = String(month).padStart(2, '0');
  const last = new Date(year, month, 0).getDate();
  return { start: `${y}-${m}-01`, end: `${y}-${m}-${last}` };
}

export function allTimeRange(): { start: string; end: string } {
  return { start: '2000-01-01', end: '2099-12-31' };
}
