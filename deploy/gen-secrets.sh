#!/bin/sh
# Generates random secrets for docker-compose under deploy/secrets/ (never commit them).
# entitlements.key is only a placeholder: it MUST be the key of the `entitlements` role
# in the server's root (from `fsip init`), otherwise clients cannot verify the signed
# headers.
set -eu
dir="$(dirname "$0")/secrets"
mkdir -p "$dir"
chmod 700 "$dir"
gen() { [ -f "$dir/$1" ] || { od -An -tx1 -N32 /dev/urandom | tr -d ' \n' > "$dir/$1"; chmod 600 "$dir/$1"; echo "generated: $1"; }; }
gen webhook.secret
gen chunk-grant.key
gen rollout.secret
gen entitlements.key
