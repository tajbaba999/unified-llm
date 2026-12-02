DROP TABLE api_keys;
DROP TABLE sessions;
DROP INDEX users_email_lower_key;

ALTER TABLE users
    DROP COLUMN created_at,
    DROP COLUMN is_active,
    DROP COLUMN role,
    DROP COLUMN password_hash;

DROP TYPE user_role;
