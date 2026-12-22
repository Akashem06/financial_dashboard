CREATE TABLE raw_imports (
    id          INTEGER PRIMARY KEY,
    connector   TEXT NOT NULL,
    account_id  INTEGER NOT NULL REFERENCES accounts(id),
    filename    TEXT NOT NULL,
    sha256      TEXT NOT NULL UNIQUE,
    bytes       BLOB NOT NULL,
    imported_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE raw_rows (
    id            INTEGER PRIMARY KEY,
    raw_import_id INTEGER NOT NULL REFERENCES raw_imports(id),
    row_index     INTEGER NOT NULL,
    payload       TEXT NOT NULL  -- JSON
);

CREATE TABLE accounts (
    id          INTEGER PRIMARY KEY,
    name        TEXT NOT NULL UNIQUE,
    institution TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK(kind IN ('chequing','savings','credit_card','investment','loan','cash')),
    currency    TEXT NOT NULL,
    archived    INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE categories (
    id        INTEGER PRIMARY KEY,
    name      TEXT NOT NULL,
    parent_id INTEGER REFERENCES categories(id),
    kind      TEXT NOT NULL CHECK(kind IN ('expense','income','transfer'))
);

CREATE TABLE transactions (
    id                  INTEGER PRIMARY KEY,
    account_id          INTEGER NOT NULL REFERENCES accounts(id),
    raw_row_id          INTEGER REFERENCES raw_rows(id),
    posted_date         TEXT NOT NULL,
    amount_minor        INTEGER NOT NULL,
    currency            TEXT NOT NULL,
    description_raw     TEXT NOT NULL,
    merchant            TEXT,
    category_id         INTEGER REFERENCES categories(id),
    transfer_group_id   INTEGER,
    fingerprint         TEXT NOT NULL,
    UNIQUE(account_id, fingerprint)
);

CREATE TABLE splits (
    id             INTEGER PRIMARY KEY,
    transaction_id INTEGER NOT NULL REFERENCES transactions(id),
    category_id    INTEGER NOT NULL REFERENCES categories(id),
    amount_minor   INTEGER NOT NULL
);

CREATE TABLE rules (
    id          INTEGER PRIMARY KEY,
    priority    INTEGER NOT NULL DEFAULT 0,
    field       TEXT NOT NULL,
    match_type  TEXT NOT NULL CHECK(match_type IN ('contains','regex','exact')),
    pattern     TEXT NOT NULL,
    category_id INTEGER NOT NULL REFERENCES categories(id),
    enabled     INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE tags (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
);

CREATE TABLE transaction_tags (
    transaction_id INTEGER NOT NULL REFERENCES transactions(id),
    tag_id         INTEGER NOT NULL REFERENCES tags(id),
    PRIMARY KEY(transaction_id, tag_id)
);

CREATE TABLE periods (
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL,
    start_date TEXT NOT NULL,
    end_date   TEXT NOT NULL,
    kind       TEXT NOT NULL CHECK(kind IN ('term','coop','trip','custom'))
);

CREATE TABLE balance_snapshots (
    account_id    INTEGER NOT NULL REFERENCES accounts(id),
    date          TEXT NOT NULL,
    balance_minor INTEGER NOT NULL,
    source        TEXT NOT NULL CHECK(source IN ('reported','computed','manual')),
    PRIMARY KEY(account_id, date, source)
);

CREATE TABLE fx_rates (
    date     TEXT NOT NULL,
    base     TEXT NOT NULL,
    quote    TEXT NOT NULL,
    rate_e8  INTEGER NOT NULL,
    PRIMARY KEY(date, base, quote)
);

CREATE TABLE income_plans (
    id                      INTEGER PRIMARY KEY,
    label                   TEXT NOT NULL,
    employer                TEXT NOT NULL,
    start_date              TEXT NOT NULL,
    end_date                TEXT,
    pay_type                TEXT NOT NULL CHECK(pay_type IN ('hourly','salary','stipend')),
    rate_minor              INTEGER NOT NULL,
    currency                TEXT NOT NULL,
    hours_per_week          REAL,
    effective_tax_bps       INTEGER NOT NULL,
    living_cost_weekly_minor INTEGER
);

INSERT INTO schema_migrations(version) VALUES (1);
