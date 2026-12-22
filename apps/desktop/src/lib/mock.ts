// Dev-only mock data matching the Rust query types. Amounts in minor units (cents).
import type { NetWorth, CategorySpend, TxnRow, StoredAlert, AlertConfig } from './types.js';

export const netWorth: NetWorth = {
  accounts: [
    { name: 'US Chequing', kind: 'chequing', currency: 'USD', balance_native: 100000, balance_report: 140000, fx_missing: false, coverage: 'known', coverage_start: '2026-01-01' },
    { name: 'Travel EUR', kind: 'savings', currency: 'EUR', balance_native: 50000, balance_report: 80000, fx_missing: false, coverage: 'known', coverage_start: '2026-01-01' },
    { name: 'Credit Card', kind: 'credit_card', currency: 'CAD', balance_native: -20000, balance_report: -20000, fx_missing: false, coverage: 'known', coverage_start: '2026-01-01' },
    { name: 'Everyday', kind: 'chequing', currency: 'CAD', balance_native: 300000, balance_report: 300000, fx_missing: false, coverage: 'known', coverage_start: '2026-01-01' },
    { name: 'Student Loan', kind: 'loan', currency: 'CAD', balance_native: -1000000, balance_report: -1000000, fx_missing: false, coverage: 'known', coverage_start: '2026-01-01' },
  ],
  assets_report: 520000,
  liabilities_report: -1020000,
  net_worth_report: -500000,
  as_of: '2026-12-19',
  unconverted_currencies: [],
  partial: false,
};

export const spending: Record<string, CategorySpend[]> = {
  '2026-11': [
    { category: 'Restaurants',   amount_report_minor: 28700, tx_count: 12, has_missing_fx: false },
    { category: 'Transport',     amount_report_minor: 14500, tx_count:  6, has_missing_fx: false },
    { category: 'Shopping',      amount_report_minor: 12500, tx_count:  4, has_missing_fx: false },
    { category: 'Groceries',     amount_report_minor:  9100, tx_count:  3, has_missing_fx: false },
    { category: 'Health',        amount_report_minor:  8200, tx_count:  2, has_missing_fx: false },
    { category: 'Subscriptions', amount_report_minor:  2400, tx_count:  2, has_missing_fx: false },
    { category: 'Other',         amount_report_minor: 14300, tx_count:  7, has_missing_fx: false },
  ],
  '2026-10': [
    { category: 'Restaurants',   amount_report_minor: 31000, tx_count: 14, has_missing_fx: false },
    { category: 'Rent',          amount_report_minor: 62200, tx_count:  1, has_missing_fx: false },
    { category: 'Transport',     amount_report_minor:  8800, tx_count:  5, has_missing_fx: false },
    { category: 'Shopping',      amount_report_minor:  5200, tx_count:  3, has_missing_fx: false },
  ],
  '2026-09': [
    { category: 'Travel',        amount_report_minor: 82000, tx_count:  8, has_missing_fx: false },
    { category: 'Restaurants',   amount_report_minor: 24500, tx_count: 10, has_missing_fx: false },
    { category: 'Transport',     amount_report_minor: 19500, tx_count:  7, has_missing_fx: false },
    { category: 'Shopping',      amount_report_minor: 19800, tx_count:  5, has_missing_fx: false },
    { category: 'Other',         amount_report_minor: 11000, tx_count:  4, has_missing_fx: false },
  ],
};

export const recentTxns: TxnRow[] = [
  { id: 1, posted_date: '2026-11-13', description_raw: 'Card transaction · Metro',     amount_minor:   -300, currency: 'EUR', category: 'Transport',   account_name: 'Travel EUR',      transfer_group_id: null, category_source: null, category_confidence: null, suggested_category: null, merchant: null },
  { id: 2, posted_date: '2026-11-12', description_raw: 'Card transaction · Corner Cafe', amount_minor:   -700, currency: 'EUR', category: 'Restaurants', account_name: 'Travel EUR',      transfer_group_id: null, category_source: null, category_confidence: null, suggested_category: null, merchant: null },
  { id: 3, posted_date: '2026-11-12', description_raw: 'Brokerage transfer',            amount_minor: -50000, currency: 'CAD', category: 'Investment',  account_name: 'Everyday', transfer_group_id: null, category_source: null, category_confidence: null, suggested_category: null, merchant: null },
  { id: 4, posted_date: '2026-11-10', description_raw: 'Card transaction · Clothes Shop',         amount_minor:   -400, currency: 'EUR', category: 'Shopping',    account_name: 'Travel EUR',      transfer_group_id: null, category_source: null, category_confidence: null, suggested_category: null, merchant: null },
  { id: 5, posted_date: '2026-11-04', description_raw: 'CASH WITHDRAWAL',        amount_minor: -10000, currency: 'USD', category: 'Fees',        account_name: 'US Chequing',       transfer_group_id: null, category_source: null, category_confidence: null, suggested_category: null, merchant: null },
];

export const alerts: StoredAlert[] = [
  { id: 2, kind: 'budget_pace', severity: 'warn', title: "Restaurants is over this month's budget",
    body: 'Spent CAD 260.00 of CAD 250.00 on Restaurants in December, 12 days left.',
    data: {}, created_at: '2026-12-19 09:00:00', acked_at: null, snoozed_until: null },
  { id: 1, kind: 'stale_account', severity: 'info', title: "Everyday hasn't synced in 36 days",
    body: 'Last import was 2026-11-13.', data: {}, created_at: '2026-12-19 09:00:00',
    acked_at: null, snoozed_until: null },
];

export const alertConfig: AlertConfig = {
  disabled: [], lookback_days: 14, budget_warn_pct: 80, budget_ignore: ['Rent'], low_balance: {},
  runway_months: 3, unusual_z: 3.5, unusual_min_report: 5000, duplicate_min_report: 1000, unusual_min_history: 10,
  stale_days: 10, review_backlog: 15,
};

const account = (id: number, name: string, institution: string, kind: string, currency: string, balance_minor: number | null, tx_count: number) =>
  ({ id, name, institution, kind, currency, archived: false, opened_on: null, interest_rate_bps: null, tx_count, last_import: tx_count ? '2026-12-18' : null, balance_minor, balance_date: null });

const category = (id: number, name: string, kind: string, tx_count: number, parent: string | null = null) =>
  ({ id, name, kind, parent, tx_count, protected: name === 'Transfer' });

/** Canned answers for the Setup and Analysis commands */
export const byCommand: Record<string, unknown> = {
  get_settings: {
    reporting_currency: 'CAD', currencies: ['CAD', 'EUR', 'GBP', 'JPY', 'USD'], reportable: ['CAD', 'EUR', 'GBP', 'JPY', 'USD'],
    secrets: { WISE_API_TOKEN: true, PLAID_CLIENT_ID: false, PLAID_SECRET: false },
  },
  get_accounts: [
    account(1, 'Everyday', 'First Bank', 'chequing', 'CAD', 300000, 312),
    account(2, 'Travel card', 'Wise', 'savings', 'EUR', 50000, 258),
    account(3, 'Student loan', 'Province', 'loan', 'CAD', -1000000, 0),
  ],
  get_category_tree: [
    category(1, 'Food', 'expense', 0), category(2, 'Groceries', 'expense', 84, 'Food'), category(3, 'Restaurants', 'expense', 163, 'Food'),
    category(4, 'Rent', 'expense', 9), category(5, 'Income', 'income', 22), category(6, 'Transfer', 'transfer', 74),
  ],
  get_budgets: [{ category: 'Food', amount_minor: 45000, currency: 'CAD' }],
  inspect_file: {
    connector: null,
    inspection: {
      columns: ['Date', 'Description', 'Withdrawals', 'Deposits', 'Balance'], sample: [], date_formats: ['%m/%d/%Y', '%d/%m/%Y'], date_ambiguous: true,
      mapping: {
        delimiter: ',', skip_lines: 0, has_header: true, header: ['Date', 'Description', 'Withdrawals', 'Deposits', 'Balance'], date: 0, date_format: '%m/%d/%Y',
        amount: { mode: 'debit_credit', debit: 2, credit: 3 }, decimal_comma: false, description: [1], balance: 4, category: null, external_id: null, currency: 'CAD',
      },
    },
  },
  preview_csv: {
    rows: [{ date: '2026-11-02', amount_minor: 250000, description: 'PAYROLL' }, { date: '2026-11-03', amount_minor: -450, description: 'CORNER CAFE' }],
    count: 2, skipped: 0, total_in: 250000, total_out: -450, errors: [],
  },
  import_bytes: 'Inserted: 2  Auto-categorized: 1  Needs review: 1',
  backup_ledger: 'data/backups/fin-20261219-120000.db',
  export_ledger: 'data/backups/transactions-20261219-120000.csv',
  get_budget_month: {
    month: '2026-12', day: 19, days_in_month: 31,
    lines: [
      { category: 'Food', budget_minor: 45000, spent_minor: 51200, pct: 113, projected_minor: 83500, source: 'standing budget' },
      { category: 'Transport', budget_minor: 9000, spent_minor: 4100, pct: 45, projected_minor: 6690, source: 'Autumn term' },
    ],
  },
  get_recurring: [
    { merchant: 'Gym', category: 'Health', cadence: 'monthly', count: 5, last_date: '2026-12-01', next_date: '2027-01-01', currency: 'EUR', amount_minor: 2499, yearly_report_minor: 47180, active: true },
    { merchant: 'Music', category: 'Subscriptions', cadence: 'monthly', count: 4, last_date: '2026-06-01', next_date: null, currency: 'CAD', amount_minor: 1199, yearly_report_minor: 14388, active: false },
  ],
  get_cashflow: { months: [], burn_minor: 200000, burn_mean_minor: 300000, burn_months: 6, liquid_minor: 600000, runway_tenths: 28, savings_rate_bps: 2000 },
  get_forecast: {
    current: { month: '2026-12', spent_minor: 140000, days_left: 12, bills: [{ merchant: 'Gym', date: '2026-12-28', amount_minor: 3930 }], low_minor: 185000, mid_minor: 232000, high_minor: 310000, pool_days: 90 },
    backtest: [
      { month: '2026-09', low_minor: 150000, mid_minor: 200000, high_minor: 290000, actual_minor: 480000, hit: false },
      { month: '2026-10', low_minor: 160000, mid_minor: 210000, high_minor: 420000, actual_minor: 222000, hit: true },
      { month: '2026-11', low_minor: 170000, mid_minor: 230000, high_minor: 390000, actual_minor: 205000, hit: true },
    ],
  },
  get_debts: [{ account: 'Student loan', currency: 'CAD', owed_minor: 1000000, interest_rate_bps: null, payoff: { months: 20, date: '2028-08-19', interest_minor: 0 } }],
  get_daily_stats: {
    days: 365, zero_days: 120, mean_minor: 9800, median_minor: 1900, p90_minor: 15400, top_tenth_pct: 78,
    worst: [{ date: '2026-09-03', amount_minor: 310000, top_merchant: 'University' }, { date: '2026-10-11', amount_minor: 82000, top_merchant: 'Airline' }],
    weekend: { accounts: ['Travel card'], days: 121, weekday_median_minor: 3700, weekend_median_minor: 1600, p_pct: 10 },
  },
  get_fx_cost: { routes: [
    { route: 'First Bank to US Bank', count: 5, volume_minor: 900000, cost_minor: 26100, cost_bps: 290 },
    { route: 'Wise', count: 17, volume_minor: 1100000, cost_minor: 3300, cost_bps: 30 },
  ] },
  get_periods: [{ period: { id: 1, name: 'Autumn term', start_date: '2026-09-01', end_date: '2026-12-20', kind: 'term' }, days: 110, total_minor: 880000, per_day_minor: 8000, per_day_no_rent_minor: 4700, top: [['Rent', 3300], ['Restaurants', 1500]] }],
  get_cities: [{ city: 'MADRID', days: 53, total_minor: 100000, median_day_minor: 2000 }, { city: 'TORONTO', days: 16, total_minor: 40000, median_day_minor: 2500 }],
};
