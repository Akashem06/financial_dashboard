-- Plaid linked items (one per institution/OAuth connection).
CREATE TABLE plaid_items (
    id           INTEGER PRIMARY KEY,
    item_id      TEXT NOT NULL UNIQUE,
    access_token TEXT NOT NULL,
    institution  TEXT NOT NULL DEFAULT '',
    cursor       TEXT,          -- /transactions/sync pagination cursor
    last_synced  TEXT           -- ISO datetime of last successful sync
);

-- Maps a Plaid account_id to a fin accounts row.
CREATE TABLE plaid_account_map (
    plaid_account_id TEXT    PRIMARY KEY,
    account_id       INTEGER NOT NULL REFERENCES accounts(id),
    plaid_item_id    INTEGER NOT NULL REFERENCES plaid_items(id)
);

INSERT INTO schema_migrations(version) VALUES (5);
