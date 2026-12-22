# fin

Local-first personal finance app in Rust with a Tauri and Svelte desktop UI. Imports bank data into one
multi-currency ledger, then reports spending, net worth, budgets and income plans.

All data stays on your machine in `data/`, which is gitignored. Every sample in `fixtures/` is made up.

## Try it

```
set FIN_DB=data/demo.db
cargo run -p cli -- demo --months 18
cargo run -p cli -- report networth
```

## Desktop app

```
cd apps/desktop
npm install
npm run tauri dev
```

## Test

```
cargo test --workspace
```

## Layout

- `crates/core` ledger, money types, migrations and query API
- `crates/importers` CIBC, Wise, Plaid and generic CSV connectors
- `crates/cli` the `fin` command
- `apps/desktop` Tauri v2 + SvelteKit app
