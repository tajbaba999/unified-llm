DROP TABLE audit_log, sessions, api_keys, team_members, teams;
DROP INDEX users_email_lower_key;
ALTER TABLE users
    DROP COLUMN password_hash, DROP COLUMN role, DROP COLUMN is_active,
    DROP COLUMN max_budget, DROP COLUMN spend, DROP COLUMN created_at,
    ADD CONSTRAINT users_email_key UNIQUE (email);
DROP TYPE team_role;
DROP TYPE user_role;