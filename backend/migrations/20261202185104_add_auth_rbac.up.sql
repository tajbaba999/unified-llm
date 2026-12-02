CREATE TYPE user_role AS ENUM ('admin', 'viewer', 'member');

ALTER TABLE users
    ADD COLUMN password_hash TEXT,
    ADD COLUMN role user_role NOT NULL DEFAULT 'member',
    ADD COLUMN is_active BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN created_at TIMESTAMPTZ NOT NULL DEFAULT now();

-- Login matches emails case-insensitively, so uniqueness has to as well
CREATE UNIQUE INDEX users_email_lower_key ON users (lower(email));

CREATE TABLE sessions (
    id BIGSERIAL PRIMARY KEY,
    token_hash TEXT NOT NULL UNIQUE, -- SHA-256 of the cookie value; the token itself is never stored
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX sessions_user_id_idx ON sessions (user_id);
CREATE INDEX sessions_expires_at_idx ON sessions (expires_at);

CREATE TABLE api_keys (
    id BIGSERIAL PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    key_prefix TEXT NOT NULL, -- e.g. sk-ullm-ab12, safe to show
    key_hash TEXT NOT NULL UNIQUE, -- SHA-256 of the full key; the key itself is never stored
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at TIMESTAMPTZ,
    expires_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ
);
CREATE INDEX api_keys_user_id_idx ON api_keys (user_id);
