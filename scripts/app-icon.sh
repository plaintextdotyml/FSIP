#!/usr/bin/env bash
# Generates all sizes of the app icon from the project's own SVG sources (scripts/app-icon.py):
# Linux PNGs, Windows .ico (16-256) and store tiles from icon.svg, macOS .icns from
# icon-macos.svg (1024 grid with about 10 % transparent margin and a soft shadow).
# For the client (apps/client) and FSIP Studio (apps/studio, light plate on ink).
# Needs python3 and rsvg-convert.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
command -v rsvg-convert >/dev/null || { echo "rsvg-convert is missing (librsvg2-bin)" >&2; exit 1; }

build_icons() {
local app="$1" variant="$2"
local icons="$root/apps/$app/src-tauri/icons"
local src="$icons/source"
local tmp
tmp="$(mktemp -d)"

local -a extra=()
[[ -n "$variant" ]] && extra=("$variant")
python3 "$root/scripts/app-icon.py" "$src" "${extra[@]}"

for n in 16 24 32 48 64 128 256; do
  render "$src/icon.svg" "$n" "$tmp/w$n.png"
done
for n in 16 32 64 128 256 512 1024; do
  render "$src/icon-macos.svg" "$n" "$tmp/m$n.png"
done

# Linux / general
render "$src/icon.svg" 32 "$icons/32x32.png"
render "$src/icon.svg" 64 "$icons/64x64.png"
render "$src/icon.svg" 128 "$icons/128x128.png"
render "$src/icon.svg" 256 "$icons/128x128@2x.png"
render "$src/icon.svg" 512 "$icons/icon.png"
render "$src/icon.svg" 1024 "$root/apps/$app/src-tauri/app-icon.png"
# Windows Store tiles
for n in 30 44 71 89 107 142 150 284 310; do
  render "$src/icon.svg" "$n" "$icons/Square${n}x${n}Logo.png"
done
render "$src/icon.svg" 50 "$icons/StoreLogo.png"

python3 "$root/scripts/app-icon.py" ico "$icons/icon.ico" "$tmp"
python3 "$root/scripts/app-icon.py" icns "$icons/icon.icns" "$tmp"
rm -rf "$tmp"
echo "Icons written to $icons"
}

render() { rsvg-convert -w "$2" -h "$2" "$1" -o "$3"; }

build_icons client ""
build_icons studio --studio
