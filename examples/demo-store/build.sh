#!/usr/bin/env bash
# Builds the FSIP example store with `fsip` and shows an update in which only
# changed chunks are created anew.
#
#   examples/demo-store/build.sh [working-dir]
#
# Environment:
#   FSIP_BIN         prebuilt fsip binary (otherwise: cargo build -p fsip-cli)
#   FSIP_PASSPHRASE  passphrase for all keys (default: for the demo only!)
#   DEMO_ORIGIN      origin (default localhost:8080, matching `fsip serve`)
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
WORK="${1:-$HERE/_work}"
ORIGIN="${DEMO_ORIGIN:-localhost:8080}"
CONTENT="$HERE/content"

if [[ -z "${FSIP_BIN:-}" ]]; then
  cargo build -j2 --quiet -p fsip-cli --manifest-path "$ROOT/Cargo.toml"
  FSIP_BIN="$ROOT/target/debug/fsip"
fi
if [[ -z "${FSIP_PASSPHRASE:-}" ]]; then
  echo "Note: FSIP_PASSPHRASE is not set - using a demo passphrase (never in production!)" >&2
  export FSIP_PASSPHRASE="demo-only-for-tests"
fi
fsip() { "$FSIP_BIN" --no-prompt "$@"; }
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }

rm -rf "$WORK"
mkdir -p "$WORK"
PROJ="$WORK/project"
OUT="$WORK/www"

step "1. Create the project (root threshold 1, fast key derivation for the demo only)"
fsip init "$PROJ" --name "FSIP Demo Store" --origin "$ORIGIN" --origin "127.0.0.1:${ORIGIN##*:}" \
  --publisher "FSIP Demo" --fanout 8 --kdf-memory-kib 8192 --kdf-iterations 1
# Fill in the legal information (A10) for the demo.
cat > "$PROJ/legal.json" <<'JSON'
{
  "operator": {"name": "FSIP Demo", "address": "Example Street 1, 12345 Sample Town, DE",
               "email": "demo@example.org"},
  "country": "DE",
  "contact_points": [{"for": "users", "email": "demo@example.org", "languages": ["de"]}]
}
JSON

step "2. Register the items"
# Icons and images: original artwork (sources in content/*/art, regenerate with art.sh).
# Age rating: self-rated as informational/educational software (A10, type `exempt`).
fsip -C "$PROJ" add --item org.example.hello-fsip --kind app --name "hello-fsip" \
  --description "$CONTENT/hello-fsip/description.md" --category demo --tag script \
  --icon "$CONTENT/hello-fsip/icon.png" --age-ratings "$CONTENT/hello-fsip/age-ratings.json"
fsip -C "$PROJ" add --item org.example.handbook --kind document --name "FSIP Handbook" \
  --description "$CONTENT/handbook/description.md" --category demo --tag docs \
  --icon "$CONTENT/handbook/icon.png" --age-ratings "$CONTENT/handbook/age-ratings.json"

fsip -C "$PROJ" add --item org.example.lightplay --kind app --name "Lightplay" \
  --description "$CONTENT/lightplay/description.md" --category demo --tag game \
  --age-ratings "$CONTENT/lightplay/age-ratings.json"

step "3. Releases 1.0.0 for Linux, Windows, macOS and the document"
for target in linux:x64:hello-fsip.sh windows:x64:hello-fsip.cmd macos:universal:hello-fsip.sh; do
  IFS=: read -r os arch exe <<<"$target"
  fsip -C "$PROJ" release --item org.example.hello-fsip --version 1.0.0 --os "$os" --arch "$arch" \
    "$CONTENT/hello-fsip/$os" --changelog "$CONTENT/hello-fsip/changelog-1.0.0.md" \
    --launch "$exe" --shortcut
done
fsip -C "$PROJ" release --item org.example.handbook --version 1 --os any --arch any \
  "$CONTENT/handbook/doc" --changelog "$CONTENT/handbook/changelog-1.md"
# Lightplay: lots of random data (24 x 256 KB) to exercise the download manager.
LIGHT="$WORK/lightplay-build"
mkdir -p "$LIGHT/data"
cp "$CONTENT/lightplay/linux/lightplay.sh" "$LIGHT/"
for n in $(seq -w 1 24); do
  head -c 256000 /dev/urandom > "$LIGHT/data/world-$n.bin"
done
fsip -C "$PROJ" release --item org.example.lightplay --version 1.0.0 --os linux --arch x64 \
  "$LIGHT" --changelog "$CONTENT/lightplay/changelog-1.0.0.md" --launch lightplay.sh

step "4. Publish to $OUT"
fsip publish "$PROJ" --out "$OUT"

step "5. Update 1.1.0: only the Linux script changes"
BUILD2="$WORK/build-1.1.0"
cp -a "$CONTENT/hello-fsip/." "$BUILD2/"
echo 'echo "New in 1.1.0: greetings from the update!"' >> "$BUILD2/linux/hello-fsip.sh"
for target in linux:x64:hello-fsip.sh windows:x64:hello-fsip.cmd macos:universal:hello-fsip.sh; do
  IFS=: read -r os arch exe <<<"$target"
  fsip -C "$PROJ" release --item org.example.hello-fsip --version 1.1.0 --os "$os" --arch "$arch" \
    "$BUILD2/$os" --changelog "$CONTENT/hello-fsip/changelog-1.1.0.md" --launch "$exe" --shortcut
done
echo "(Windows and macOS: 0 new chunks - everything reused)"
fsip publish "$PROJ" --out "$OUT"

step "6. Verify like a client (inspector)"
SERVER_ID="$(fsip -C "$PROJ" keys list | sed -n 's/^Server[- ]ID //p')"
fsip verify "$OUT" --server-id "$SERVER_ID"

step "7. Offline bundle"
fsip bundle "$OUT" --out "$WORK/demo.fsipbundle" --item org.example.hello-fsip
fsip verify "$WORK/demo.fsipbundle"

cat <<EOF

Done. Serve locally:
  $FSIP_BIN serve "$OUT" --port ${ORIGIN##*:}
and verify:
  $FSIP_BIN verify http://$ORIGIN --server-id $SERVER_ID --chunks

IMPORTANT: in a real project, move the root keys ($PROJ/keys/root-*.key.json)
offline and use a strong passphrase (see docs/fsip-cli.md).
EOF
