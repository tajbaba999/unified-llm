-- Per key: a cap on requests in progress at once, and budgets per model ({"model": usd})
-- with each model's spend so far, which resets along with the key's own spend.
ALTER TABLE api_keys
    ADD COLUMN max_parallel_requests INT,
    ADD COLUMN model_max_budget JSONB NOT NULL DEFAULT '{}',
    ADD COLUMN model_spend JSONB NOT NULL DEFAULT '{}';
