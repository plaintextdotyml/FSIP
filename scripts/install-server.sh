#!/usr/bin/env bash
# Installs fsip-serverd (Linux, macOS) and starts the setup wizard.
#
#   scripts/install-server.sh                 # build, install into /usr/local/bin, start setup
#   scripts/install-server.sh --full          # with Postgres/Redis/S3 (multiple instances, cloud)
#   scripts/install-server.sh --binary ./fsip-serverd   # use a prebuilt program
#   scripts/install-server.sh -- --domain store.example.org --non-interactive --install-service
#
# Everything after `--` goes to `fsip-serverd setup`. System locations and the service need
# administrator rights; the script then asks for sudo. Also runs with Bash 3.2 (macOS).
set -euo pipefail
# shellcheck source=scripts/lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
ROOT="$(repo_root)"

PREFIX="/usr/local"
BINARY=""
FEATURES=""
SETUP=1
JOBS="${FSIP_JOBS:-2}"
SETUP_ARGS=()

usage() { sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'; }

while (($#)); do
  case "$1" in
    --prefix) PREFIX="$2"; shift 2 ;;
    --binary) BINARY="$2"; shift 2 ;;
    --full) FEATURES="full"; shift ;;
    --jobs|-j) JOBS="$2"; shift 2 ;;
    --no-setup) SETUP=0; shift ;;
    --yes|-y|--ja) export FSIP_YES=1; shift ;;
    -h|--help|--hilfe) usage; exit 0 ;;
    --) shift; SETUP_ARGS=("$@"); break ;;
    *) die "Unknown option: $1 (see --help)" ;;
  esac
done

case "$(uname -s)" in
  Linux) OS=linux ;;
  Darwin) OS=macos ;;
  *) die "Linux and macOS only - on Windows use scripts/install-server.ps1" ;;
esac

SUDO=()
if [[ "$(id -u)" != 0 ]]; then
  if has sudo; then SUDO=(sudo); else note "no sudo - installing only works if $PREFIX is writable"; fi
fi

if [[ -z "$BINARY" ]]; then
  step "Building fsip-serverd${FEATURES:+ (features: $FEATURES)}"
  check_rust || die "Install Rust: https://rustup.rs (or scripts/setup-$OS.sh)"
  args=(build --release --locked -p fsip-serverd -j "$JOBS" --manifest-path "$ROOT/Cargo.toml")
  [[ -n "$FEATURES" ]] && args+=(--features "$FEATURES")
  cargo "${args[@]}"
  BINARY="${CARGO_TARGET_DIR:-$ROOT/target}/release/fsip-serverd"
fi
[[ -x "$BINARY" ]] || die "$BINARY is not an executable program"
"$BINARY" --version >/dev/null || die "$BINARY does not start (wrong system?)"
ok "$("$BINARY" --version)"

step "Installing into $PREFIX/bin"
if [[ -w "$PREFIX/bin" ]]; then
  install -m 0755 "$BINARY" "$PREFIX/bin/fsip-serverd"
else
  ${SUDO[@]+"${SUDO[@]}"} install -d "$PREFIX/bin"
  ${SUDO[@]+"${SUDO[@]}"} install -m 0755 "$BINARY" "$PREFIX/bin/fsip-serverd"
fi
ok "$PREFIX/bin/fsip-serverd"

if ((SETUP)); then
  step "Setup"
  if ((${#SUDO[@]})) && ask "Set up with administrator rights (system locations /etc/fsip, service)?"; then
    ${SUDO[@]+"${SUDO[@]}"} "$PREFIX/bin/fsip-serverd" setup --binary "$PREFIX/bin/fsip-serverd" ${SETUP_ARGS[@]+"${SETUP_ARGS[@]}"}
  else
    "$PREFIX/bin/fsip-serverd" setup --binary "$PREFIX/bin/fsip-serverd" ${SETUP_ARGS[@]+"${SETUP_ARGS[@]}"}
  fi
else
  note "Set up later with: fsip-serverd setup"
fi
