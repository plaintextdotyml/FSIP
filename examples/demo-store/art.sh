#!/usr/bin/env bash
# Generates the images of the example store from the SVG sources (content/*/art/*.svg).
# The PNG files are committed so that building the store needs no graphics tool;
# regenerate them only after changing the SVGs. Needs rsvg-convert
# (Debian/Ubuntu: librsvg2-bin).
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
command -v rsvg-convert >/dev/null || { echo "rsvg-convert is missing (librsvg2-bin)" >&2; exit 1; }
for item in hello-fsip handbook; do
  dir="$HERE/content/$item"
  rsvg-convert -w 256 -h 256 "$dir/art/icon.svg" -o "$dir/icon.png"
  mkdir -p "$dir/images"
  for svg in "$dir"/art/*.svg; do
    name="$(basename "$svg" .svg)"
    [[ "$name" == icon ]] && continue
    rsvg-convert -w 1200 "$svg" -o "$dir/images/$name.png"
  done
done
echo "Images generated."
