-- Put provider + upstream back on the model, restored from its first deployment (lossy: a model
-- with several deployments keeps only one).
ALTER TABLE models ADD COLUMN provider_id BIGINT REFERENCES providers (id) ON DELETE RESTRICT;
ALTER TABLE models ADD COLUMN upstream_model TEXT;

UPDATE models m
SET provider_id = d.provider_id, upstream_model = d.upstream_model
FROM (
    SELECT DISTINCT ON (model_id) model_id, provider_id, upstream_model
    FROM model_deployments ORDER BY model_id, id
) d
WHERE d.model_id = m.id;

ALTER TABLE models ALTER COLUMN provider_id SET NOT NULL;
ALTER TABLE models ALTER COLUMN upstream_model SET NOT NULL;
CREATE INDEX models_provider_id_idx ON models (provider_id);

DROP TABLE model_deployments;
