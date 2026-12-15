#!/usr/bin/env python3
"""Files of the look templates (look@1): pixel art, frames for nine-slice images,
patterns and vector graphics. Everything is drawn here; no third-party works.

    python3 crates/fsip-look/templates/assets/make.py

Writes templates/assets/<template>/<key>.{png,json} and the FILES list in
src/templates.rs. Requires Python 3 with Pillow.
"""
import io, json, math, os, random, re
from PIL import Image, ImageDraw, ImageFilter

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = {}


def rgb(h):
    h = h.lstrip("#")
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))


def png(tpl, key, img):
    b = io.BytesIO()
    img.save(b, "PNG", optimize=True)
    OUT[(tpl, key)] = ("png", b.getvalue())


def vector(tpl, key, w, h, paths):
    doc = {"vector": 1, "view": [w, h], "paths": paths}
    OUT[(tpl, key)] = ("json", json.dumps(doc, separators=(",", ":")).encode())


def r1(v):
    return round(v, 1)


def poly(pts, fill, alpha=1.0, close=True):
    d = [["M", r1(pts[0][0]), r1(pts[0][1])]] + [["L", r1(x), r1(y)] for x, y in pts[1:]]
    if close:
        d.append(["Z"])
    return {"d": d, "fill": fill, "alpha": alpha}


def smooth(pts, fill, alpha=1.0):
    """Closed shape through points with quadratic curves (midpoint smoothing)."""
    n = len(pts)
    mid = lambda a, b: ((a[0] + b[0]) / 2, (a[1] + b[1]) / 2)
    m0 = mid(pts[-1], pts[0])
    d = [["M", r1(m0[0]), r1(m0[1])]]
    for i in range(n):
        p, q = pts[i], pts[(i + 1) % n]
        m = mid(p, q)
        d.append(["Q", r1(p[0]), r1(p[1]), r1(m[0]), r1(m[1])])
    d.append(["Z"])
    return {"d": d, "fill": fill, "alpha": alpha}


def ridge(w, h, base, amp, n, seed, rough=0.5, bottom=None):
    """Mountain or hill silhouette: list of points from left to right plus the bottom."""
    rnd = random.Random(seed)
    pts = []
    for i in range(n + 1):
        x = w * i / n
        y = base - amp * (0.5 + 0.5 * math.sin(i * 1.7 + seed)) * (1 - rough) - amp * rough * rnd.random()
        pts.append((x, y))
    b = h if bottom is None else bottom
    return [(-2, b), (-2, pts[0][1])] + pts + [(w + 2, pts[-1][1]), (w + 2, b)]


# ------------------------------------------------------------------ pixel

def pixel_frame(size, inset, outline, light, face, shade, corner=True, inner=None):
    """Bevelled pixel frame: outline, light top/left, shade bottom/right, face."""
    im = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    P = im.load()
    for y in range(size):
        for x in range(size):
            edge = x == 0 or y == 0 or x == size - 1 or y == size - 1
            if corner and x in (0, size - 1) and y in (0, size - 1):
                continue
            if edge:
                P[x, y] = rgb(outline) + (255,)
            elif x == 1 or y == 1:
                P[x, y] = rgb(light) + (255,)
            elif x == size - 2 or y == size - 2:
                P[x, y] = rgb(shade) + (255,)
            else:
                P[x, y] = rgb(face) + (255,)
    if inner:
        # A second, inner line (panels): one pixel inside the bevel.
        for y in range(inset, size - inset):
            for x in range(inset, size - inset):
                if x in (inset, size - inset - 1) or y in (inset, size - inset - 1):
                    if not (x in (inset, size - inset - 1) and y in (inset, size - inset - 1)):
                        P[x, y] = rgb(inner) + (255,)
    # Rounded look: knock out the pixel next to each corner on the outline's inside.
    for cx, cy in ((1, 1), (size - 2, 1), (1, size - 2), (size - 2, size - 2)):
        P[cx, cy] = rgb(outline) + (255,)
    return im


def pixel_assets():
    t = "pixel"
    png(t, "btn", pixel_frame(12, 3, "#2b1a0b", "#fff1b0", "#ffc93c", "#d9891a"))
    png(t, "btn_hover", pixel_frame(12, 3, "#2b1a0b", "#ffffff", "#ffd966", "#e89a22"))
    png(t, "btn_press", pixel_frame(12, 3, "#2b1a0b", "#c77812", "#f2b52c", "#ffe48a"))
    png(t, "btn_off", pixel_frame(12, 3, "#1b1730", "#8b86a6", "#6d6889", "#56516f"))
    png(t, "chip", pixel_frame(10, 3, "#0d2b2a", "#9ff2e8", "#4fd1c5", "#2a9d93"))
    png(t, "btn_2", pixel_frame(12, 3, "#120d24", "#8f80dc", "#43378a", "#2f2563"))
    png(t, "btn_2_hover", pixel_frame(12, 3, "#120d24", "#ab9ef0", "#5244a3", "#382c74"))
    png(t, "panel", pixel_frame(18, 5, "#0b0817", "#4b3f86", "#231c42", "#171230", inner="#352b63"))
    # Night sky pattern: a quiet 2 × 2 dither of lighter purple pixels, seamless.
    sky = Image.new("RGBA", (32, 32), (0, 0, 0, 0))
    P = sky.load()
    rnd = random.Random(7)
    for y in range(0, 32, 2):
        for x in range(0, 32, 2):
            if (x // 2 + y // 2) % 2 == 0 and rnd.random() < 0.55:
                P[x, y] = (46, 37, 86, 255)
    for _ in range(3):
        x, y = rnd.randrange(32), rnd.randrange(32)
        P[x, y] = (88, 74, 140, 255)
    png(t, "sky", sky)
    # Landscape for the header: 320 × 90 pixel art, drawn 4× without smoothing.
    W, H = 320, 90
    im = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    rnd = random.Random(3)
    # moon with craters
    mx, my = 252, 22
    for y in range(-9, 10):
        for x in range(-9, 10):
            if x * x + y * y <= 81:
                c = (236, 226, 196) if x * x + y * y <= 64 else (196, 184, 150)
                im.putpixel((mx + x, my + y), c + (255,))
    for (cx, cy, r) in ((-3, -2, 2), (3, 3, 1), (2, -4, 1)):
        for y in range(-r, r + 1):
            for x in range(-r, r + 1):
                if x * x + y * y <= r * r:
                    im.putpixel((mx + cx + x, my + cy + y), (206, 194, 160, 255))
    # pixel clouds: stacked rows, flat bottom
    def cloud(x0, y0, w, col, hi):
        rows = [(0, w), (2, w - 4), (4, w - 9), (7, w - 16)]
        for k, (inset, ww) in enumerate(rows):
            if ww <= 0:
                continue
            for i in range(ww):
                for j in range(2):
                    yy = y0 - k * 2 - j
                    xx = x0 + inset + i + (k % 2)
                    im.putpixel((xx, yy), (hi if k == len(rows) - 1 or j == 1 and k > 0 and i < 3 else col) + (255,))
    cloud(30, 34, 34, (58, 48, 104), (74, 62, 128))
    cloud(140, 22, 24, (58, 48, 104), (74, 62, 128))
    cloud(196, 40, 40, (52, 43, 96), (68, 57, 120))
    # mountain layers: peaks with stepped slopes, light caps on the far range
    def mountains(peaks, col, cap=None, slope=0.8):
        for x in range(W):
            top = min(int(py + abs(x - px) * slope) for px, py in peaks)
            for y in range(max(0, top), H):
                c = col
                if cap and y < top + 3 and top < min(py for _, py in peaks) + 8:
                    c = cap
                im.putpixel((x, y), c + (255,))
    mountains([(18, 44), (70, 34), (122, 48), (176, 30), (232, 42), (290, 36), (334, 46)], (47, 37, 90), cap=(92, 80, 150))
    mountains([(-6, 62), (44, 54), (98, 64), (150, 52), (210, 60), (262, 50), (318, 58)], (34, 27, 68), slope=1.0)
    # pine trees in front
    x = 0
    while x < W:
        h = rnd.randint(8, 16)
        base = 86
        for j in range(h):
            half = max(0, (j * 3) // 5) // 2 + (1 if j > 2 else 0)
            for dx in range(-half, half + 1):
                xx = x + dx
                if 0 <= xx < W:
                    im.putpixel((xx, base - h + j), (21, 16, 40, 255))
        x += rnd.randint(5, 11)
    for y in range(80, H):
        for xx in range(W):
            im.putpixel((xx, y), (21, 16, 40, 255))
    # fireflies / stars above
    for _ in range(26):
        sx, sy = rnd.randrange(W), rnd.randrange(4, 48)
        if im.getpixel((sx, sy))[3] == 0:
            im.putpixel((sx, sy), (255, 236, 170, rnd.choice([120, 180, 230])))
    png(t, "land", im.resize((W * 4, H * 4), Image.NEAREST))


# ------------------------------------------------------------------ arcade

def circle_band(cx, cy, r, y1, y2, steps=10):
    """Part of a circle between two horizontal lines (y1 < y2), as a polygon."""
    y1, y2 = max(y1, cy - r), min(y2, cy + r)
    left, right = [], []
    for i in range(steps + 1):
        y = y1 + (y2 - y1) * i / steps
        dx = math.sqrt(max(0.0, r * r - (y - cy) ** 2))
        left.append((cx - dx, y))
        right.append((cx + dx, y))
    return right + left[::-1]


def arcade_assets():
    t = "arcade"
    # Retro sun: bands that get thinner and wider apart towards the horizon.
    cx, cy, r = 200, 200, 190
    cols = ["#c9443a", "#bf3a4c", "#b5325a", "#a82d65", "#982970", "#86267a", "#712482"]
    paths = []
    y = cy - r
    gap = 0
    for i, c in enumerate(cols):
        h = 46 - i * 5
        paths.append(poly(circle_band(cx, cy, r, y, y + h), c))
        gap = 3 + i * 2.2
        y += h + gap
    vector(t, "sun", 400, 400, paths)
    # City skyline along the bottom, two depths.
    def skyline(seed, base, hmin, hmax, col, alpha, w=1200):
        rnd = random.Random(seed)
        pts = [(0, 300)]
        x = 0
        while x < w:
            bw = rnd.randint(28, 70)
            bh = rnd.randint(hmin, hmax)
            top = base - bh
            pts += [(x, top), (x + bw, top)]
            if rnd.random() < 0.3:
                pts[-1:] = [(x + bw * 0.45, top), (x + bw * 0.45, top - 18), (x + bw * 0.55, top - 18), (x + bw * 0.55, top), (x + bw, top)]
            x += bw
        pts += [(w, 300)]
        return poly(pts, col, alpha)
    vector(t, "city", 1200, 300, [skyline(3, 300, 60, 150, "#1d1442", 1), skyline(8, 300, 20, 90, "#0f0b24", 1)])


# ------------------------------------------------------------------ papier

def papier_assets():
    t = "papier"
    # Paper: warm grain with short fibres, seamless.
    w = h = 256
    rnd = random.Random(0x9E3779B9)
    lum = [[rnd.random() * 0.5 for _ in range(w)] for _ in range(h)]
    for _ in range(160):
        x0, y0 = rnd.randrange(w), rnd.randrange(h)
        ln = 6 + rnd.randrange(22)
        dy = (rnd.random() - 0.5) * 0.4
        st = 0.35 + rnd.random() * 0.4
        for i in range(ln):
            x = (x0 + i) % w
            y = int(round(y0 + dy * i)) % h
            lum[y][x] += st
    im = Image.new("RGBA", (w, h))
    im.putdata([(150, 128, 96, int(min(1.0, v) * 34)) for row in lum for v in row])
    png(t, "paper", im)
    # Ornament frame (nine-slice, 120 × 120, insets 40): double rule with corner leaves.
    S = 4
    N = 120 * S
    im = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    ink = (28, 25, 20, 255)
    red = (179, 54, 31, 255)
    def rect(o, wdt, col):
        d.rectangle([o, o, N - 1 - o, N - 1 - o], outline=col, width=wdt)
    rect(6 * S, 3 * S, ink)
    rect(13 * S, int(1 * S), ink)
    # corner ornaments: a small diamond and two leaves per corner
    for fx, fy in ((0, 0), (1, 0), (0, 1), (1, 1)):
        cx = (22 if fx == 0 else 120 - 22) * S
        cy = (22 if fy == 0 else 120 - 22) * S
        r = 5 * S
        d.polygon([(cx, cy - r), (cx + r, cy), (cx, cy + r), (cx - r, cy)], fill=red)
        sx = 1 if fx == 0 else -1
        sy = 1 if fy == 0 else -1
        for k in (0, 1):
            # leaf pointing along the edge
            pts = []
            for i in range(21):
                u = i / 20
                along = 5 * S + u * 11 * S
                off = math.sin(u * math.pi) * 2.6 * S
                pts.append((along, off))
            pts2 = pts + [(a, -o) for a, o in pts[::-1]]
            if k == 0:
                q = [(cx + sx * a, cy + sy * 0 + o) for a, o in pts2]
            else:
                q = [(cx + o, cy + sy * a) for a, o in pts2]
            d.polygon(q, fill=ink)
    png(t, "ornament", im.resize((120, 120), Image.LANCZOS))
    # Double rule for the masthead: two lines and a centre diamond.
    vector(t, "rule", 1200, 24, [
        poly([(0, 6), (1200, 6), (1200, 9), (0, 9)], "#a08f70"),
        poly([(0, 14), (1200, 14), (1200, 15), (0, 15)], "#a08f70"),
    ])


# ------------------------------------------------------------------ natur

def leaf(cx, cy, ang, ln, wd):
    """Leaf as a closed curve: tip at length ln along angle ang."""
    ca, sa = math.cos(ang), math.sin(ang)
    P = lambda a, o: (cx + ca * a - sa * o, cy + sa * a + ca * o)
    p0, tip = P(0, 0), P(ln, 0)
    c1, c2 = P(ln * 0.3, wd), P(ln * 0.75, wd * 0.8)
    c3, c4 = P(ln * 0.75, -wd * 0.8), P(ln * 0.3, -wd)
    return [["M", r1(p0[0]), r1(p0[1])], ["C", r1(c1[0]), r1(c1[1]), r1(c2[0]), r1(c2[1]), r1(tip[0]), r1(tip[1])],
            ["C", r1(c3[0]), r1(c3[1]), r1(c4[0]), r1(c4[1]), r1(p0[0]), r1(p0[1])], ["Z"]]


def natur_assets():
    t = "natur"
    W, H = 1200, 320
    hills = []
    for i, (base, amp, col, seed) in enumerate([(170, 70, "#c9dcbf", 1), (215, 60, "#aecb9f", 4), (262, 46, "#94bb86", 9)]):
        rnd = random.Random(seed)
        pts = [(-20, H), (-20, base)]
        n = 7
        for k in range(n + 1):
            x = W * k / n
            y = base - amp * (0.35 + 0.65 * rnd.random())
            pts.append((x, y))
        pts += [(W + 20, base), (W + 20, H)]
        # smooth top: quadratic curves through the ridge points
        top = pts[1:-1]
        d = [["M", -20, H], ["L", r1(top[0][0]), r1(top[0][1])]]
        for a, b in zip(top, top[1:]):
            m = ((a[0] + b[0]) / 2, (a[1] + b[1]) / 2)
            d.append(["Q", r1(a[0]), r1(a[1]), r1(m[0]), r1(m[1])])
        d += [["L", r1(top[-1][0]), r1(top[-1][1])], ["L", W + 20, H], ["Z"]]
        hills.append({"d": d, "fill": col})
    vector(t, "hills", W, H, hills)
    # A sprig: curved stem with leaves on both sides.
    paths = []
    stem = [(40, 300), (90, 230), (150, 170), (220, 120), (300, 90)]
    d = [["M", 40, 300], ["C", 80, 240, 170, 150, 300, 90]]
    paths.append({"d": d, "stroke": {"color": "#7fa877", "width": 4, "cap": "round"}})
    for i, (x, y) in enumerate(stem[:-1]):
        for side in (-1, 1):
            ang = -0.65 + side * 0.9 - i * 0.05
            paths.append({"d": leaf(x + 10, y - 8, ang, 70 - i * 8, 18 - i * 1.5), "fill": "#9cc492" if side > 0 else "#86b57e"})
    paths.append({"d": leaf(300, 90, -0.45, 60, 15), "fill": "#9cc492"})
    vector(t, "sprig", 380, 320, paths)


# ------------------------------------------------------------------ winter

def winter_assets():
    t = "winter"
    W, H = 1200, 360
    paths = []
    def range_(peaks, col, cap, base=H, f=0.28):
        # sharp peaks with slightly bent slopes; caps follow both slopes
        pts = [(-10, base)]
        valleys = []
        for i, (px, py) in enumerate(peaks):
            pts.append((px, py))
            if i + 1 < len(peaks):
                nx, ny = peaks[i + 1]
                vx = (px + nx) / 2 + random.Random(i).uniform(-20, 20)
                vy = max(py, ny) + 40 + random.Random(i * 7).uniform(0, 40)
                pts.append((vx, vy))
                valleys.append((vx, vy))
        pts.append((W + 10, base))
        paths.append(poly(pts, col))
        if cap:
            for i, (px, py) in enumerate(peaks):
                lv = valleys[i - 1] if i > 0 else (px - 120, py + 110)
                rv = valleys[i] if i < len(valleys) else (px + 120, py + 110)
                a = (px + (lv[0] - px) * f, py + (lv[1] - py) * f)
                b = (px + (rv[0] - px) * f, py + (rv[1] - py) * f)
                zig = []
                for k in range(1, 5):
                    u = k / 5
                    x = b[0] + (a[0] - b[0]) * u
                    y = b[1] + (a[1] - b[1]) * u + (-7 if k % 2 else 5)
                    zig.append((x, y))
                paths.append(poly([(px, py), b] + zig + [a], cap))
    range_([(-40, 170), (120, 110), (300, 160), (470, 90), (660, 150), (830, 80), (1000, 140), (1180, 100), (1260, 150)], "#22395f", "#4a6896")
    range_([(-20, 230), (170, 180), (360, 240), (540, 170), (760, 230), (940, 175), (1120, 225), (1260, 190)], "#172b4b", "#3b5682")
    range_([(-30, 300), (200, 260), (420, 310), (650, 255), (880, 300), (1080, 262), (1260, 300)], "#0d1a30", None)
    vector(t, "peaks", W, H, paths)
    # Moon with a soft halo (rings).
    rings = []
    for i, a in enumerate([0.06, 0.08, 0.12]):
        rr = 90 - i * 18
        rings.append(smooth([(100 + rr * math.cos(k / 24 * 2 * math.pi), 100 + rr * math.sin(k / 24 * 2 * math.pi)) for k in range(24)], "#cfe3ff", a))
    rings.append(smooth([(100 + 34 * math.cos(k / 24 * 2 * math.pi), 100 + 34 * math.sin(k / 24 * 2 * math.pi)) for k in range(24)], "#5b77a3", 1))
    vector(t, "moon", 200, 200, rings)


# ------------------------------------------------------------------ kino

def kino_assets():
    t = "kino"
    # Marquee frame (nine-slice, 72 × 72, insets 18): gold band with warm bulbs.
    S = 4
    N = 72 * S
    im = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    glow = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    gd = ImageDraw.Draw(glow)
    d.rounded_rectangle([0, 0, N - 1, N - 1], radius=6 * S, fill=(120, 82, 22, 255))
    d.rounded_rectangle([2 * S, 2 * S, N - 1 - 2 * S, N - 1 - 2 * S], radius=5 * S, fill=(214, 160, 52, 255))
    d.rounded_rectangle([4 * S, 4 * S, N - 1 - 4 * S, N - 1 - 4 * S], radius=4 * S, fill=(160, 108, 30, 255))
    d.rounded_rectangle([16 * S, 16 * S, N - 1 - 16 * S, N - 1 - 16 * S], radius=2 * S, fill=(214, 160, 52, 255))
    d.rectangle([18 * S, 18 * S, N - 1 - 18 * S, N - 1 - 18 * S], fill=(0, 0, 0, 0))
    pts = set()
    for c in (10, 24, 36, 48, 62):
        pts |= {(c * S, 10 * S), (c * S, 62 * S), (10 * S, c * S), (62 * S, c * S)}
    for (x, y) in pts:
        if 4 * S <= x <= N - 4 * S and 4 * S <= y <= N - 4 * S:
            gd.ellipse([x - 6 * S, y - 6 * S, x + 6 * S, y + 6 * S], fill=(255, 214, 120, 120))
    glow = glow.filter(ImageFilter.GaussianBlur(3 * S))
    im = Image.alpha_composite(im, glow)
    d = ImageDraw.Draw(im)
    for (x, y) in pts:
        if 4 * S <= x <= N - 4 * S and 4 * S <= y <= N - 4 * S:
            d.ellipse([x - 3.2 * S, y - 3.2 * S, x + 3.2 * S, y + 3.2 * S], fill=(255, 244, 214, 255))
            d.ellipse([x - 1.6 * S, y - 2.2 * S, x + 0.4 * S, y - 0.4 * S], fill=(255, 255, 255, 255))
    png(t, "marquee", im.resize((72, 72), Image.LANCZOS))
    # Velvet curtain, left half (mirrored for the right with flip).
    paths = []
    W, H = 360, 420
    folds = 7
    for i in range(folds):
        x0 = i * W / folds
        x1 = (i + 1) * W / folds
        sw = 0.5 + 0.5 * math.sin(i * 1.3)
        col = ["#3a0c13", "#5a141e", "#721b27", "#5a141e"][i % 4]
        bottom = H - 30 + 20 * math.sin(i)
        tie = 0.55 + 0.25 * (i / folds)
        d = [["M", r1(x0), 0], ["L", r1(x1), 0],
             ["C", r1(x1 - 4), r1(H * 0.3), r1(x1 + (W - x1) * 0.15 * tie), r1(H * 0.6), r1(x1 + 6), r1(bottom)],
             ["L", r1(x0 + 8), r1(bottom + 10)],
             ["C", r1(x0 + 2), r1(H * 0.6), r1(x0 - 3), r1(H * 0.3), r1(x0), 0], ["Z"]]
        paths.append({"d": d, "fill": col})
        # highlight on each fold
        hx = (x0 + x1) / 2
        paths.append({"d": [["M", r1(hx - 3), 0], ["L", r1(hx + 3), 0], ["C", r1(hx + 2), r1(H * 0.4), r1(hx + 9), r1(H * 0.7), r1(hx + 10), r1(bottom - 6)], ["L", r1(hx + 4), r1(bottom - 4)], ["C", r1(hx + 2), r1(H * 0.7), r1(hx - 4), r1(H * 0.4), r1(hx - 3), 0], ["Z"]], "fill": "#8a2432", "alpha": 0.6})
    # pelmet with gold trim
    paths.append(poly([(0, 0), (W, 0), (W, 34), (0, 34)], "#4a0f18"))
    paths.append(poly([(0, 34), (W, 34), (W, 38), (0, 38)], "#8c6522"))
    vector(t, "curtain", W, H, paths)


def write():
    os.makedirs(HERE, exist_ok=True)
    keep = set()
    for (tpl, key), (ext, data) in sorted(OUT.items()):
        os.makedirs(os.path.join(HERE, tpl), exist_ok=True)
        p = os.path.join(HERE, tpl, f"{key}.{ext}")
        keep.add(p)
        with open(p, "wb") as f:
            f.write(data)
    for root, _, files in os.walk(HERE):
        for f in files:
            p = os.path.join(root, f)
            if root != HERE and p not in keep:
                os.remove(p)
    rs = os.path.join(HERE, "..", "..", "src", "templates.rs")
    src = open(rs).read()
    lines = []
    for (tpl, key), (ext, _) in sorted(OUT.items()):
        lines.append(f'    ("{tpl}", "{key}", include_bytes!("../templates/assets/{tpl}/{key}.{ext}")),')
    src = re.sub(r"const FILES: &\[\(&str, &str, &\[u8\]\)\] = &\[\n.*?\n\];",
                 "const FILES: &[(&str, &str, &[u8])] = &[\n" + "\n".join(lines) + "\n];", src, flags=re.S)
    open(rs, "w").write(src)
    total = sum(len(d) for _, d in OUT.values())
    print(f"{len(OUT)} files, {total / 1024:.0f} KiB")


if __name__ == "__main__":
    pixel_assets()
    arcade_assets()
    papier_assets()
    natur_assets()
    winter_assets()
    kino_assets()
    write()
