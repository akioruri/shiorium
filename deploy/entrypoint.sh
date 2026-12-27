#!/bin/sh
set -eu
: "${SHIORIUM_SETTINGS_KEY:?missing settings key}"
: "${SHIORIUM_DATABASE_URL:?missing PostgreSQL URL}"
shiorium personal init-if-empty owner
# Publish only through the NAS loopback mapping. Keep the owner service local.
env -i PATH=/usr/bin:/bin socat TCP4-LISTEN:8080,reuseaddr,fork TCP4:127.0.0.1:8787 &
exec shiorium personal
