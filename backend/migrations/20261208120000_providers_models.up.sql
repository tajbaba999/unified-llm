CREATE TYPE provider_kind AS ENUM ('openai_compatible', 'anthropic');

-- Where requests go. Added by admins in the dashboard.
CREATE TABLE providers (
    id BIGSERIAL PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,              -- e.g. "openai", "anthropic", "bedrock-hyd"
    kind provider_kind NOT NULL,
    base_url TEXT NOT NULL,                 -- e.g. https://api.openai.com/v1
    api_key_encrypted TEXT,                 -- AES-256-GCM with ULLM_ENCRYPTION_KEY; null = no key (local servers)
    api_key_last4 TEXT,                     -- safe to show
    enabled BOOLEAN NOT NULL DEFAULT true,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- What callers can ask for. `name` is what goes in a request's "model" and in key/team allowlists.
CREATE TABLE models (
    id BIGSERIAL PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,              -- e.g. "openai/gpt-4o-mini"
    provider_id BIGINT NOT NULL REFERENCES providers (id) ON DELETE RESTRICT,
    upstream_model TEXT NOT NULL,           -- the provider's own name, e.g. "gpt-4o-mini"
    fallbacks TEXT[] NOT NULL DEFAULT '{}', -- other model names to try, in order, when this one fails
    input_cost_per_mtok DOUBLE PRECISION,   -- USD per 1M input tokens (for cost tracking)
    output_cost_per_mtok DOUBLE PRECISION,  -- USD per 1M output tokens
    enabled BOOLEAN NOT NULL DEFAULT true,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX models_provider_id_idx ON models (provider_id);