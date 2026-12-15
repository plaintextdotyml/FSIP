#!/usr/bin/env bash
# Builds fsip-serverd for Linux servers and puts the programs with a manifest.json into
# the FSIP Studio bundle (apps/studio/src-tauri/server-bundle). "Set up a server"
# uploads the matching program from there and then checks its SHA-256 on the
# server - the server downloads nothing from the internet.
#
#   scripts/build-server-bundle.sh              static (musl) for x86_64 and aarch64,
#                                               as far as the Rust targets are installed
#   scripts/build-server-bundle.sh --out DIR    other output folder
#
# Order per architecture: the musl target with cargo-zigbuild (if available), otherwise
# with cargo (rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl;
# aarch64 needs a linker, e.g. cargo-zigbuild). If no musl target is available, a gnu
# program is built for the architecture of this machine; manifest.json then names the
# minimum glibc version, and the wizard rejects older servers with a clear message.
#
# Environment: FSIP_JOBS (parallel jobs), CARGO_TARGET_DIR.
set -euo pipefail

# shellcheck source=scripts/lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
ROOT="$(repo_root)"
OUT="$ROOT/apps/studio/src-tauri/server-bundle"

while (($#)); do
  case "$1" in
    --out) shift; OUT="${1:-}"; [[ -n "$OUT" ]] || die "--out needs a folder" ;;
    -h|--help|--hilfe) sed -n '2,17p' "$0"; exit 0 ;;
    *) die "Unknown option: $1 (see --help)" ;;
  esac
  shift
done

JOBS="${FSIP_JOBS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)}"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n1)"
mkdir -p "$OUT"
rm -f "$OUT"/fsip-serverd-* "$OUT/manifest.json"

installed_targets() { if has rustup; then rustup target list --installed 2>/dev/null; fi; }

sha() { if has sha256sum; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
file_size() { wc -c <"$1" | tr -d ' '; }

glibc_min() {
  # Highest GLIBC_x.y among the required symbol versions.
  local v=""
  if has objdump; then
    v="$(objdump -T "$1" 2>/dev/null | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sed 's/GLIBC_//' | sort -V | tail -n1)"
  elif has readelf; then
    v="$(readelf -V "$1" 2>/dev/null | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sed 's/GLIBC_//' | sort -V | tail -n1)"
  fi
  printf '%s' "$v"
}

ENTRIES=()
add() { # add <arch> <libc> <file>
  local arch="$1" libc="$2" src="$3" name="fsip-serverd-$1-linux-$2" glibc="null"
  cp "$src" "$OUT/$name"
  if [[ "$libc" == gnu ]] && has strip; then strip "$OUT/$name" 2>/dev/null || true; fi
  chmod 0755 "$OUT/$name"
  if [[ "$libc" == gnu ]]; then
    local g; g="$(glibc_min "$OUT/$name")"
    [[ -n "$g" ]] && glibc="\"$g\""
  fi
  ENTRIES+=("{\"arch\":\"$arch\",\"libc\":\"$libc\",\"glibc_min\":$glibc,\"version\":\"$VERSION\",\"sha256\":\"$(sha "$OUT/$name")\",\"file\":\"$name\",\"size\":$(file_size "$OUT/$name")}")
  ok "$name ($libc$([[ "$glibc" != null ]] && printf ', glibc %s or later' "${glibc//\"/}"))"
}

build_target() { # build_target <rust-target>
  local t="$1"
  if has cargo-zigbuild; then
    cargo zigbuild --manifest-path "$ROOT/Cargo.toml" --release -p fsip-serverd --target "$t" -j "$JOBS"
  else
    cargo build --manifest-path "$ROOT/Cargo.toml" --release -p fsip-serverd --target "$t" -j "$JOBS"
  fi
}

step "fsip-serverd for Linux servers (bundle for Set up a server)"
have_targets="$(installed_targets)"
for arch in x86_64 aarch64; do
  t="$arch-unknown-linux-musl"
  if grep -qx "$t" <<<"$have_targets"; then
    if build_target "$t"; then
      add "$arch" musl "$TARGET_DIR/$t/release/fsip-serverd"
      continue
    fi
    note "$t could not be built (linker for $arch? cargo-zigbuild helps)"
  else
    note "Rust target $t is missing (rustup target add $t)"
  fi
done

if ((${#ENTRIES[@]} == 0)); then
  host_arch="$(uname -m)"
  case "$host_arch" in amd64) host_arch=x86_64 ;; arm64) host_arch=aarch64 ;; esac
  [[ "$(uname -s)" == Linux && ( "$host_arch" == x86_64 || "$host_arch" == aarch64 ) ]] \
    || die "No server program for Linux was built. On macOS/Windows you need: rustup target add x86_64-unknown-linux-musl, cargo install cargo-zigbuild, pip3 install ziglang (on macOS scripts/setup-macos.sh does this)"
  note "No static program possible - building for $host_arch with glibc (dynamic)"
  cargo build --manifest-path "$ROOT/Cargo.toml" --release -p fsip-serverd -j "$JOBS"
  add "$host_arch" gnu "$TARGET_DIR/release/fsip-serverd"
fi

{
  printf '{\n  "artifacts": [\n'
  for i in "${!ENTRIES[@]}"; do
    sep=","
    (( i == ${#ENTRIES[@]} - 1 )) && sep=""
    printf '    %s%s\n' "${ENTRIES[$i]}" "$sep"
  done
  printf '  ]\n}\n'
} > "$OUT/manifest.json"
ok "$OUT/manifest.json"
