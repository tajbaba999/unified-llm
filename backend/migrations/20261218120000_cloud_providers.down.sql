-- Postgres can't drop enum values: rebuild the type. Fails while a Bedrock or Vertex provider exists.
ALTER TABLE providers ALTER COLUMN kind TYPE TEXT;
DROP TYPE provider_kind;
CREATE TYPE provider_kind AS ENUM ('openai_compatible', 'anthropic');
ALTER TABLE providers ALTER COLUMN kind TYPE provider_kind USING kind::provider_kind;
