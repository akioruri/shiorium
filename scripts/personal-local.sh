#!/bin/bash
# Local owner only. All durable data lives outside Cargo's build directory.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
root="$PWD"
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
if [ -n "${SHIORIUM_PG_BIN:-}" ]; then
  PATH="$SHIORIUM_PG_BIN:$PATH"
elif [ -x "$root/target/pgbuild/install/bin/postgres" ]; then
  PATH="$root/target/pgbuild/install/bin:$PATH"
fi
base="${SHIORIUM_PERSONAL_HOME:-$root/data/personal}"
mkdir -p "$base"
base="$(cd "$base" && pwd -P)"
chmod 700 "$base"
export PGHOST="$base" PGPORT=55582
unset PGUSER PGPASSWORD PGDATABASE PGSERVICE PGHOSTADDR
export SHIORIUM_MODE=local SHIORIUM_BIND=127.0.0.1:8787
export SHIORIUM_DATABASE_URL="postgresql:///shiorium?host=$PGHOST&port=$PGPORT"
db="$base/postgres"
command -v postgres >/dev/null || { echo "Set SHIORIUM_PG_BIN to PostgreSQL with vector and pg_trgm." >&2; exit 1; }
if [ ! -s "$base/secret" ]; then openssl rand -hex 32 >"$base/secret"; fi
export SHIORIUM_TEST_SECRET="$(cat "$base/secret")"
if [ "${1:-}" = token ]; then exec target/debug/shiorium personal token owner; fi
if [ "${1:-}" = stop ]; then exec pg_ctl -D "$db" stop; fi
if [ "${1:-}" = backup ]; then
  file="$base/backup-$(date +%Y%m%d-%H%M%S).dump"
  pg_dump -Fc -d shiorium -f "$file"
  echo "$file"; exit
fi
cargo build --locked
source scripts/local-files.sh
if [ -z "${SHIORIUM_SETTINGS_KEY:-}" ]; then
  if [ ! -s "$base/settings.key" ]; then openssl rand -hex 32 >"$base/settings.key"; fi
  export SHIORIUM_SETTINGS_KEY="$(cat "$base/settings.key")"
fi
if [ ! -s "$db/PG_VERSION" ]; then initdb -D "$db" --auth-local=trust --auth-host=reject --locale=C -E UTF8 >/dev/null; fi
if ! pg_ctl -D "$db" status >/dev/null; then
  pg_ctl -D "$db" -l "$base/postgres.log" -o "-k '$base' -p $PGPORT -h ''" start
fi
if [ "$(psql -X -d postgres -Atc "select count(*) from pg_database where datname='shiorium'")" = 0 ]; then createdb shiorium; fi
if [ "$(psql -X -d shiorium -Atc "select to_regclass('workspaces') is null")" = t ] || [ "$(psql -X -d shiorium -Atc "select count(*) from workspaces")" = 0 ]; then
  target/debug/shiorium personal init owner
fi
echo 'http://127.0.0.1:8787/ · 在另一个终端执行 bash scripts/personal-local.sh token 获取短期令牌。'
exec target/debug/shiorium personal
