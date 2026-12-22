-- Phase 7, categorization that learns.

-- Hand-picked categories. User input, never touched by rebuild.
CREATE TABLE category_overrides (
    account_id  INTEGER NOT NULL REFERENCES accounts(id),
    fingerprint TEXT    NOT NULL,
    category_id INTEGER NOT NULL REFERENCES categories(id),
    created_at  TEXT    NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY(account_id, fingerprint)
);

-- Rows categorized without a rule or a transfer match were picked by hand
INSERT OR IGNORE INTO category_overrides(account_id, fingerprint, category_id)
    SELECT account_id, fingerprint, category_id FROM transactions
    WHERE category_id IS NOT NULL
      AND category_rule_id IS NULL
      AND transfer_group_id IS NULL;

-- Structured merchant data from connectors (derived, rebuilt from raw rows)
ALTER TABLE transactions ADD COLUMN merchant_key        TEXT;
ALTER TABLE transactions ADD COLUMN merchant_city       TEXT;
ALTER TABLE transactions ADD COLUMN merchant_country    TEXT;
ALTER TABLE transactions ADD COLUMN source_category     TEXT;
ALTER TABLE transactions ADD COLUMN source_type         TEXT;
ALTER TABLE transactions ADD COLUMN external_id         TEXT;

-- How the category was decided (override, rule, memory, source_map, learned, transfer, refund)
ALTER TABLE transactions ADD COLUMN category_source     TEXT;
ALTER TABLE transactions ADD COLUMN category_confidence REAL;
ALTER TABLE transactions ADD COLUMN suggested_category_id INTEGER REFERENCES categories(id);
ALTER TABLE transactions ADD COLUMN refund_of_id        INTEGER REFERENCES transactions(id);

UPDATE transactions SET category_source = 'transfer' WHERE transfer_group_id IS NOT NULL;
UPDATE transactions SET category_source = 'rule'
    WHERE category_source IS NULL AND category_rule_id IS NOT NULL;
UPDATE transactions SET category_source = 'override'
    WHERE category_source IS NULL AND category_id IS NOT NULL;

CREATE INDEX idx_transactions_merchant_key ON transactions(merchant_key);

-- Maps a connector's own category (Wise MCC text, Plaid PFC) to one of ours.
-- Rows here are user edits, built-in defaults apply when no row matches.
CREATE TABLE source_category_map (
    source          TEXT    NOT NULL,
    source_category TEXT    NOT NULL,
    category_id     INTEGER NOT NULL REFERENCES categories(id),
    PRIMARY KEY(source, source_category)
);

-- Key/value app settings (learn.auto_threshold, later reporting currency and alerts)
CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

INSERT INTO schema_migrations(version) VALUES (7);
