# PLAN.md — fin

Supported sources:
- CIBC Canada, chequing and credit card (CAD), CSV export
- CIBC US checking (USD), CSV export
- Wise multi-currency, API
- Manual balances for brokerages and loans
- Any other bank must be addable as a new connector only

Each phase ends with: tests green, clippy clean, a short report of what was built + any open questions. Then stop.

---

## Phase 0 — Scaffold

- Cargo workspace per CLAUDE.md layout; `.gitignore` covering `data/`, `*.db`, `*.sqlite`, `imports/`, `.env`, `target/`.
- `git init`, first commit.
- `fin` CLI skeleton (clap) with subcommands stubbed: `init`, `import`, `rebuild`, `reconcile`, `report`, `demo`.
- Config: DB path defaults to `data/fin.db`, overridable by `FIN_DB` env var.

**Done when:** `cargo run -p cli -- --help` shows all subcommands; `fin init` creates an empty DB with migrations applied.

## Phase 1 — Core schema + Money

Migration `0001_init.sql`:

| table | key columns |
|---|---|
| `raw_imports` | id, connector, account_id, filename, sha256 UNIQUE, bytes BLOB, imported_at |
| `raw_rows` | id, raw_import_id, row_index, payload JSON |
| `accounts` | id, name, institution, kind (`chequing`/`savings`/`credit_card`/`investment`/`loan`/`cash`), currency, archived |
| `transactions` | id, account_id, raw_row_id, posted_date, amount_minor, currency, description_raw, merchant, category_id NULL, transfer_group_id NULL, fingerprint; UNIQUE(account_id, fingerprint) |
| `splits` | id, transaction_id, category_id, amount_minor (sum must equal parent) |
| `categories` | id, name, parent_id NULL, kind (`expense`/`income`/`transfer`) |
| `rules` | id, priority, field, match_type (`contains`/`regex`/`exact`), pattern, category_id, enabled |
| `tags`, `transaction_tags` | tag id/name; many-to-many |
| `periods` | id, name, start_date, end_date, kind (`term`/`coop`/`trip`/`custom`) |
| `balance_snapshots` | account_id, date, balance_minor, source (`reported`/`computed`/`manual`) |
| `fx_rates` | date, base, quote, rate_e8 INTEGER; PK(date, base, quote) |
| `income_plans` | id, label, employer, start_date, end_date, pay_type (`hourly`/`salary`/`stipend`), rate_minor, currency, hours_per_week NULL, effective_tax_bps, living_cost_weekly_minor NULL |

Rust side in `crates/core`:
- `Money { amount_minor: i64, currency: Currency }` with checked add/sub, Display, parse-from-decimal-string. Property tests.
- Repository functions for each table (plain rusqlite, no ORM).
- Seed default categories (Rent, Groceries, Restaurants, Transport, Travel, Subscriptions, Shopping, Health, Education, Fees, Income, Transfer, Other).

**Done when:** migrations apply on a fresh DB; Money tests (incl. proptest round-trips) pass.

## Phase 2 — Import pipeline + CIBC Canada  ⚠ needs fixtures from owner

**Before coding:** ask the owner for anonymized CIBC exports (chequing CSV + credit card CSV, ~20 rows each)
placed in `fixtures/cibc_ca/`. Derive the format from them — do not assume headers or column order.

- `Connector` trait in `crates/importers`: `id()`, `detect(bytes) -> bool`, `parse(bytes) -> Vec<RawRow>`,
  `normalize(RawRow) -> NewTransaction`.
- Pipeline in `crates/core`: store raw file -> parse -> normalize -> fingerprint -> insert-or-skip.
- `fin import <file> --account <name>` and `fin import --watch data/inbox/` (process every new file in the folder,
  move to `data/inbox/processed/`).
- `fin rebuild`: wipe derived tables, replay all `raw_imports`. Result must be identical (test this).
- Golden tests with `insta` for both CIBC files.

**Done when:** importing the same fixture twice yields identical row counts; overlapping-date files dedupe correctly;
`fin rebuild` reproduces the ledger exactly.

## Phase 3 — Clean-up passes

- **Categorization:** apply `rules` by priority; store which rule matched (`category_rule_id` column, new migration).
  `fin rules add`, `fin rules test "<description>"`.
- **Transfer matching:** pair transactions across the owner's accounts with opposite sign, equal amount
  (after FX within tolerance for cross-currency), within ±3 days. Mark with shared `transfer_group_id`;
  excluded from spending totals. Card payments from chequing are the main case.
- **Reconciliation:** `fin reconcile <account> --balance <amt> --date <d>` stores a reported snapshot and reports
  the diff vs computed balance.
- **Demo data generator:** `fin demo --months 18` writes a realistic synthetic DB (multiple accounts, currencies,
  recurring rent/subscriptions, transfers, a co-op period in USD). Used for UI work and screenshots.

**Done when:** a credit card payment is never counted as spending; demo DB passes reconcile with zero diff.

## Phase 4 — More sources + FX

- CIBC US connector (fixtures from owner).
- Wise connector via API with a personal token from env (`WISE_API_TOKEN`); store each API response as a raw import.
  Confirm statement endpoints work for the owner's account region; report back if not.
- Manual connector: `fin balance set <account> <amt> --date` (brokerage, debt).
- FX: fetch daily CAD rates from the Bank of Canada Valet API, cache in `fx_rates`; queries convert at transaction date.
- Model debt as a `loan` account with a negative opening balance.

## Phase 5 — Query API + CLI reports

Functions in `crates/core::query` (these are what the UI and MCP server will call later):
- `spending_by_category(range, period?, tags?)`
- `spending_by_bucket(range, bucket = day|week|month)` + top-N most expensive days/weeks/months
- `top_merchants(range, n)`
- `net_worth_series(range)` (assets − liabilities, in CAD)
- `period_comparison(period_a, period_b)` (e.g. study term vs co-op term)
- `projection(income_plans, from_date)` — deterministic first; Monte Carlo later with the owner.

CLI: `fin report spending --month 2026-10`, `fin report networth`, etc. (pretty tables).

## Phase 6 — Desktop UI (owner-led design)

- Tauri v2 + SvelteKit, calling the query API via Tauri commands. Develop against the demo DB.
- **Start with a design system, not screens:** color tokens, type scale, spacing, and components
  (stat card, chart card, transaction row, period picker). Propose 2–3 directions and let the owner choose.
- Views: Overview (net worth, accounts, debt), Spending (period toggle, category donut, heatmap calendar,
  worst days/weeks/months), Transactions (search, recategorize, tag, split), Planning (income plans, debt-free date).

## Phase 7: Categorization that learns

- Hand labels live in `category_overrides` keyed by (account, fingerprint), so they survive `fin rebuild`.
- Connectors emit structured merchant data (name, city, country, source category, type, external id).
  Wise MCC text and Plaid `personal_finance_category` feed an editable `source_category_map`.
- One categorize pass, first match wins: override, rule, merchant memory (your past labels for the same
  merchant), source map, Naive Bayes model. Low-confidence rows become suggestions in a review queue.
- Review queue grouped by merchant (desktop + `fin categorize -i`), plus inconsistent-label report.
- Refunds inherit the purchase category and net out of spending instead of counting as income.
- `fin categorize eval`: leave-one-out precision/coverage table over hand labels.

## Phase 8: Correct balances and net worth history

- Anchor balances backward from later snapshots, not only forward. Unknown before account coverage.
- Wise `runningBalance` and Plaid balances become reported snapshots, derived from raw data.
- Net worth series computed from the ledger, with coverage gaps shown. Reconciliation gaps reported.
- Loan interest model. Integer FX conversion (round half-even).

## Phase 9a: Product hygiene (done 2026-12-19)

- Personal seed rules move out of code. ISO 4217 currency codes. Reporting currency as a setting.
- Secrets in the OS keychain via `keyring`, env and `.env` win when set.

## Phase 10: Alerts engine

- `Check` trait (detection) and `Notifier` trait (delivery), `alerts` table with dedup and ack state.
- Channels: in-app inbox, ntfy, generic webhook. `fin check` run after sync and by Task Scheduler.
- Checks: budget pace, low balance / runway, unusual transaction (median/MAD), new or changed recurring
  charge, duplicate charge, stale account, review backlog, reconciliation gap.

## Phase 9b: Anyone-can-connect (done 2026-12-19)

- Generic CSV connector with saved mapping profiles and a mapping wizard.
- Onboarding (accounts, connections, opening balances, budgets). Editable category tree. Export/backup.

## Phase 11: Analysis (done 2026-12-19, method defaults open to owner changes)

- Recurring/subscription detection, budgets and pace, savings rate, burn rate, runway, debt-free date.
- Cost of living per period/city, month-end forecast with bootstrap band, FX cost, spending distribution.
- Open: loan payments matched as transfers, owner review of the forecast and weekend test methods.

## Later

- SQLCipher encryption + scheduled backups (manual backup exists)
- `analysis/` Python notebooks (owner's statistics curriculum: distributions, outliers, bootstrap tests,
  seasonality, Monte Carlo projections)
- MCP server exposing read-only query API to Claude
- Tax-year views (CA + US)
