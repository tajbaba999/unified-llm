-- Regenerating a key can keep its old secret working for a grace period, so callers can
-- switch without downtime. Only the latest old secret is kept; null = none.
ALTER TABLE api_keys
    ADD COLUMN previous_key_hash TEXT,
    ADD COLUMN previous_key_expires_at TIMESTAMPTZ;

-- The gateway looks keys up by either hash on every request
CREATE INDEX api_keys_previous_key_hash_idx ON api_keys (previous_key_hash);
