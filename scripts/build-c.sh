#!/usr/bin/env bash
# Builds libfsip (C ABI) and installs the header, libraries, pkg-config file and CMake package.
#
#   scripts/build-c.sh                         build release, install into target/fsip-c
#   scripts/build-c.sh --prefix /usr/local     other destination (with sudo if needed)
#   scripts/build-c.sh --debug                 debug instead of release
#   scripts/build-c.sh --check                 after installing, build and run the C examples
#                                              through pkg-config and CMake
#
# Result under PREFIX:
#   include/fsip.h
#   lib/libfsip.a, lib/libfsip.so.1 (+ libfsip.so) or lib/libfsip.1.dylib (+ libfsip.dylib)
#   lib/pkgconfig/fsip.pc
#   lib/cmake/fsip/fsipConfig.cmake, fsipConfigVersion.cmake
#
# Environment: FSIP_JOBS (parallel jobs, default 2), CARGO_TARGET_DIR (default: target/).
set -euo pipefail

# shellcheck source=scripts/lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
ROOT="$(repo_root)"

PREFIX="$ROOT/target/fsip-c" PROFILE=release CHECK=0
while (($#)); do
  case "$1" in
    --prefix) shift; PREFIX="${1:-}"; [[ -n "$PREFIX" ]] || die "--prefix needs a folder" ;;
    --debug) PROFILE=debug ;;
    --check|--pruefen) CHECK=1 ;;
    -h|--help|--hilfe) sed -n '2,17p' "$0"; exit 0 ;;
    *) die "Unknown option: $1 (see --help)" ;;
  esac
  shift
done

JOBS="${FSIP_JOBS:-2}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
CARGO_PROFILE=()
[[ "$PROFILE" == release ]] && CARGO_PROFILE=(--release)
FFI="$ROOT/crates/fsip-ffi"

case "$(uname -s)" in
  Linux) SHARED=libfsip.so; SONAME=libfsip.so.1; NATIVE="-lpthread -ldl -lm" ;;
  Darwin) SHARED=libfsip.dylib; SONAME=libfsip.1.dylib; NATIVE="-framework Security -framework CoreFoundation" ;;
  *) die "On Windows please use scripts\\build-c.ps1" ;;
esac

step "Building libfsip ($PROFILE)"
has cargo || die "cargo is missing (scripts/setup-*.sh)"
cargo build -p fsip-ffi --lib "${CARGO_PROFILE[@]}" -j "$JOBS"
OUT="$CARGO_TARGET_DIR/$PROFILE"
[[ -f "$OUT/libfsip.a" && -f "$OUT/$SHARED" ]] || die "Libraries are missing in $OUT"
ok "$OUT/libfsip.a, $OUT/$SHARED"

step "Checking the header"
if has cbindgen; then
  TMP_H="$(mktemp)"
  (cd "$FFI" && cbindgen --quiet --config cbindgen.toml --crate fsip-ffi --output "$TMP_H")
  if ! cmp -s "$TMP_H" "$FFI/include/fsip.h"; then
    rm -f "$TMP_H"
    die "include/fsip.h is out of date: run crates/fsip-ffi/gen-header.sh"
  fi
  rm -f "$TMP_H"
  ok "include/fsip.h is up to date"
else
  note "cbindgen is missing - using the committed header (cargo install cbindgen)"
fi

ABI="$(sed -n 's/^#define FSIP_ABI_VERSION \([0-9]*\)$/\1/p' "$FFI/include/fsip.h")"
[[ -n "$ABI" ]] || die "FSIP_ABI_VERSION not found in the header"
ABI_MAJOR=$((ABI / 10000))
ABI_VERSION="$ABI_MAJOR.$(((ABI / 100) % 100)).$((ABI % 100))"
LIB_VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$ROOT/Cargo.toml" | head -n1)"

step "Installing into $PREFIX"
mkdir -p "$PREFIX/include" "$PREFIX/lib/pkgconfig" "$PREFIX/lib/cmake/fsip"
install -m 0644 "$FFI/include/fsip.h" "$PREFIX/include/fsip.h"
install -m 0644 "$OUT/libfsip.a" "$PREFIX/lib/libfsip.a"
install -m 0755 "$OUT/$SHARED" "$PREFIX/lib/$SONAME"
ln -sf "$SONAME" "$PREFIX/lib/$SHARED"

substitute() {
  sed -e "s|@PREFIX@|$PREFIX|g" -e "s|@ABI_VERSION@|$ABI_VERSION|g" -e "s|@ABI_MAJOR@|$ABI_MAJOR|g" \
      -e "s|@LIB_VERSION@|$LIB_VERSION|g" -e "s|@NATIVE_LIBS@|$NATIVE|g" \
      -e "s|@NATIVE_CMAKE@|${NATIVE// /;}|g" -e "s|@STATIC_NAME@|libfsip.a|g" \
      -e "s|@SHARED_DIR@|lib|g" -e "s|@SHARED_NAME@|$SONAME|g" -e "s|@IMPLIB_NAME@||g" "$1" > "$2"
}
substitute "$FFI/pkg/fsip.pc.in" "$PREFIX/lib/pkgconfig/fsip.pc"
substitute "$FFI/pkg/fsipConfig.cmake.in" "$PREFIX/lib/cmake/fsip/fsipConfig.cmake"
substitute "$FFI/pkg/fsipConfigVersion.cmake.in" "$PREFIX/lib/cmake/fsip/fsipConfigVersion.cmake"
ok "ABI $ABI_VERSION, library $LIB_VERSION"

if ((CHECK)); then
  step "Building the examples through pkg-config (dynamic)"
  has pkg-config || die "pkg-config is missing"
  has cc || die "C compiler (cc) is missing"
  WORK="$(mktemp -d)"
  trap 'rm -rf "$WORK"' EXIT
  export PKG_CONFIG_PATH="$PREFIX/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
  read -r -a CFLAGS <<<"$(pkg-config --cflags fsip)"
  read -r -a LIBS <<<"$(pkg-config --libs fsip)"
  for ex in publish_minimal verify_store dpop_roundtrip; do
    cc -std=c11 -Wall -Wextra -Werror "${CFLAGS[@]}" "$ROOT/examples/c/$ex.c" \
      "${LIBS[@]}" -Wl,-rpath,"$PREFIX/lib" -o "$WORK/$ex"
  done
  "$WORK/publish_minimal" "$WORK/store" >/dev/null
  "$WORK/verify_store" "$WORK/store" >/dev/null
  "$WORK/dpop_roundtrip" >/dev/null
  ok "publish, offline verification, DPoP"

  if has cmake; then
    step "Building the examples through CMake (find_package(fsip), static)"
    cmake -S "$ROOT/examples/c" -B "$WORK/cmake" -DCMAKE_PREFIX_PATH="$PREFIX" -DFSIP_USE_STATIC=ON >/dev/null
    cmake --build "$WORK/cmake" -j "$JOBS" >/dev/null
    "$WORK/cmake/publish_minimal" "$WORK/store2" >/dev/null
    "$WORK/cmake/verify_store" "$WORK/store2" >/dev/null
    "$WORK/cmake/dpop_roundtrip" >/dev/null
    ok "statically linked through fsip::fsip"
  else
    note "cmake is missing - CMake check skipped"
  fi
fi

step "Done"
ok "Header:      $PREFIX/include/fsip.h"
ok "Library:     $PREFIX/lib (libfsip.a, $SONAME)"
ok "pkg-config:  PKG_CONFIG_PATH=$PREFIX/lib/pkgconfig pkg-config --cflags --libs fsip"
ok "CMake:       -DCMAKE_PREFIX_PATH=$PREFIX, find_package(fsip 1 CONFIG REQUIRED)"
