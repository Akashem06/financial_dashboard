-- Phase 8, correct balances and net worth history.

-- End-of-day balances a source reports in its own files (Wise runningBalance, Plaid current).
-- Derived from raw imports, so rebuild clears and replays it.
CREATE TABLE statement_balances (
    account_id    INTEGER NOT NULL REFERENCES accounts(id),
    date          TEXT    NOT NULL,
    balance_minor INTEGER NOT NULL,
    raw_import_id INTEGER NOT NULL REFERENCES raw_imports(id),
    PRIMARY KEY(account_id, date)
);

-- Before this date the account did not exist, so it counts as nothing in net worth
ALTER TABLE accounts ADD COLUMN opened_on TEXT;

-- Simple daily interest on a loan balance, in basis points per year (695 = 6.95%)
ALTER TABLE accounts ADD COLUMN interest_rate_bps INTEGER;

INSERT INTO schema_migrations(version) VALUES (8);
