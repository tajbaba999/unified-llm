-- Who a request was for (OpenAI's `user` field) and the caller's labels (LiteLLM-style
-- `metadata.tags`), for spend by end user and by tag. Tracking only: no limits use these.
ALTER TABLE request_events
    ADD COLUMN end_user TEXT,
    ADD COLUMN tags TEXT[] NOT NULL DEFAULT '{}';
