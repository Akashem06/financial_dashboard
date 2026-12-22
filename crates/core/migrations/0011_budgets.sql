-- Standing monthly budgets, used for any category the active plan does not cover
CREATE TABLE budgets (
    category_id   INTEGER PRIMARY KEY REFERENCES categories(id) ON DELETE CASCADE,
    amount_minor  INTEGER NOT NULL CHECK(amount_minor > 0),   -- per calendar month
    currency      TEXT NOT NULL
);

INSERT INTO schema_migrations(version) VALUES (11);
