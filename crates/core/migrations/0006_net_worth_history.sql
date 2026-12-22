CREATE TABLE net_worth_snapshots (
    id                    INTEGER PRIMARY KEY,
    snapshot_date         TEXT NOT NULL UNIQUE,  -- YYYY-MM-DD
    assets_cad_minor      INTEGER NOT NULL,
    liabilities_cad_minor INTEGER NOT NULL,
    net_worth_cad_minor   INTEGER NOT NULL
);

INSERT INTO schema_migrations(version) VALUES (6);
