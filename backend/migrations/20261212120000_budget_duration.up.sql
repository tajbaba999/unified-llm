-- Budgets that roll over: every budget_duration (e.g. '30 days'), spend goes back to 0 at
-- budget_reset_at. Null duration = lifetime budget, as before. Reset job: api/src/budget.rs.
ALTER TABLE api_keys ADD COLUMN budget_duration TEXT, ADD COLUMN budget_reset_at TIMESTAMPTZ;
ALTER TABLE users    ADD COLUMN budget_duration TEXT, ADD COLUMN budget_reset_at TIMESTAMPTZ;
ALTER TABLE teams    ADD COLUMN budget_duration TEXT, ADD COLUMN budget_reset_at TIMESTAMPTZ;
