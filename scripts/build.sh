#!/usr/bin/env bash
# Builds FSIP: the workspace (fsip, fsip-serverd, fsip-helper, libraries), the tests, the
# Tauri client and FSIP Studio as installable packages (Linux: deb/AppImage,
# macOS: app/dmg).
#
#   scripts/build.sh                     everything (release), tests, client and Studio packages
#   scripts/build.sh --skip-tests        skip the tests
#   scripts/build.sh --skip-client       without the Tauri client
#   scripts/build.sh --skip-studio       without FSIP Studio
#   scripts/build.sh --bundles deb       only these packages (comma-separated: deb,appimage,app,dmg)
#   scripts/build.sh --debug             debug instead of release (faster, client without package)
#
# Environment: FSIP_JOBS (parallel jobs, default: number of cores), CARGO_TARGET_DIR (default: target/).
set -euo pipefail

# shellcheck source=scripts/lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
ROOT="$(repo_root)"

TESTS=1 CLIENT=1 STUDIO=1 PROFILE=release BUNDLES=""
while (($#)); do
  case "$1" in
    # The German option names are kept as aliases for existing users.
    --skip-tests|--ohne-tests) TESTS=0 ;;
    --skip-client|--no-client|--ohne-client) CLIENT=0 ;;
    --skip-studio|--no-studio|--ohne-studio) STUDIO=0 ;;
    --debug) PROFILE=debug ;;
    --bundles|--pakete) shift; BUNDLES="${1:-}"; [[ -n "$BUNDLES" ]] || die "--bundles needs a list" ;;
    -h|--help|--hilfe) sed -n '2,14p' "$0"; exit 0 ;;
    *) die "Unknown option: $1 (see --help)" ;;
  esac
  shift
done

JOBS="${FSIP_JOBS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
CARGO_PROFILE=()
[[ "$PROFILE" == release ]] && CARGO_PROFILE=(--release)

case "$(uname -s)" in
  Linux) OS=linux; DEFAULT_BUNDLES="deb,appimage" ;;
  Darwin) OS=macos; DEFAULT_BUNDLES="app,dmg" ;;
  *) die "On Windows please use scripts\\build.ps1" ;;
esac
BUNDLES="${BUNDLES:-$DEFAULT_BUNDLES}"

step "Prerequisites"
check_rust || die "Rust is missing - run scripts/setup-$OS.sh first"
if ((CLIENT || STUDIO)); then
  check_tauri_cli || die "Tauri CLI is missing - run scripts/setup-$OS.sh first (or use --skip-client --skip-studio)"
fi
ok "Jobs: $JOBS, profile: $PROFILE, target dir: $CARGO_TARGET_DIR"

step "Building the workspace (fsip, fsip-serverd, fsip-helper, libraries)"
cargo build --manifest-path "$ROOT/Cargo.toml" --workspace "${CARGO_PROFILE[@]}" -j "$JOBS"
BIN="$CARGO_TARGET_DIR/$PROFILE"
for b in fsip fsip-serverd fsip-helper fsip-conformance-server; do
  if [[ -x "$BIN/$b" ]]; then ok "$BIN/$b"; else die "$b was not built"; fi
done

if ((TESTS)); then
  step "Tests (cargo test --workspace)"
  cargo test --manifest-path "$ROOT/Cargo.toml" --workspace --no-fail-fast -j "$JOBS"
  ok "All tests passed"
fi

if ((CLIENT)); then
  # The UI (apps/client/ui) is plain HTML/CSS/JavaScript - no build step.
  if [[ "$PROFILE" == debug ]]; then
    step "Tauri client (debug, no package)"
    cargo build --manifest-path "$ROOT/apps/client/src-tauri/Cargo.toml" -j "$JOBS"
    ok "$CARGO_TARGET_DIR/debug/fsip-client"
  else
    step "Bundling the Tauri client ($BUNDLES)"
    # The deb package contains the admin helper from the workspace (tauri.conf.json -> target/release).
    if [[ "$CARGO_TARGET_DIR" != "$ROOT/target" && "$BUNDLES" == *deb* ]]; then
      mkdir -p "$ROOT/target/release"
      cp "$BIN/fsip-helper" "$ROOT/target/release/fsip-helper"
    fi
    (cd "$ROOT/apps/client" && CARGO_BUILD_JOBS="$JOBS" cargo tauri build --bundles "$BUNDLES")
    BUNDLE="$CARGO_TARGET_DIR/release/bundle"
    step "Results"
    find "$BUNDLE" -maxdepth 2 -type f \( -name '*.deb' -o -name '*.AppImage' -o -name '*.dmg' \) -print 2>/dev/null \
      | while read -r f; do ok "$f"; done
    if [[ -d "$BUNDLE/macos" ]]; then ok "$BUNDLE/macos/*.app"; fi
  fi
fi

if ((STUDIO)); then
  # FSIP Studio (apps/studio): its own Cargo workspace like the client; the UI
  # (apps/studio/ui + apps/shared-ui) is plain HTML/CSS/JavaScript - no build step.
  if [[ "$PROFILE" == debug ]]; then
    step "FSIP Studio (debug, no package)"
    cargo build --manifest-path "$ROOT/apps/studio/src-tauri/Cargo.toml" -j "$JOBS"
    ok "$CARGO_TARGET_DIR/debug/fsip-studio"
  else
    # Server programs for "Set up a server" (Linux, x86_64/aarch64) go into the bundle.
    FSIP_JOBS="$JOBS" "$ROOT/scripts/build-server-bundle.sh"
    step "Bundling FSIP Studio ($BUNDLES)"
    (cd "$ROOT/apps/studio" && CARGO_BUILD_JOBS="$JOBS" cargo tauri build --bundles "$BUNDLES")
    BUNDLE="$CARGO_TARGET_DIR/release/bundle"
    find "$BUNDLE" -maxdepth 2 -type f -iname '*studio*' \( -name '*.deb' -o -name '*.AppImage' -o -name '*.dmg' \) -print 2>/dev/null \
      | while read -r f; do ok "$f"; done
  fi
fi

step "Done"
ok "Programs: $BIN/fsip, $BIN/fsip-serverd"
ok "Start the demo: scripts/demo.sh"
