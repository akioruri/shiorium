#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
umask 077
if [ ! -e nas.env ]; then
  command -v openssl >/dev/null || { echo "OpenSSL is required"; exit 1; }
  login=$(openssl rand -hex 32)
  settings=$(openssl rand -hex 32)
  set -C
  printf 'SHIORIUM_DATABASE_URL=%s\nSHIORIUM_LOGIN_KEY=%s\nSHIORIUM_SETTINGS_KEY=%s\n' "${SHIORIUM_DATABASE_URL:-}" "$login" "$settings" >nas.env
fi
chmod 600 nas.env
if [ -n "${1:-}" ]; then
  case "$1" in *[!a-zA-Z0-9._:/-]*) echo "Invalid image reference" >&2; exit 1;; esac
  printf '%s\n' "$1" | grep -Eq '^ghcr\.io/[a-z0-9._-]+/[a-z0-9._-]+:[a-zA-Z0-9_.-]+$' || exit 1
  tmp=$(mktemp ./nas.env.XXXXXX)
  trap 'rm -f "$tmp"' EXIT
  set +C
  sed '/^SHIORIUM_IMAGE=/d' nas.env >"$tmp"
  printf 'SHIORIUM_IMAGE=%s\n' "$1" >>"$tmp"
  mv "$tmp" nas.env
fi
docker compose --env-file nas.env config --quiet
if grep -q '^SHIORIUM_IMAGE=' nas.env; then
  docker compose --env-file nas.env pull app
  docker compose --env-file nas.env up -d --no-build
else
  docker compose --env-file nas.env up -d --build
fi
