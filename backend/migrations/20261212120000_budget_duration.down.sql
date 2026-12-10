ALTER TABLE api_keys DROP COLUMN budget_duration, DROP COLUMN budget_reset_at;
ALTER TABLE users    DROP COLUMN budget_duration, DROP COLUMN budget_reset_at;
ALTER TABLE teams    DROP COLUMN budget_duration, DROP COLUMN budget_reset_at;
