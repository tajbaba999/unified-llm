-- A model can be served by several backends (two keys of one provider, or OpenAI + Azure).
-- The public model keeps its name/price/fallbacks; each backend is a deployment here, and the
-- gateway load-balances across them (weighted random) and benches failing ones (cooldown_until).
CREATE TABLE model_deployments (
    id             BIGSERIAL PRIMARY KEY,
    model_id       BIGINT  NOT NULL REFERENCES models (id)    ON DELETE CASCADE,
    provider_id    BIGINT  NOT NULL REFERENCES providers (id) ON DELETE RESTRICT,
    upstream_model TEXT    NOT NULL,                        -- the provider's own name
    weight         INTEGER NOT NULL DEFAULT 1 CHECK (weight >= 0), -- relative share of traffic
    enabled        BOOLEAN NOT NULL DEFAULT TRUE,
    cooldown_until TIMESTAMPTZ,                             -- benched until this time after a failure
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX model_deployments_model_id_idx ON model_deployments (model_id);

-- Each existing model becomes its one deployment.
INSERT INTO model_deployments (model_id, provider_id, upstream_model)
SELECT id, provider_id, upstream_model FROM models;

-- provider + upstream now live per deployment, not on the model.
ALTER TABLE models DROP COLUMN provider_id;
ALTER TABLE models DROP COLUMN upstream_model;
