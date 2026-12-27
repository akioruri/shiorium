#!/usr/bin/env bash
# CI only. Use a disposable Compose project and the locally loaded image.
set -euo pipefail
: "${SHIORIUM_IMAGE:?missing test image}"
COMPOSE_PROJECT_NAME="shiorium-test-$(openssl rand -hex 6)"
export COMPOSE_PROJECT_NAME
NAS_DB_PASSWORD=$(openssl rand -hex 32)
SHIORIUM_LOGIN_KEY=$(openssl rand -hex 32)
SHIORIUM_SETTINGS_KEY=$(openssl rand -hex 32)
export NAS_DB_PASSWORD SHIORIUM_LOGIN_KEY SHIORIUM_SETTINGS_KEY
export COMPOSE_FILE=compose.yaml:deploy/compose.ci.yaml
export SHIORIUM_DATABASE_URL="postgresql://shiorium:${NAS_DB_PASSWORD}@db:5432/shiorium"
cleanup() {
  if [ "$?" -ne 0 ]; then docker compose logs --tail 80; fi
  docker compose down -v
}
trap cleanup EXIT
docker compose up -d --no-build --wait --wait-timeout 180
auth=(-H "Authorization: Bearer $SHIORIUM_LOGIN_KEY" -H 'Content-Type: application/json')
base=http://127.0.0.1:8787
curl -fsS "$base/livez"
curl -fsS "$base/readyz"
curl -fsS "$base/config" | jq -e '.fixedLogin == true'
curl -fsS "${auth[@]}" -d '{"action":"local_test"}' "$base/system" | jq -e '.text | contains("2026")'
kb=$(curl -fsS "${auth[@]}" -d '{}' "$base/api/list_knowledge_bases" | jq -er '.results[0].id')
printf '%s' '{\rtf1\ansi ShioriumOfficeTest}' | curl -fsS -H "Authorization: Bearer $SHIORIUM_LOGIN_KEY" \
  --data-binary @- "$base/files?kb=$kb&request_id=$(cat /proc/sys/kernel/random/uuid)&name=sample.rtf" | jq -e '.version != null'
curl -fsS "${auth[@]}" -d '{"query":"ShioriumOfficeTest","kind":"document"}' "$base/api/search" | jq -e '.results | length == 1'
