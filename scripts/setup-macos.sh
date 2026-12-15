#!/usr/bin/env bash
# Checks and (after asking) installs everything needed to build FSIP on macOS:
# Xcode Command Line Tools, Rust stable (rustup).
#
#   scripts/setup-macos.sh          check and install missing parts after asking
#   scripts/setup-macos.sh --check  check only, install nothing (exit 1 if something is missing)
#   scripts/setup-macos.sh --yes    install without asking
set -euo pipefail

# shellcheck source=scripts/lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

CHECK_ONLY=0
for arg in "$@"; do
  case "$arg" in
    --check|--pruefen) CHECK_ONLY=1 ;;
    --yes|-y|--ja) export FSIP_YES=1 ;;
    -h|--help|--hilfe) sed -n '2,8p' "$0"; exit 0 ;;
    *) die "Unknown option: $arg (see --help)" ;;
  esac
done

[[ "$(uname -s)" == "Darwin" ]] || die "This script is for macOS (Linux: setup-linux.sh, Windows: setup-windows.ps1)"

MISSING=0

step "Xcode Command Line Tools"
if xcode-select -p >/dev/null 2>&1; then
  ok "found: $(xcode-select -p)"
elif ((CHECK_ONLY)); then
  error "missing"
  MISSING=1
elif ask "Install the Xcode Command Line Tools (opens Apple's installer dialog)?"; then
  xcode-select --install || true
  note "Finish the installation in the dialog, then run this script again."
  exit 1
else
  MISSING=1
fi

step "Rust (stable, at least $RUST_MIN)"
if ! check_rust; then
  if ((CHECK_ONLY)); then MISSING=1
  else install_rust && check_rust || MISSING=1
  fi
fi
if has rustup && ! ((CHECK_ONLY)); then
  # Universal bundles (Intel + Apple silicon) need both targets.
  if ask "Add the Rust targets for universal bundles (aarch64/x86_64-apple-darwin)?"; then
    rustup target add aarch64-apple-darwin x86_64-apple-darwin
  fi
fi

step "Tauri CLI (cargo tauri, version 2)"
if ! check_tauri_cli; then
  if ((CHECK_ONLY)); then
    MISSING=1
  elif has cargo && ask "Install the Tauri CLI with cargo (takes a few minutes)?"; then
    install_tauri_cli && check_tauri_cli || MISSING=1
  else
    note "After Rust: cargo install tauri-cli --version \"^2\" --locked"
    MISSING=1
  fi
fi

step "Building the Linux server program (for 'Set up a server' in Studio)"
LINUX_TARGETS=(x86_64-unknown-linux-musl aarch64-unknown-linux-musl)
missing_targets=()
if has rustup; then
  for z in "${LINUX_TARGETS[@]}"; do
    rustup target list --installed 2>/dev/null | grep -qx "$z" || missing_targets+=("$z")
  done
fi
have_zig=0
{ has zig || python3 -c 'import ziglang' 2>/dev/null; } && have_zig=1
if ((${#missing_targets[@]} == 0)) && has cargo-zigbuild && ((have_zig)); then
  ok "Rust targets for Linux, cargo-zigbuild and Zig found"
elif ((CHECK_ONLY)); then
  error "Something is missing for the Linux server program (Rust targets, cargo-zigbuild or Zig)"
  MISSING=1
elif has rustup && has cargo && ask "Install the tools to build the server program for Linux (Rust targets, cargo-zigbuild, Zig via pip; takes a few minutes)?"; then
  ((${#missing_targets[@]})) && rustup target add "${missing_targets[@]}"
  has cargo-zigbuild || cargo install cargo-zigbuild --locked
  ((have_zig)) || python3 -m pip install --user ziglang
  { has cargo-zigbuild && { has zig || python3 -c 'import ziglang' 2>/dev/null; }; } \
    && ok "The Linux server program can be built" || MISSING=1
else
  note "Without these tools scripts/build.sh builds Studio without the server program (scripts/build.sh --skip-studio avoids this)."
  MISSING=1
fi

step "Other tools"
for t in cc curl codesign hdiutil; do
  if has "$t"; then ok "$t"; else error "$t is missing"; MISSING=1; fi
done
note "For distribution: sign and notarise the app (Apple Developer ID), see docs/fsip-client.md"

echo
if ((MISSING)); then
  error "Something is still missing (see above)."
  exit 1
fi
ok "All set. Next: scripts/build.sh"
