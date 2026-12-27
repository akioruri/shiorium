#!/bin/bash
# Use an existing PostgreSQL instance. Never start or stop PostgreSQL.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
cargo build --locked
set -a
source "${SHIORIUM_ENV_FILE:-.env}"
set +a
: "${SHIORIUM_DATABASE_URL:?missing database URL}"
: "${SHIORIUM_SETTINGS_KEY:?missing settings encryption key}"
export SHIORIUM_BIND=127.0.0.1:8787
source scripts/local-files.sh
case "${1:-start}" in
  init) exec target/debug/shiorium personal init owner ;;
  start) exec target/debug/shiorium personal ;;
  *) echo 'Usage: bash scripts/personal-external.sh [init|start]' >&2; exit 2 ;;
esac
