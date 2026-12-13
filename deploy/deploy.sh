#!/usr/bin/env bash
# Deploys image tag $1 (a git SHA). Rolls back to the previous tag if the health check fails.
set -euo pipefail

TAG="$1"
REGION="${AWS_REGION:-ap-south-2}"
cd "$(dirname "$0")"   # deploy/

ACCOUNT=$(aws sts get-caller-identity --query Account --output text)
REGISTRY="$ACCOUNT.dkr.ecr.$REGION.amazonaws.com"

# Secrets and settings from Parameter Store → deploy/.env (read by docker compose; never committed)
{
  echo "REGISTRY=$REGISTRY"
  aws ssm get-parameters-by-path --path /unified-llm/ --with-decryption --region "$REGION" \
    --query 'Parameters[].[Name,Value]' --output text |
    while IFS=$'\t' read -r name value; do echo "${name##*/}=$value"; done
} > .env
chmod 600 .env

profiles=() # bundled containers to start

# Database: external if DATABASE_URL is set, otherwise the bundled Postgres container
if grep -q '^DATABASE_URL=.' .env; then
  echo "Database: external (DATABASE_URL)"
else
  PG_PASSWORD=$(grep '^POSTGRES_PASSWORD=' .env | cut -d= -f2- || true)
  if [ -z "$PG_PASSWORD" ]; then
    echo "❌ Set /unified-llm/DATABASE_URL (external database) or /unified-llm/POSTGRES_PASSWORD (bundled Postgres)"
    exit 1
  fi
  echo "DATABASE_URL=postgres://postgres:$PG_PASSWORD@db:5432/unified_llm" >> .env
  profiles+=(local-db)
  echo "Database: bundled Postgres"
fi

# Redis: yours if REDIS_URL is set, otherwise the bundled Redis container
if grep -q '^REDIS_URL=.' .env; then
  echo "Redis: external (REDIS_URL)"
else
  echo "REDIS_URL=redis://redis:6379" >> .env
  profiles+=(local-redis)
  echo "Redis: bundled container"
fi

if [ ${#profiles[@]} -gt 0 ]; then
  echo "COMPOSE_PROFILES=$(IFS=,; echo "${profiles[*]}")" >> .env
fi

# Stop here, with the current version still running, if a required setting is missing
for var in API_DOMAIN APP_DOMAIN; do
  grep -q "^$var=." .env || { echo "❌ Set /unified-llm/$var in Parameter Store"; exit 1; }
done
grep -Eq '^ULLM_ENCRYPTION_KEY=[0-9a-fA-F]{64}$' .env || {
  echo "❌ Set /unified-llm/ULLM_ENCRYPTION_KEY in Parameter Store (SecureString, from: openssl rand -hex 32)"
  exit 1
}

API_DOMAIN=$(grep '^API_DOMAIN=' .env | cut -d= -f2)
APP_DOMAIN=$(grep '^APP_DOMAIN=' .env | cut -d= -f2)

aws ecr get-login-password --region "$REGION" | docker login --username AWS --password-stdin "$REGISTRY"

PREVIOUS=$(cat .current_tag 2>/dev/null || true)

up() {
  TAG="$1" docker compose -f compose.prod.yaml pull api web
  TAG="$1" docker compose -f compose.prod.yaml up -d --remove-orphans
}

# Through Caddy, like a real visitor, on both domains
# (the first deploy also waits for the HTTPS certificates)
healthy() {
  for _ in $(seq 1 60); do
    if curl -fsS --resolve "$API_DOMAIN:443:127.0.0.1" "https://$API_DOMAIN/api/v1/health" > /dev/null &&
       curl -fsS --resolve "$APP_DOMAIN:443:127.0.0.1" "https://$APP_DOMAIN/api/v1/health" > /dev/null; then
      return 0
    fi
    sleep 2
  done
  return 1
}

echo "Deploying $TAG (previous: ${PREVIOUS:-none})"
up "$TAG"
if healthy; then
  echo "$TAG" > .current_tag
  docker image prune -af --filter "until=72h" > /dev/null
  echo "✅ Deployed $TAG"
else
  echo "❌ $TAG failed its health check"
  docker compose -f compose.prod.yaml logs --tail 50 api caddy || true
  if [ -n "$PREVIOUS" ]; then
    echo "Rolling back to $PREVIOUS"
    up "$PREVIOUS"
  fi
  exit 1
fi
