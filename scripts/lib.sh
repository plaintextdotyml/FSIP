#!/usr/bin/env bash
# Shared helpers of the FSIP scripts (load with `source`, do not run directly).
# Expects `set -euo pipefail` in the calling script.

# Colours only on a terminal.
if [[ -t 1 ]]; then
  _B=$'\033[1m' _G=$'\033[32m' _Y=$'\033[33m' _R=$'\033[31m' _N=$'\033[0m'
else
  _B='' _G='' _Y='' _R='' _N=''
fi

step()  { printf '\n%s== %s%s\n' "$_B" "$*" "$_N"; }
ok()    { printf '  %s✓%s %s\n' "$_G" "$_N" "$*"; }
note()  { printf '  %s!%s %s\n' "$_Y" "$_N" "$*"; }
error() { printf '  %s✗%s %s\n' "$_R" "$_N" "$*" >&2; }
die()   { error "$*"; exit 1; }

# Is the program available?
has() { command -v "$1" >/dev/null 2>&1; }

# FSIP_JA is the former name of FSIP_YES and still accepted.
if [[ "${FSIP_JA:-0}" == "1" ]]; then export FSIP_YES=1; fi

# Yes/no question. With FSIP_YES=1 (or --yes) always yes, without a terminal always no.
ask() {
  local text="$1"
  if [[ "${FSIP_YES:-0}" == "1" ]]; then
    return 0
  fi
  if [[ ! -t 0 ]]; then
    note "$text - no input possible, skipped (use --yes to confirm automatically)"
    return 1
  fi
  local answer
  read -r -p "  ? $text [y/N] " answer || return 1
  [[ "$answer" =~ ^[yYjJ]$ ]]
}

# Compares versions: version_ge 1.86.0 1.85 -> true.
version_ge() {
  [[ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -n1)" == "$2" ]]
}

# Root of the repository (the folder above scripts/).
repo_root() {
  cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd
}

# Minimum versions.
RUST_MIN="1.85.0"

# Checks Rust (rustup/cargo stable, minimum version). Returns 0 if ok.
check_rust() {
  if ! has cargo || ! has rustc; then
    error "Rust (cargo/rustc) is missing"
    return 1
  fi
  local v
  v="$(rustc --version | awk '{print $2}')"
  if ! version_ge "$v" "$RUST_MIN"; then
    error "Rust $v is too old (at least $RUST_MIN)"
    return 1
  fi
  ok "Rust $v"
  if ! has rustup; then
    note "rustup is missing - Rust was installed another way; update it with your package manager"
  fi
}

# Checks the Tauri CLI (cargo tauri, version 2). Returns 0 if ok.
check_tauri_cli() {
  local v
  if ! v="$(cargo tauri --version 2>/dev/null)"; then
    error "Tauri CLI is missing (cargo tauri)"
    return 1
  fi
  v="${v##* }"
  if [[ "${v%%.*}" != 2 ]]; then
    error "Tauri CLI $v does not fit (version 2 required)"
    return 1
  fi
  ok "Tauri CLI $v"
}

# Installs the Tauri CLI with cargo (takes a few minutes).
install_tauri_cli() {
  cargo install tauri-cli --version "^2" --locked
}

# Installs Rust with rustup (asks first).
install_rust() {
  if has rustup; then
    if ask "Update Rust stable with rustup (rustup update stable)?"; then
      rustup toolchain install stable --profile minimal
      rustup default stable
    fi
    return 0
  fi
  if ! has curl; then
    error "curl is missing - please install Rust from https://rustup.rs"
    return 1
  fi
  if ask "Install Rust stable with rustup (https://sh.rustup.rs, for this user only)?"; then
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
    # shellcheck disable=SC1091
    source "$HOME/.cargo/env"
  fi
}
