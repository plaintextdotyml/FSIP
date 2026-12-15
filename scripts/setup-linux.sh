#!/usr/bin/env bash
# Checks and (after asking) installs everything needed to build FSIP on Linux:
# Rust stable (rustup), the Tauri CLI (cargo), a C compiler and the Tauri libraries (WebKitGTK 4.1 and others).
#
#   scripts/setup-linux.sh          check and install missing parts after asking
#   scripts/setup-linux.sh --check  check only, install nothing (exit 1 if something is missing)
#   scripts/setup-linux.sh --yes    install without asking
#
# Supported package managers: apt (Debian/Ubuntu), dnf (Fedora/RHEL), pacman (Arch).
set -euo pipefail

# shellcheck source=scripts/lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

CHECK_ONLY=0
for arg in "$@"; do
  case "$arg" in
    --check|--pruefen) CHECK_ONLY=1 ;;
    --yes|-y|--ja) export FSIP_YES=1 ;;
    -h|--help|--hilfe) sed -n '2,10p' "$0"; exit 0 ;;
    *) die "Unknown option: $arg (see --help)" ;;
  esac
done

[[ "$(uname -s)" == "Linux" ]] || die "This script is for Linux (macOS: setup-macos.sh, Windows: setup-windows.ps1)"

# -- Package manager and package lists (Tauri 2, as of 2026) -------------------
PM=""
if has apt-get; then PM=apt
elif has dnf; then PM=dnf
elif has pacman; then PM=pacman
fi

packages() {
  case "$PM" in
    apt) echo build-essential curl wget file pkg-config libssl-dev libwebkit2gtk-4.1-dev \
              libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libdbus-1-dev xdg-utils ;;
    dnf) echo gcc gcc-c++ make curl wget file pkgconf-pkg-config openssl-devel webkit2gtk4.1-devel \
              gtk3-devel libappindicator-gtk3-devel librsvg2-devel dbus-devel xdg-utils ;;
    pacman) echo base-devel curl wget file openssl webkit2gtk-4.1 gtk3 libappindicator-gtk3 \
                 librsvg dbus xdg-utils ;;
  esac
}

# Recommended by the Tauri docs, but not required for FSIP (keyboard shortcuts on X11).
optional_packages() {
  case "$PM" in
    apt) echo libxdo-dev ;;
    dnf) echo libxdo-devel ;;
    pacman) echo xdotool ;;
  esac
}

is_installed() {
  case "$PM" in
    apt) dpkg-query -W -f='${Status}' "$1" 2>/dev/null | grep -q "install ok installed" ;;
    dnf) rpm -q "$1" >/dev/null 2>&1 ;;
    pacman) pacman -Q "$1" >/dev/null 2>&1 ;;
  esac
}

install_packages() {
  local sudo=""
  [[ "$(id -u)" -ne 0 ]] && sudo="sudo"
  case "$PM" in
    apt) $sudo apt-get update && $sudo apt-get install -y "$@" ;;
    dnf) $sudo dnf install -y "$@" ;;
    pacman) $sudo pacman -S --needed --noconfirm "$@" ;;
  esac
}

MISSING=0

step "System packages (Tauri prerequisites)"
if [[ -z "$PM" ]]; then
  note "No known package manager (apt, dnf, pacman). Required: WebKitGTK 4.1, GTK 3,"
  note "AppIndicator, librsvg, D-Bus, a C compiler, pkg-config - see https://v2.tauri.app/start/prerequisites/"
else
  ok "Package manager: $PM"
  missing=()
  for p in $(packages); do
    if is_installed "$p"; then ok "$p"; else error "$p is missing"; missing+=("$p"); fi
  done
  for p in $(optional_packages); do
    if is_installed "$p"; then ok "$p (optional)"; else note "$p is missing (optional)"; fi
  done
  if ((${#missing[@]})); then
    if ((CHECK_ONLY)); then
      MISSING=1
    elif ask "Install missing packages (${missing[*]})?"; then
      install_packages "${missing[@]}"
    else
      MISSING=1
    fi
  fi
fi

step "Rust (stable, at least $RUST_MIN)"
if ! check_rust; then
  if ((CHECK_ONLY)); then MISSING=1
  else install_rust && check_rust || MISSING=1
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

step "Other tools"
for t in cc pkg-config curl; do
  if has "$t"; then ok "$t"; else error "$t is missing"; MISSING=1; fi
done
if has secret-tool || [[ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ]]; then
  ok "D-Bus session found (sign-ins can be kept via Secret Service)"
else
  note "No D-Bus session found: sign-ins are kept only until the client quits"
fi

echo
if ((MISSING)); then
  error "Something is still missing (see above)."
  exit 1
fi
ok "All set. Next: scripts/build.sh"
