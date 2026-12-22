-- Extend income_plans with per-field tax inputs and housing stipend detail.
-- All NEW columns default to safe values so existing (empty) rows stay valid.
ALTER TABLE income_plans ADD COLUMN plan_type TEXT NOT NULL DEFAULT 'internship';
ALTER TABLE income_plans ADD COLUMN total_weeks INTEGER;
ALTER TABLE income_plans ADD COLUMN ot_hours_per_week REAL NOT NULL DEFAULT 0;
ALTER TABLE income_plans ADD COLUMN housing_stipend_minor INTEGER NOT NULL DEFAULT 0;
ALTER TABLE income_plans ADD COLUMN housing_stipend_taxable INTEGER NOT NULL DEFAULT 0;
ALTER TABLE income_plans ADD COLUMN federal_tax_bps INTEGER NOT NULL DEFAULT 2200;
ALTER TABLE income_plans ADD COLUMN state_tax_bps INTEGER NOT NULL DEFAULT 0;
ALTER TABLE income_plans ADD COLUMN fica_exempt INTEGER NOT NULL DEFAULT 1;
ALTER TABLE income_plans ADD COLUMN k401_bps INTEGER NOT NULL DEFAULT 0;
ALTER TABLE income_plans ADD COLUMN tuition_minor INTEGER NOT NULL DEFAULT 0;
ALTER TABLE income_plans ADD COLUMN fees_minor INTEGER NOT NULL DEFAULT 0;

-- Per-category budget rows, one per plan.  Replaces the coarse living_cost_weekly_minor.
CREATE TABLE plan_expenses (
    id                      INTEGER PRIMARY KEY,
    plan_id                 INTEGER NOT NULL REFERENCES income_plans(id) ON DELETE CASCADE,
    category                TEXT NOT NULL,
    amount_per_month_minor  INTEGER NOT NULL,
    currency                TEXT NOT NULL DEFAULT 'CAD',
    UNIQUE(plan_id, category)
);

INSERT INTO schema_migrations(version) VALUES (4);
