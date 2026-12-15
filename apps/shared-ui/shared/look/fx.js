// Ambient effects of the client (`fx@1`, draft 4.6): client code with a name and
// numbers from the look. Canvas 2D only, at most 30 frames per second, a still
// version with the same seed for reduced motion and pause. Calm by construction:
// brightness changes are slow (well under 3 per second) and small.
import { isHex, num } from "./setters.js";

/** Effects this client draws (crates/fsip-look fx.rs RENDERED). */
export const EFFECTS = ["snow", "stars", "grain", "waves", "light_rays", "particles_soft", "scanlines", "grid_floor", "vignette", "aurora"];
/** Effects that stay as a still at motion level `off`. */
export const STATIC_OK = ["grain", "vignette", "scanlines"];

function rng(seed) {
  let a = (seed >>> 0) || 1;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function rgb(hex) {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function col(c, a) {
  return `rgba(${c[0]},${c[1]},${c[2]},${Math.max(0, Math.min(1, a)).toFixed(3)})`;
}

/** Parameters with defaults and limits (crates/fsip-look fx.rs PARAMS). */
function params(p) {
  const g = (k, lo, hi, d) => num(p?.[k], lo, hi) ?? d;
  return {
    density: g("density", 0, 1, 0.5), speed: g("speed", 0, 1, 0.5), size: g("size", 0, 1, 0.5),
    wind: g("wind", -1, 1, 0), height: g("height", 0, 1, 0.5), angle: g("angle", 0, 360, 200),
    spread: g("spread", 0, 1, 0.5), intensity: g("intensity", 0, 1, 0.5), amplitude: g("amplitude", 0, 1, 0.5),
    scale: g("scale", 0, 1, 0.5), perspective: g("perspective", 0, 1, 0.5), alpha: g("alpha", 0, 1, 1),
  };
}

const MAKERS = {
  // Snow with depth: three planes (far, middle, near). Far flakes are small, slow
  // and faint; near ones are large, soft and fast (parallax). All flakes share slow
  // gusts of wind and sway on their own. Flakes are pre-drawn sprites (one per
  // colour and plane), so a frame is only drawImage calls.
  snow(ctx, w, h, p, cs, r) {
    const PLANES = [
      { share: 0.55, size: [1.2, 2.4], fall: 0.4, blur: 0.1, alpha: 0.7, sway: 4 },
      { share: 0.33, size: [2.6, 4.6], fall: 0.7, blur: 0.25, alpha: 0.95, sway: 9 },
      { share: 0.12, size: [7, 15], fall: 1.2, blur: 0.85, alpha: 0.55, sway: 16 },
    ];
    const sprite = (c, soft) => {
      const R = 32;
      const cv = document.createElement("canvas");
      cv.width = cv.height = R * 2;
      const x = cv.getContext("2d");
      const g = x.createRadialGradient(R, R, 0, R, R, R);
      const core = 0.55 - soft * 0.45;
      g.addColorStop(0, col(c, 1));
      g.addColorStop(core, col(c, 0.9));
      g.addColorStop(Math.min(0.98, core + 0.25 + soft * 0.2), col(c, 0.25));
      g.addColorStop(1, col(c, 0));
      x.fillStyle = g;
      x.fillRect(0, 0, R * 2, R * 2);
      return cv;
    };
    const sprites = PLANES.map((pl) => cs.map((c) => sprite(c, pl.blur)));
    const total = Math.min(900, Math.round((p.density * w * h) / 1100) + 16);
    const sz = 0.45 + p.size * 1.1;
    const flakes = [];
    PLANES.forEach((pl, i) => {
      const n = Math.round(total * pl.share);
      for (let k = 0; k < n; k++) {
        const ci = Math.floor(r() * cs.length);
        flakes.push({ x: r() * w, y: r() * h, s: (pl.size[0] + r() * (pl.size[1] - pl.size[0])) * sz, pl, img: sprites[i][ci],
          v: 0.75 + r() * 0.5, ph: r() * 6.283, f: 0.35 + r() * 0.7, a: 0.7 + r() * 0.3 });
      }
    });
    const fall = 18 + 70 * p.speed;
    return (t, dt) => {
      ctx.clearRect(0, 0, w, h);
      // Gusts: slow, layered waves around the base wind (never sudden).
      const gust = p.wind * 40 + Math.sin(t * 0.21) * 10 + Math.sin(t * 0.077 + 1.3) * 14;
      for (const k of flakes) {
        const depth = k.pl.fall;
        k.y += dt * fall * depth * k.v;
        k.x += dt * (gust * depth + Math.sin(t * k.f + k.ph) * k.pl.sway);
        const m = k.s * 2;
        if (k.y > h + m) { k.y = -m; k.x = r() * w; }
        if (k.x > w + m) k.x = -m;
        else if (k.x < -m) k.x = w + m;
        ctx.globalAlpha = Math.max(0, Math.min(1, p.alpha * k.pl.alpha * k.a));
        const d = k.s * 2;
        ctx.drawImage(k.img, k.x - k.s, k.y - k.s, d, d);
      }
      ctx.globalAlpha = 1;
    };
  },
  stars(ctx, w, h, p, cs, r) {
    const n = Math.min(700, Math.round((p.density * w * h) / 2200));
    const s = Array.from({ length: n }, () => ({ x: r() * w, y: r() * h, s: r() ** 3 * 1.6 * (0.5 + p.size) + 0.35, ph: r() * 6.28, rate: 0.35 + r() * 0.9, c: cs[Math.floor(r() * cs.length)] }));
    return (t) => {
      ctx.clearRect(0, 0, w, h);
      for (const k of s) {
        const tw = 0.6 + 0.4 * Math.sin(t * k.rate * (0.4 + p.speed) + k.ph);
        const a = p.alpha * tw * Math.min(1, 0.45 + k.s / 2);
        if (k.s > 1.3) {
          const g = ctx.createRadialGradient(k.x, k.y, 0, k.x, k.y, k.s * 4);
          g.addColorStop(0, col(k.c, a * 0.5));
          g.addColorStop(1, col(k.c, 0));
          ctx.fillStyle = g;
          ctx.fillRect(k.x - k.s * 4, k.y - k.s * 4, k.s * 8, k.s * 8);
        }
        ctx.fillStyle = col(k.c, a);
        ctx.beginPath();
        ctx.arc(k.x, k.y, k.s, 0, 6.283);
        ctx.fill();
      }
    };
  },
  particles_soft(ctx, w, h, p, cs, r) {
    const n = Math.min(140, Math.round((p.density * w * h) / 16000) + 4);
    const q = Array.from({ length: n }, () => ({ x: r() * w, y: r() * h, s: (4 + r() * 22) * (0.4 + p.size), v: 0.3 + r() * 0.7, ph: r() * 6.28, a: 0.25 + r() * 0.6, c: cs[Math.floor(r() * cs.length)] }));
    return (t, dt) => {
      ctx.clearRect(0, 0, w, h);
      for (const k of q) {
        k.y -= dt * (6 + 22 * p.speed) * k.v;
        k.x += dt * Math.sin(t * 0.4 + k.ph) * 8;
        if (k.y < -k.s * 2) { k.y = h + k.s * 2; k.x = r() * w; }
        const g = ctx.createRadialGradient(k.x, k.y, 0, k.x, k.y, k.s);
        const a = p.alpha * k.a * (0.75 + 0.25 * Math.sin(t * 0.5 + k.ph));
        g.addColorStop(0, col(k.c, a));
        g.addColorStop(1, col(k.c, 0));
        ctx.fillStyle = g;
        ctx.fillRect(k.x - k.s, k.y - k.s, k.s * 2, k.s * 2);
      }
    };
  },
  grain(ctx, w, h, p, _cs, r) {
    const tiles = [0, 1, 2, 3].map(() => {
      const c = document.createElement("canvas");
      c.width = 160;
      c.height = 160;
      const x = c.getContext("2d");
      const d = x.createImageData(160, 160);
      for (let i = 0; i < d.data.length; i += 4) {
        const v = Math.floor(r() * 255);
        d.data[i] = v;
        d.data[i + 1] = v;
        d.data[i + 2] = v;
        d.data[i + 3] = 255;
      }
      x.putImageData(d, 0, 0);
      return ctx.createPattern(c, "repeat");
    });
    let last = -1;
    return (t) => {
      const i = p.animate ? Math.floor(t * 8) % 4 : 0;
      if (i === last)
        return;
      last = i;
      ctx.clearRect(0, 0, w, h);
      ctx.globalAlpha = p.alpha * (0.05 + 0.13 * p.intensity);
      ctx.fillStyle = tiles[i];
      ctx.fillRect(0, 0, w, h);
      ctx.globalAlpha = 1;
    };
  },
  waves(ctx, w, h, p, cs) {
    const base = h * (1 - (0.15 + p.height * 0.55));
    return (t) => {
      ctx.clearRect(0, 0, w, h);
      for (let i = 0; i < 3; i++) {
        const amp = (6 + 26 * p.amplitude) * (1 - i * 0.2);
        const f = (0.006 + i * 0.002) * (0.6 + p.scale);
        ctx.beginPath();
        ctx.moveTo(0, h);
        for (let x = 0; x <= w + 8; x += 8) {
          const y = base + i * 12 + amp * Math.sin(x * f + t * (0.25 + p.speed * 0.8) * (i % 2 ? -1 : 1) + i * 1.7);
          ctx.lineTo(x, y);
        }
        ctx.lineTo(w, h);
        ctx.closePath();
        ctx.fillStyle = col(cs[i % cs.length], p.alpha * (0.45 - i * 0.1));
        ctx.fill();
      }
    };
  },
  light_rays(ctx, w, h, p, cs, r) {
    const n = 6;
    const rays = Array.from({ length: n }, (_, i) => ({ off: (i - n / 2) * (0.09 + p.spread * 0.12) + (r() - 0.5) * 0.05, wd: 0.03 + r() * 0.05, ph: r() * 6.28, c: cs[i % cs.length] }));
    // `angle`: direction of the light like CSS gradients (180 = down, 90 = right).
    const a0 = (p.angle * Math.PI) / 180;
    const ox = w * (0.5 - 0.6 * Math.sin(a0));
    const oy = -h * 0.15;
    const len = Math.hypot(w, h) * 1.2;
    return (t) => {
      ctx.clearRect(0, 0, w, h);
      ctx.globalCompositeOperation = "lighter";
      for (const k of rays) {
        const a = a0 + k.off + Math.sin(t * (0.15 + p.speed * 0.3) + k.ph) * 0.035;
        const g = ctx.createLinearGradient(ox, oy, ox + Math.sin(a) * len, oy - Math.cos(a) * len);
        g.addColorStop(0, col(k.c, p.alpha * 0.32 * (0.4 + p.intensity)));
        g.addColorStop(1, col(k.c, 0));
        ctx.fillStyle = g;
        ctx.beginPath();
        ctx.moveTo(ox, oy);
        ctx.lineTo(ox + Math.sin(a - k.wd) * len, oy - Math.cos(a - k.wd) * len);
        ctx.lineTo(ox + Math.sin(a + k.wd) * len, oy - Math.cos(a + k.wd) * len);
        ctx.closePath();
        ctx.fill();
      }
      ctx.globalCompositeOperation = "source-over";
    };
  },
  scanlines(ctx, w, h, p) {
    const gap = 2 + Math.round(p.scale * 4);
    let done = false;
    return () => {
      if (done)
        return;
      done = true;
      ctx.clearRect(0, 0, w, h);
      ctx.fillStyle = `rgba(0,0,0,${(p.alpha * (0.2 + 0.5 * p.intensity)).toFixed(3)})`;
      for (let y = 0; y < h; y += gap * 2)
        ctx.fillRect(0, y, w, gap);
    };
  },
  grid_floor(ctx, w, h, p, cs) {
    const horizon = h * (0.42 + 0.12 * (1 - p.perspective));
    const c1 = cs[0];
    const c2 = cs[1 % cs.length];
    return (t) => {
      ctx.clearRect(0, 0, w, h);
      const g = ctx.createLinearGradient(0, horizon, 0, h);
      g.addColorStop(0, col(c1, 0));
      g.addColorStop(0.35, col(c1, p.alpha * 0.55));
      g.addColorStop(1, col(c2, p.alpha * 0.9));
      ctx.strokeStyle = g;
      ctx.lineWidth = 1.2;
      const depth = h - horizon;
      const shift = (t * (0.15 + p.speed * 0.6)) % 1;
      ctx.beginPath();
      for (let i = 0; i < 18; i++) {
        const z = (i + shift) / 18;
        const y = horizon + depth * z * z;
        ctx.moveTo(0, y);
        ctx.lineTo(w, y);
      }
      const cx = w / 2;
      for (let i = -14; i <= 14; i++) {
        ctx.moveTo(cx + i * w * 0.012, horizon);
        ctx.lineTo(cx + i * w * 0.16, h);
      }
      ctx.stroke();
    };
  },
  vignette(ctx, w, h, p) {
    let done = false;
    return () => {
      if (done)
        return;
      done = true;
      ctx.clearRect(0, 0, w, h);
      const g = ctx.createRadialGradient(w / 2, h / 2, Math.min(w, h) * 0.3, w / 2, h / 2, Math.hypot(w, h) * 0.62);
      g.addColorStop(0, "rgba(0,0,0,0)");
      g.addColorStop(1, `rgba(0,0,0,${(p.alpha * (0.25 + 0.6 * p.intensity)).toFixed(3)})`);
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, w, h);
    };
  },
  aurora(ctx, w, h, p, cs, r) {
    const bands = [0, 1, 2].map((i) => ({ y: h * (0.12 + i * 0.12), f: 0.003 + r() * 0.003, ph: r() * 6.28, c: cs[i % cs.length] }));
    return (t) => {
      ctx.clearRect(0, 0, w, h);
      ctx.globalCompositeOperation = "lighter";
      const thick = h * (0.2 + 0.4 * p.height);
      for (const b of bands) {
        for (let x = 0; x < w; x += 6) {
          const top = b.y + Math.sin(x * b.f + t * (0.1 + p.speed * 0.35) + b.ph) * h * 0.08;
          const g = ctx.createLinearGradient(0, top, 0, top + thick);
          g.addColorStop(0, col(b.c, 0));
          g.addColorStop(0.3, col(b.c, p.alpha * 0.22));
          g.addColorStop(1, col(b.c, 0));
          ctx.fillStyle = g;
          ctx.fillRect(x, top, 6, thick);
        }
      }
      ctx.globalCompositeOperation = "source-over";
    };
  },
};

const DEFAULT_COLORS = { scanlines: ["#000000"], vignette: ["#000000"], grain: ["#808080"] };

/**
 * Effect on a canvas. `spec`: `{ fx, params, colors, seed, animate }` from the
 * resolved look (checked again here). Returns `null` for unknown names.
 */
export function createFx(canvas, spec) {
  if (!EFFECTS.includes(spec?.fx))
    return null;
  const p = { ...params(spec.params), animate: spec.animate !== false };
  const cs = (Array.isArray(spec.colors) ? spec.colors.filter(isHex).slice(0, 3) : []).map(rgb);
  const colors = cs.length ? cs : (DEFAULT_COLORS[spec.fx] ?? ["#ffffff"]).map(rgb);
  const seed = num(spec.seed, 0, 4294967295) ?? 1;
  const ctx = canvas.getContext("2d");
  let draw = null;
  let t = (seed % 97) * 0.37;
  const setup = () => {
    const rect = canvas.getBoundingClientRect();
    const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
    const w = Math.max(1, Math.round(rect.width));
    const h = Math.max(1, Math.round(rect.height));
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    draw = MAKERS[spec.fx](ctx, w, h, p, colors, rng(seed));
  };
  return {
    name: spec.fx,
    moving: !["scanlines", "vignette"].includes(spec.fx) && !(spec.fx === "grain" && !p.animate),
    /** Draws the next frame (`dt` in seconds). */
    frame(dt) {
      if (!draw)
        setup();
      t += Math.min(dt, 0.1);
      draw(t, Math.min(dt, 0.1));
    },
    /** Still version with the same seed. */
    still() {
      setup();
      draw(t, 0);
    },
    resize() {
      setup();
      draw(t, 0);
    },
  };
}
