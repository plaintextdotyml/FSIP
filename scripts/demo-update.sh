#!/usr/bin/env bash
# Live update for the demo: while the demo is running (scripts/demo.sh), publishes a new
# version of hello-fsip into the folder that fsip-serverd serves. Exactly one file changes
# per platform; the client reports the update and downloads only the new chunks.
#
#   scripts/demo-update.sh                    next version (1.2.0, then 1.3.0, ...)
#   scripts/demo-update.sh --version 1.3.0    another version (must be newer)
#   scripts/demo-update.sh --dir DIR          working folder of demo.sh (default: ~/.fsip-demo)
#   scripts/demo-update.sh --port 8090        port of the running server (default 8080)
#
# Then in the client: Library -> "..." -> "Check for updates" (or wait, the client
# checks regularly) and "Install update".
set -euo pipefail

# shellcheck source=scripts/lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
ROOT="$(repo_root)"

VERSION="" PORT=8080 WORK=""
while (($#)); do
  case "$1" in
    --version) shift; VERSION="${1:-}"; [[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "--version needs x.y.z" ;;
    --port) shift; PORT="${1:-}"; [[ "$PORT" =~ ^[0-9]+$ ]] || die "--port needs a number" ;;
    --dir|--ordner) shift; WORK="${1:-}"; [[ -n "$WORK" ]] || die "--dir needs a path" ;;
    -h|--help|--hilfe) sed -n '2,13p' "$0"; exit 0 ;;
    *) die "Unknown option: $1 (see --help)" ;;
  esac
  shift
done

JOBS="${FSIP_JOBS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
WORK="${WORK:-$HOME/.fsip-demo}"
BASE="http://127.0.0.1:$PORT"
export FSIP_PASSPHRASE="${FSIP_PASSPHRASE:-demo-only-for-tests}"
ITEM="org.example.hello-fsip"
CONTENT="$ROOT/examples/demo-store/content/hello-fsip"
PROJ="$WORK/store/project"
OUT="$WORK/store/www"

step "Finding the running demo"
[[ -d "$PROJ" && -d "$OUT" ]] || die "No demo store in $WORK - run scripts/demo.sh first"
has curl || die "curl is missing"
if curl -fsS "$BASE/.well-known/fsip.json" -o /dev/null 2>/dev/null; then
  ok "fsip-serverd answers on $BASE"
else
  note "No server on $BASE - publishing into $OUT anyway"
fi

BIN="$CARGO_TARGET_DIR/debug"
FSIP_BIN="${FSIP_BIN:-$BIN/fsip}"
if [[ ! -x "$FSIP_BIN" ]]; then
  step "Building fsip"
  cargo build --manifest-path "$ROOT/Cargo.toml" -j "$JOBS" -p fsip-cli --bin fsip
fi
fsip() { "$FSIP_BIN" --no-prompt "$@"; }

if [[ -z "$VERSION" ]]; then
  # Next minor version after the highest version built so far (build-x.y.z).
  LATEST="$(find "$WORK/store" -maxdepth 1 -type d -name 'build-*' | sed 's|.*/build-||' | sort -V | tail -n 1)"
  IFS=. read -r MA MI _ <<<"${LATEST:-1.1.0}"
  VERSION="$MA.$((MI + 1)).0"
fi

step "Preparing hello-fsip $VERSION (one changed file per platform)"
BUILD="$WORK/store/build-$VERSION"
rm -rf "$BUILD"
# Starting point: the latest published version (from build.sh/demo.sh), otherwise the source.
PREV="$(find "$WORK/store" -maxdepth 1 -type d -name 'build-*' ! -name "build-$VERSION" | sort -V | tail -n 1)"
cp -a "${PREV:-$CONTENT}/." "$BUILD/"
ok "Starting point: ${PREV:-$CONTENT}"
for sh in "$BUILD/linux/hello-fsip.sh" "$BUILD/macos/hello-fsip.sh"; do
  sed -i.bak "s/^echo \"Version: .*\"$/echo \"Version: $VERSION\"/" "$sh" && rm -f "$sh.bak"
  printf 'echo "New in %s: live update from scripts/demo-update.sh"\n' "$VERSION" >>"$sh"
done
CMD="$BUILD/windows/hello-fsip.cmd"
# Windows line endings (CRLF) are kept; awk instead of sed (portable to macOS).
awk -v v="$VERSION" '/^echo Version: /{ cr = sub(/\r$/, ""); $0 = "echo Version: " v (cr ? "\r" : "") } { print }' \
  "$CMD" >"$CMD.new" && mv "$CMD.new" "$CMD"
printf 'echo New in %s: live update from scripts/demo-update.ps1\r\n' "$VERSION" >>"$CMD"
CHANGELOG="$CONTENT/changelog-$VERSION.md"
if [[ ! -f "$CHANGELOG" ]]; then
  CHANGELOG="$BUILD/changelog-$VERSION.md"
  printf '## %s\n\n- Live update of the demo\n' "$VERSION" >"$CHANGELOG"
fi
ok "Changes: linux/hello-fsip.sh, macos/hello-fsip.sh, windows/hello-fsip.cmd"

step "Signing release $VERSION"
for target in linux:x64:hello-fsip.sh windows:x64:hello-fsip.cmd macos:universal:hello-fsip.sh; do
  IFS=: read -r os arch exe <<<"$target"
  fsip -C "$PROJ" release --item "$ITEM" --version "$VERSION" --os "$os" --arch "$arch" \
    "$BUILD/$os" --changelog "$CHANGELOG" --launch "$exe" --shortcut
done

step "Publishing into the served folder ($OUT)"
fsip publish "$PROJ" --out "$OUT"
SERVER_ID="$(fsip -C "$PROJ" keys list | sed -n 's/^Server[- ]ID //p')"
if curl -fsS "$BASE/.well-known/fsip.json" -o /dev/null 2>/dev/null; then
  fsip verify "$BASE" --server-id "$SERVER_ID" >/dev/null && ok "Inspector: the server verifies without errors"
else
  fsip verify "$OUT" --server-id "$SERVER_ID" >/dev/null && ok "Inspector: the folder verifies without errors"
fi

cat <<NOTE

  ${_B}hello-fsip $VERSION is published.${_N}
  In the client: Library -> "..." next to hello-fsip -> "Check for updates", then
  "Install update $VERSION". Below the entry the client then shows how many
  chunks were downloaded and how many were reused.

NOTE
