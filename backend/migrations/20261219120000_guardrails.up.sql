-- Guardrails (as in LiteLLM): checks applied to requests before they reach a provider.
-- config: {"kind": "pii" | "keywords" | "moderation", ...} (see the gateway's guardrails.rs)
CREATE TABLE guardrails (
    id          BIGSERIAL   PRIMARY KEY,
    name        TEXT        NOT NULL UNIQUE,
    config      JSONB       NOT NULL,
    -- On for every request; otherwise only for the keys and teams that list it
    default_on  BOOLEAN     NOT NULL DEFAULT false,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Guardrail names; a key gets its own and its team's
ALTER TABLE api_keys ADD COLUMN guardrails TEXT[] NOT NULL DEFAULT '{}';
ALTER TABLE teams ADD COLUMN guardrails TEXT[] NOT NULL DEFAULT '{}';
