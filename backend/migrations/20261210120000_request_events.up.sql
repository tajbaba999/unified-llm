-- One row per finished LLM request: the source for the dashboard's usage analytics
-- (per-key / per-model / over-time) and a LiteLLM-style spend log. Running totals on
-- api_keys/users/teams stay the source of truth for budgets; this is the detail trail.
CREATE TABLE request_events (
    id                BIGSERIAL PRIMARY KEY,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Owners may be deleted later; keep the history and null the link.
    key_id            BIGINT REFERENCES api_keys(id) ON DELETE SET NULL,
    user_id           INTEGER REFERENCES users(id)   ON DELETE SET NULL,
    team_id           BIGINT REFERENCES teams(id)    ON DELETE SET NULL,
    model             TEXT    NOT NULL,              -- the catalog name the caller requested
    provider          TEXT    NOT NULL DEFAULT '-',  -- which provider answered ('-' if none)
    status            TEXT    NOT NULL,              -- 'success' or 'error_<code>'
    status_code       INTEGER NOT NULL DEFAULT 0,
    prompt_tokens     BIGINT  NOT NULL DEFAULT 0,
    completion_tokens BIGINT  NOT NULL DEFAULT 0,
    cost_usd          DOUBLE PRECISION NOT NULL DEFAULT 0,
    latency_ms        BIGINT  NOT NULL DEFAULT 0,
    streaming         BOOLEAN NOT NULL DEFAULT FALSE
);

-- The dashboard reads recent windows, overall and scoped to one owner or model.
CREATE INDEX idx_request_events_created_at ON request_events (created_at DESC);
CREATE INDEX idx_request_events_user       ON request_events (user_id, created_at DESC);
CREATE INDEX idx_request_events_team       ON request_events (team_id, created_at DESC);
CREATE INDEX idx_request_events_key        ON request_events (key_id, created_at DESC);
CREATE INDEX idx_request_events_model      ON request_events (model, created_at DESC);
