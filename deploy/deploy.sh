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
DOMAIN=$(grep '^DOMAIN=' .env | cut -d= -f2)

aws ecr get-login-password --region "$REGION" | docker login --username AWS --password-stdin "$REGISTRY"

PREVIOUS=$(cat .current_tag 2>/dev/null || true)

up() {
  TAG="$1" docker compose -f compose.prod.yaml pull api web
  TAG="$1" docker compose -f compose.prod.yaml up -d --remove-orphans
}

# Through Caddy, like a real visitor (the first deploy also waits for the HTTPS certificate)
healthy() {
  for _ in $(seq 1 60); do
    if curl -fsS --resolve "$DOMAIN:443:127.0.0.1" "https://$DOMAIN/api/v1/health" > /dev/null; then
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