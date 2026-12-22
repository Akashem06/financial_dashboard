# CLAUDE.md — fin (personal finance ledger)

Local-first personal finance app. Multi-bank, multi-currency (CAD/USD/EUR), spending analysis,
net worth incl. debt, and income planning.

Read PLAN.md for the current phase. Work one phase at a time; stop and report at the end of each phase.

## Architecture (do not violate)

```
raw imports (immutable)  ->  pipeline (re-runnable)  ->  ledger (SQLite)  ->  query API  ->  clients
                                                                                   ├─ desktop UI (Tauri + Svelte)
                                                                                   ├─ CLI
                                                                                   ├─ analysis/ (Python, read-only)
                                                                                   └─ MCP server (later)
```

- **The ledger + query API is the product.** UI is a thin client. No money logic in the frontend.
- **Raw data is never mutated.** Every imported file/API response is stored verbatim (bytes + sha256).
  The clean ledger must be fully rebuildable from raw data: `fin rebuild` drops derived tables and replays.
- **Connectors are plugins.** Each source implements the `Connector` trait in `crates/importers`.
  Adding a bank must not require changes to `crates/core`.

## Workspace layout

```
crates/core/        domain types, Money, DB access, migrations, pipeline, query API
crates/importers/   Connector trait + one module per source (cibc_ca, cibc_us, wise, manual)
crates/cli/         `fin` binary: import, rebuild, reconcile, report, demo
apps/desktop/       Tauri v2 + SvelteKit (static adapter) + TypeScript   [Phase 3+]
analysis/           Python notebooks, open DB read-only                  [later]
fixtures/           made-up sample files + golden expected outputs
data/               REAL personal data — gitignored, never commit
```

## Hard rules

1. **Money is integers.** `amount_minor: i64` + ISO currency code. Never f32/f64 for money.
   FX rates stored as integers scaled by 1e8 (or decimal strings); conversion rounds half-even, once, at report time.
2. **Store native currency.** Never overwrite an amount with a converted one. Reporting currency (CAD) is applied in queries.
3. **Sign convention:** negative = money leaving the account, positive = money entering. Credit cards follow the same
   convention from the cardholder's view (a purchase is negative). Document per-connector how the source maps to this.
4. **Migrations only.** All schema changes via numbered SQL files in `crates/core/migrations/`. Never edit an applied migration.
5. **Dedupe is idempotent.** Re-importing the same or an overlapping file must create zero new rows.
   Fingerprint = hash(account_id, posted_date, amount_minor, normalized_description, occurrence_index), where
   occurrence_index distinguishes genuinely identical same-day rows (two identical coffees) within one source file.
6. **Never assume a bank's file format.** Derive parsers from files in `fixtures/`. If a fixture is missing, stop and ask.
7. **No personal data in git.** `data/`, `*.db`, `*.sqlite`, `imports/`, `.env` are gitignored. Fixtures must be made up, never edited copies of real exports.
8. **Every importer has golden tests:** fixture input -> expected normalized rows (snapshot via `insta`).
9. **Errors:** `thiserror` in libraries, `anyhow` in binaries. No `unwrap()` outside tests.
10. Keep dependencies few and boring. Ask before adding anything heavy.

## Stack

Rust (stable, edition 2021), rusqlite (bundled), refinery or plain embedded SQL migrations, serde, csv, chrono,
sha2, clap, insta, thiserror/anyhow. SQLCipher encryption comes in a later phase — keep DB open behind one function
so it can be swapped.

## Commands

- `cargo test --workspace` must pass before any phase is reported done.
- `cargo clippy --workspace -- -D warnings` clean.
- `cargo fmt --all`.
