CREATE TYPE user_role AS ENUM ('proxy_admin', 'proxy_admin_viewer', 'internal_user', 'internal_user_viewer');
CREATE TYPE team_role AS ENUM ('team_admin', 'member');

-- Emails are matched case-insensitively, so uniqueness has to be too
ALTER TABLE users DROP CONSTRAINT users_email_key;
CREATE UNIQUE INDEX users_email_lower_key ON users (lower(email));

ALTER TABLE users
    ADD COLUMN password_hash TEXT,
    ADD COLUMN role user_role NOT NULL DEFAULT 'internal_user',
    ADD COLUMN is_active BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN max_budget DOUBLE PRECISION,            -- USD; null = unlimited
    ADD COLUMN spend DOUBLE PRECISION NOT NULL DEFAULT 0,
    ADD COLUMN created_at TIMESTAMPTZ NOT NULL DEFAULT now();

CREATE TABLE teams (
    id BIGSERIAL PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    models TEXT[] NOT NULL DEFAULT '{}',               -- empty = every model
    max_budget DOUBLE PRECISION,
    spend DOUBLE PRECISION NOT NULL DEFAULT 0,
    rpm_limit INT,
    tpm_limit INT,
    blocked BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE team_members (
    team_id BIGINT NOT NULL REFERENCES teams (id) ON DELETE CASCADE,
    user_id INT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    role team_role NOT NULL DEFAULT 'member',
    PRIMARY KEY (team_id, user_id)
);
CREATE INDEX team_members_user_id_idx ON team_members (user_id);

CREATE TABLE api_keys (
    id BIGSERIAL PRIMARY KEY,
    key_hash TEXT NOT NULL UNIQUE,                     -- SHA-256; the key itself is never stored
    key_prefix TEXT NOT NULL,                          -- sk-ullm-ab12, safe to show
    name TEXT NOT NULL,
    user_id INT REFERENCES users (id) ON DELETE CASCADE,
    team_id BIGINT REFERENCES teams (id) ON DELETE CASCADE,  -- team + no user = service account
    models TEXT[] NOT NULL DEFAULT '{}',               -- empty = whatever the team allows
    max_budget DOUBLE PRECISION,
    spend DOUBLE PRECISION NOT NULL DEFAULT 0,
    rpm_limit INT,
    tpm_limit INT,
    expires_at TIMESTAMPTZ,
    blocked BOOLEAN NOT NULL DEFAULT false,
    last_used_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (user_id IS NOT NULL OR team_id IS NOT NULL)
);
CREATE INDEX api_keys_user_id_idx ON api_keys (user_id);
CREATE INDEX api_keys_team_id_idx ON api_keys (team_id);

CREATE TABLE sessions (
    id BIGSERIAL PRIMARY KEY,
    token_hash TEXT NOT NULL UNIQUE,
    user_id INT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX sessions_user_id_idx ON sessions (user_id);
CREATE INDEX sessions_expires_at_idx ON sessions (expires_at);

CREATE TABLE audit_log (
    id BIGSERIAL PRIMARY KEY,
    actor TEXT NOT NULL,                               -- master_key, user:5, user:5:api_key
    action TEXT NOT NULL,                              -- key.create, team.member_add, ...
    target TEXT NOT NULL,
    details JSONB NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);