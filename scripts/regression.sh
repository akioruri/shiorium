#!/usr/bin/env bash
# Entirely synthetic, local-only personal + lab suite. No application .env.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
source scripts/local-files.sh
unset SHIORIUM_LOGIN_KEY SHIORIUM_ORIGIN SHIORIUM_ISSUER SHIORIUM_WEB_CLIENT_ID \
  SHIORIUM_LOGTO_OWNER_ID SHIORIUM_JWKS_FILE SHIORIUM_UPLOAD_MIB SHIORIUM_EDITOR_MIB \
  SHIORIUM_TEXT_MIB SHIORIUM_ARCHIVE_MIB SHIORIUM_MAX_PAGES SHIORIUM_TEMP_MIB \
  SHIORIUM_CHUNK_SETTINGS PGDATABASE PGHOSTADDR PGSERVICE
export SHIORIUM_MODE=local SHIORIUM_LAB_PROVIDER=offline
export SHIORIUM_POLICY="$PWD/fixtures/access.json"
SHIORIUM_TEST_SECRET=$(openssl rand -hex 32)
SHIORIUM_SETTINGS_KEY=$(openssl rand -hex 32)
export SHIORIUM_TEST_SECRET SHIORIUM_SETTINGS_KEY SHIORIUM_TEST_KEY=local-test-only
export SHIORIUM_MODELS='{"fake":{"kind":"generator","base_url":"http://127.0.0.1:18999/v1","model":"test","key_env":"SHIORIUM_TEST_KEY"},"vec":{"kind":"embedder","base_url":"http://127.0.0.1:18999/v1","model":"vec","dimensions":3,"key_env":"SHIORIUM_TEST_KEY"}}'
work=$(mktemp -d /tmp/shiorium-regression.XXXXXX)
pid=""
local_pg=""
stop_server() {
  if [[ -n "$pid" ]]; then
    kill -TERM "$pid" 2>/dev/null || true
    wait "$pid" || true
    pid=""
  fi
}
cleanup() {
  local result=$?
  stop_server
  if [[ -n "$local_pg" ]]; then
    pg_ctl -D "$work/db" stop -m fast >/dev/null || return 1
  fi
  if [[ $result -ne 0 ]]; then
    echo "Regression failed. Disposable files and logs retained in $work" >&2
  elif [[ "$work" == /tmp/shiorium-regression.?????? ]]; then
    rm -rf -- "$work"
  fi
}
trap cleanup EXIT
trap 'exit 130' INT TERM
start_local_pg() {
  pg_ctl -D "$work/db" -l "$work/postgres.log" -o "-k $PGHOST -p $PGPORT -h ''" start
  local_pg=1
}
if [[ -n "${SHIORIUM_REGRESSION_PGPORT:-}" ]]; then
  # CI provides a brand-new PostgreSQL service. Never reuse existing named DBs.
  export PGHOST=127.0.0.1 PGPORT="$SHIORIUM_REGRESSION_PGPORT"
  [[ "$PGPORT" =~ ^[0-9]{1,5}$ ]] || exit 2
else
  unset PGUSER PGPASSWORD
  export PGHOST="$work" PGPORT=57942
  initdb -D "$work/db" --auth-local=trust --auth-host=reject --locale=C -E UTF8 >"$work/init.log"
  start_local_pg
fi
for name in shiorium_test personal_regression personal_jwks personal_limits personal_health personal_restore; do
  createdb "$name"
done
db_url() { printf 'postgresql:///%s?host=%s&port=%s' "$1" "$PGHOST" "$PGPORT"; }
wait_ready() {
  for _ in {1..200}; do
    kill -0 "$pid" 2>/dev/null || break
    if curl --max-time 3 -fs "$1" >/dev/null; then return; fi
    sleep .15
  done
  echo "Service did not start at $1" >&2
  return 1
}
bin=target/debug/shiorium
SHIORIUM_TEST_DATABASE_URL=$(db_url shiorium_test)
export SHIORIUM_TEST_DATABASE_URL SHIORIUM_LOCAL_STORE="$work/objects"
mkdir -p "$SHIORIUM_LOCAL_STORE"
cargo fmt --check
cargo build --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked -- --include-ignored
npm --prefix frontend run build
node scripts/verify-jwks.mjs
SHIORIUM_DATABASE_URL=$(db_url personal_health) SHIORIUM_VERIFY_PORT=29477 node scripts/verify-health.mjs

export SHIORIUM_TEST_LEGACY=1 SHIORIUM_TEST_OCR=1 SHIORIUM_MOCK_OCR=1
export SHIORIUM_VERIFY_FILES="$work/files"
"${SHIORIUM_PYTHON:-python3}" scripts/file-fixtures.py "$SHIORIUM_VERIFY_FILES"
SHIORIUM_DATABASE_URL=$(db_url personal_jwks) SHIORIUM_TEST_WORKERS=1 node scripts/verify-personal-jwks.mjs
start_personal() {
  SHIORIUM_DATABASE_URL=$(db_url "$1")
  export SHIORIUM_DATABASE_URL SHIORIUM_VERIFY_PORT="$2" SHIORIUM_BIND="127.0.0.1:$2"
  "$bin" personal init owner
  "$bin" personal > "$work/$1.log" 2>&1 &
  pid=$!
  wait_ready "http://$SHIORIUM_BIND/readyz"
}
start_personal personal_regression 29463
SHIORIUM_TEST_PAGING=1 SHIORIUM_MOCK_MODELS=1 node scripts/verify-personal.mjs
node scripts/verify-retrieval.mjs
node scripts/verify-queues.mjs
node scripts/verify-workspace.mjs
node scripts/verify-workflows.mjs
if [[ -n "$local_pg" ]]; then
  # Interrupt only the cluster we created. Keep the service running throughout.
  pg_ctl -D "$work/db" stop -m fast
  local_pg=""
  node scripts/verify-outage.mjs down
  start_local_pg
  wait_ready "http://$SHIORIUM_BIND/readyz"
  node scripts/verify-outage.mjs up
fi
stop_server
pg_dump -Fc -d personal_regression -f "$work/backup.dump"
pg_restore -e -d personal_restore "$work/backup.dump"
for name in personal_regression personal_restore; do
  psql -XAtq -d "$name" -f scripts/verify-snapshot.sql > "$work/$name.snapshot"
done
diff -u "$work/personal_regression.snapshot" "$work/personal_restore.snapshot"
cut -d'|' -f1,2 "$work/personal_restore.snapshot"
echo "Restore, digests, item pointers, ACL and file checks passed"

export SHIORIUM_TEMP_MIB=8 SHIORIUM_UPLOAD_MIB=5 SHIORIUM_EDITOR_MIB=1
export SHIORIUM_TEXT_MIB=1 SHIORIUM_ARCHIVE_MIB=1 SHIORIUM_MAX_PAGES=1
start_personal personal_limits 29472
node scripts/verify-limits.mjs
node scripts/verify-storage.mjs
stop_server
export SHIORIUM_WEB_PORT=29465
"$bin" lab init
"$bin" lab add fixtures/planning-v1.md fixtures/configuration.md fixtures/fields.md
"$bin" lab work
"$bin" lab evaluate fixtures/questions.json
"$bin" lab web >"$work/lab.log" 2>&1 &
pid=$!
wait_ready "http://127.0.0.1:$SHIORIUM_WEB_PORT/"
node scripts/verify-web.mjs
node scripts/verify-management.mjs
stop_server
echo "Full offline regression passed"
