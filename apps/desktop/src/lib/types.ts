// Mirror of Rust query.rs structs (amounts in minor units = cents)

export interface AccountBalance {
  name: string;
  kind: string;
  currency: string;
  balance_native: number;  // minor units, native currency
  balance_report: number;     // minor units, reporting currency
  fx_missing: boolean;
  /** known, or extrapolated (before our first data, earliest balance held flat) */
  coverage: 'known' | 'extrapolated' | 'not_open';
  coverage_start: string | null;
}

export interface NetWorth {
  accounts: AccountBalance[];
  assets_report: number;
  liabilities_report: number;
  net_worth_report: number;
  as_of: string;
  unconverted_currencies: string[];
  /** True when any account is extrapolated, the total is a best guess */
  partial: boolean;
}

export interface CategorySpend {
  category: string;
  amount_report_minor: number;
  tx_count: number;
  has_missing_fx: boolean;
}

export interface BucketSpend {
  bucket: string;
  amount_report_minor: number;
}

export interface MonthlySpend {
  month: string;           // "YYYY-MM"
  category: string;
  amount_report_minor: number;
  tx_count: number;
}

export interface NetWorthPoint {
  snapshot_date: string;
  assets_report_minor: number;
  liabilities_report_minor: number;
  net_worth_report_minor: number;
  /** True when any account is extrapolated at this date */
  partial: boolean;
}

export interface MonthlyIncome {
  month: string;           // "YYYY-MM"
  amount_report_minor: number;
  tx_count: number;
}


export interface MerchantSpend {
  description: string;
  amount_report_minor: number;
  visit_count: number;
}

export interface TxnRow {
  id: number;
  posted_date: string;
  description_raw: string;
  amount_minor: number;
  currency: string;
  category: string | null;
  account_name: string;
  transfer_group_id: number | null;
  /** How the category was decided (override, rule, memory, source_map, learned, transfer, refund) */
  category_source: string | null;
  /** Model or memory confidence in [0, 1] */
  category_confidence: number | null;
  /** Below-threshold suggestion for an uncategorized row */
  suggested_category: string | null;
  /** Cleaned merchant name from the connector */
  merchant: string | null;
}

/** Uncategorized rows of one merchant, reviewed as a single item */
export interface ReviewGroup {
  merchant_key: string;
  sample_description: string;
  tx_count: number;
  first_date: string;
  last_date: string;
  accounts: string;
  source_category: string | null;
  suggested_category: string | null;
  confidence: number | null;
  txn_ids: number[];
}

// ── Planning ──────────────────────────────────────────────────────────────────

export interface IncomePlan {
  id: number;
  label: string;
  employer: string;
  plan_type: 'internship' | 'fulltime' | 'school';
  start_date: string;
  end_date: string | null;
  pay_type: 'hourly' | 'salary' | 'stipend';
  rate_minor: number;
  currency: string;
  hours_per_week: number;
  total_weeks: number | null;
  ot_hours_per_week: number;
  housing_stipend_minor: number;
  housing_stipend_taxable: boolean;
  federal_tax_bps: number;
  state_tax_bps: number;
  fica_exempt: boolean;
  k401_bps: number;
  tuition_minor: number;
  fees_minor: number;
}

export interface PlanExpense {
  id: number;
  plan_id: number;
  category: string;
  amount_per_month_minor: number;
  currency: string;
}

export interface PlanSummary {
  currency: string;
  base_pay_minor: number;
  ot_pay_minor: number;
  housing_stipend_minor: number;
  gross_excl_stipend_minor: number;
  taxable_stipend_minor: number;
  total_gross_minor: number;
  federal_tax_minor: number;
  state_tax_minor: number;
  fica_tax_minor: number;
  k401_deduction_minor: number;
  total_deducted_minor: number;
  net_takehome_minor: number;
  total_expenses_minor: number;
  net_savings_minor: number;
  savings_per_week_minor: number;
  savings_per_month_minor: number;
  tuition_and_fees_minor: number;
}

export interface PlanVsActual {
  category: string;
  planned_per_month_minor: number;
  planned_currency: string;
  actual_per_month_report_minor: number;
  months_elapsed: number;
}

// ── Alerts ─────────────────────────────────────────────────────────────────

export type Severity = 'info' | 'warn' | 'critical';

/** One inbox entry, title is push-safe (no amounts), body has the detail */
export interface StoredAlert {
  id: number;
  kind: string;
  severity: Severity;
  title: string;
  body: string;
  data: Record<string, unknown>;
  created_at: string;
  acked_at: string | null;
  snoozed_until: string | null;
}

/** Push channel, config holds url plus token (ntfy) or format (webhook) */
export interface AlertChannel {
  id: number;
  name: string;
  kind: 'ntfy' | 'webhook';
  config: { url: string; token?: string | null; format?: string | null };
  min_severity: Severity;
  detail: 'title' | 'full';
  enabled: boolean;
}

/** Alert thresholds, see crates/core/src/alerts/config.rs */
export interface AlertConfig {
  disabled: string[];
  lookback_days: number;
  budget_warn_pct: number;
  budget_ignore: string[];
  low_balance: Record<string, number>;
  runway_months: number;
  unusual_z: number;
  unusual_min_report: number;
  duplicate_min_report: number;
  unusual_min_history: number;
  stale_days: number;
  review_backlog: number;
}

export interface AlertRunReport {
  new: StoredAlert[];
  repeats: number;
  errors: [string, string][];
  delivery: { sent: number; failed: number; last_error: string | null };
}

// ── Setup ──────────────────────────────────────────────────────────────────

/** Reporting currency, supported codes and which tokens are set */
export interface AppSettings {
  reporting_currency: string;
  currencies: string[];
  reportable: string[];
  secrets: Record<string, boolean>;
}

export interface Account {
  id: number;
  name: string;
  institution: string;
  kind: string;
  currency: string;
  archived: boolean;
  opened_on: string | null;
  interest_rate_bps: number | null;
  tx_count: number;
  last_import: string | null;
  balance_minor: number | null;
  balance_date: string | null;
}

export interface Category {
  id: number;
  name: string;
  kind: string;
  parent: string | null;
  tx_count: number;
  /** Transfer, which matching depends on */
  protected: boolean;
}

export interface Budget { category: string; amount_minor: number; currency: string; }

export type AmountMapping =
  | { mode: 'single'; column: number; out_positive: boolean }
  | { mode: 'debit_credit'; debit: number; credit: number }
  | { mode: 'type_column'; amount: number; kind: number; out_value: string };

/** Column layout of a bank's CSV, mirrors importers::csv_generic::Mapping */
export interface CsvMapping {
  delimiter: string;
  skip_lines: number;
  has_header: boolean;
  header: string[];
  date: number;
  date_format: string;
  amount: AmountMapping;
  decimal_comma: boolean;
  description: number[];
  balance: number | null;
  category: number | null;
  external_id: number | null;
  currency: string;
}

export interface CsvInspection {
  columns: string[];
  sample: string[][];
  mapping: CsvMapping | null;
  date_formats: string[];
  date_ambiguous: boolean;
}

export interface FileLook { connector: string | null; inspection: CsvInspection | null; }

export interface CsvPreview {
  rows: { date: string; amount_minor: number; description: string }[];
  count: number;
  skipped: number;
  total_in: number;
  total_out: number;
  errors: string[];
}

// ── Analysis ───────────────────────────────────────────────────────────────

export interface Series {
  merchant: string;
  category: string | null;
  cadence: string;
  count: number;
  last_date: string;
  next_date: string | null;
  currency: string;
  amount_minor: number;
  yearly_report_minor: number;
  active: boolean;
}

export interface Cashflow {
  months: { month: string; income_minor: number; spend_minor: number; saved_minor: number; savings_rate_bps: number | null; complete: boolean }[];
  burn_minor: number;
  burn_mean_minor: number;
  burn_months: number;
  liquid_minor: number;
  runway_tenths: number | null;
  savings_rate_bps: number | null;
}

export interface ForecastReport {
  current: {
    month: string; spent_minor: number; days_left: number;
    bills: { merchant: string; date: string; amount_minor: number }[];
    low_minor: number; mid_minor: number; high_minor: number; pool_days: number;
  } | null;
  backtest: { month: string; low_minor: number; mid_minor: number; high_minor: number; actual_minor: number; hit: boolean }[];
}

export interface Debt {
  account: string;
  currency: string;
  owed_minor: number;
  interest_rate_bps: number | null;
  payoff: { months: number; date: string; interest_minor: number } | null;
}

export interface DailyStats {
  days: number;
  zero_days: number;
  mean_minor: number;
  median_minor: number;
  p90_minor: number;
  top_tenth_pct: number;
  worst: { date: string; amount_minor: number; top_merchant: string }[];
  weekend: { accounts: string[]; days: number; weekday_median_minor: number; weekend_median_minor: number; p_pct: number } | null;
}

export interface FxCost {
  routes: { route: string; count: number; volume_minor: number; cost_minor: number; cost_bps: number }[];
}

export interface PeriodCost {
  period: { id: number; name: string; start_date: string; end_date: string; kind: string };
  days: number;
  total_minor: number;
  per_day_minor: number;
  per_day_no_rent_minor: number;
  top: [string, number][];
}

export interface CityCost { city: string; days: number; total_minor: number; median_day_minor: number; }

export interface BudgetMonth {
  month: string;
  day: number;
  days_in_month: number;
  lines: { category: string; budget_minor: number; spent_minor: number; pct: number; projected_minor: number | null; source: string }[];
}
