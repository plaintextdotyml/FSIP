#!/usr/bin/env python3
"""Generates the SVG sources of the app icon ("Plate": the sidebar mark - a frame with
an edge and two lines, like the identity plate of a server - in ink on a light ground).
Original design, no third-party marks. Design notes: docs/ui-design.md.

FSIP Studio: the same plate, light on ink (`--studio`), like `.brand-mark-studio`.

Usage: python3 scripts/app-icon.py <out-dir> [--studio]   (SVG sources)
       python3 scripts/app-icon.py icns <dest> <png-dir>
       python3 scripts/app-icon.py ico <dest> <png-dir>
Everything at once: scripts/app-icon.sh
Writes icon.svg (Windows/Linux, almost borderless) and icon-macos.svg (1024 grid with
about 10 % transparent margin, squircle shape and a soft shadow).
"""
import math
import sys
from pathlib import Path

# Colours as in the UI tokens (ui/css/tokens.css).
INK = "#1c2026"
GROUND = "#ffffff"
LINE = "#dcdfe4"


def squircle(cx, cy, r, n=5.0, steps=256):
    """Superellipse |x|^n + |y|^n = r^n as a path (shape of macOS icons)."""
    pts = []
    for i in range(steps):
        a = 2 * math.pi * i / steps
        c, s = math.cos(a), math.sin(a)
        x = cx + r * math.copysign(abs(c) ** (2 / n), c)
        y = cy + r * math.copysign(abs(s) ** (2 / n), s)
        pts.append(f"{x:.2f},{y:.2f}")
    return "M" + " L".join(pts) + " Z"


def plate(cx, cy, size, ink=INK):
    """The `.brand-mark` sign on a 20 grid: frame 2, edge 4, two lines 4 x 2."""
    INK = ink  # noqa: N806 (same spelling as the constant)
    u = size / 20
    x0, y0 = cx - size / 2, cy - size / 2
    return (
        f'<rect x="{x0 + u:.1f}" y="{y0 + u:.1f}" width="{size - 2 * u:.1f}" height="{size - 2 * u:.1f}" '
        f'rx="{u:.1f}" fill="none" stroke="{INK}" stroke-width="{2 * u:.1f}"/>\n'
        f'  <rect x="{x0 + 4 * u:.1f}" y="{y0 + 4 * u:.1f}" width="{4 * u:.1f}" height="{size - 8 * u:.1f}" fill="{INK}"/>\n'
        f'  <rect x="{x0 + 11 * u:.1f}" y="{y0 + 8 * u:.1f}" width="{5 * u:.1f}" height="{2 * u:.1f}" fill="{INK}"/>\n'
        f'  <rect x="{x0 + 11 * u:.1f}" y="{y0 + 12 * u:.1f}" width="{5 * u:.1f}" height="{2 * u:.1f}" fill="{INK}"/>'
    )


def icon(margin, shadow, shape_n, studio=False):
    size = 1024
    half = size / 2
    body_r = half - margin
    body = squircle(half, half, body_r, shape_n)
    shadow_svg = (
        f'<path d="{body}" fill="#141820" opacity="0.30" filter="url(#soft)" transform="translate(0 {size * 0.018:.1f})"/>'
        if shadow
        else ""
    )
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 {size} {size}">
  <!-- FSIP app icon "Plate" (original design, Apache-2.0). Source: scripts/app-icon.py -->
  <defs>
    <filter id="soft" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="{size * 0.022:.1f}"/></filter>
  </defs>
  {shadow_svg}
  <path d="{body}" fill="{INK if studio else GROUND}"/>
  <path d="{body}" fill="none" stroke="{INK if studio else LINE}" stroke-width="{size * 0.006:.1f}"/>
  {plate(half, half, body_r * 1.24, GROUND if studio else INK)}
</svg>
'''


def main():
    out = Path(sys.argv[1] if len(sys.argv) > 1 else ".")
    studio = "--studio" in sys.argv[2:]
    out.mkdir(parents=True, exist_ok=True)
    # Windows/Linux: almost borderless, slightly rounded (squircle like macOS, but large).
    (out / "icon.svg").write_text(icon(margin=24, shadow=False, shape_n=4.2, studio=studio))
    # macOS: grid 1024, body 824 (about 10 % margin per side), soft shadow.
    (out / "icon-macos.svg").write_text(icon(margin=100, shadow=True, shape_n=5.0, studio=studio))


def pack_icns(pngs, dest):
    """`pngs`: type code -> PNG file. Writes an .icns file with PNG entries."""
    import struct

    body = b""
    for kind, path in pngs.items():
        data = Path(path).read_bytes()
        body += kind.encode("ascii") + struct.pack(">I", len(data) + 8) + data
    Path(dest).write_bytes(b"icns" + struct.pack(">I", len(body) + 8) + body)


def pack_ico(pngs, dest):
    """`pngs`: list of (size, PNG file). ICO with PNG entries (Windows Vista and later)."""
    import struct

    entries = [(size, Path(p).read_bytes()) for size, p in pngs]
    head = struct.pack("<HHH", 0, 1, len(entries))
    offset = 6 + 16 * len(entries)
    dirs, blobs = b"", b""
    for size, data in entries:
        dim = 0 if size >= 256 else size
        dirs += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
        blobs += data
    Path(dest).write_bytes(head + dirs + blobs)


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "icns":
        # app-icon.py icns <dest.icns> <folder with m<n>.png rendered from icon-macos.svg>
        d = Path(sys.argv[3])
        pack_icns({"icp4": d / "m16.png", "icp5": d / "m32.png", "icp6": d / "m64.png",
                   "ic07": d / "m128.png", "ic08": d / "m256.png", "ic09": d / "m512.png",
                   "ic10": d / "m1024.png", "ic11": d / "m32.png", "ic12": d / "m64.png",
                   "ic13": d / "m256.png", "ic14": d / "m512.png"}, sys.argv[2])
    elif len(sys.argv) > 1 and sys.argv[1] == "ico":
        d = Path(sys.argv[3])
        pack_ico([(n, d / f"w{n}.png") for n in (16, 24, 32, 48, 64, 128, 256)], sys.argv[2])
    else:
        main()
