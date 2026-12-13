-- What each request asked and got back, for the Logs page's details view. Null when not kept
-- (LOG_MESSAGES=false, a request a guardrail blocked, or rows from before this).
ALTER TABLE request_events
    ADD COLUMN api      TEXT,
    ADD COLUMN request  JSONB,
    ADD COLUMN response JSONB,
    ADD COLUMN error    TEXT;
