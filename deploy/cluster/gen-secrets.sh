#!/usr/bin/env bash
# Random credentials for deploy/cluster (local only; never commit them).
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p secrets
umask 077
if [[ ! -s secrets/postgres-password ]]; then
  head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n' > secrets/postgres-password
fi
pw="$(cat secrets/postgres-password)"
printf 'postgres://fsip:%s@postgres:5432/fsip?sslmode=disable\n' "$pw" > secrets/postgres-url
printf 'redis://redis:6379/0\n' > secrets/redis-url
echo "Secrets in $(pwd)/secrets"
