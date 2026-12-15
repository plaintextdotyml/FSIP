// Masks and edge shapes of look@1 (draft 2.5): fixed names become polygons built from
// numbers; simple paths (M, L, Q, C, Z in a 0…1 box) become an SVG clip path made with
// createElementNS. The store never supplies a string.
import { fmt, num } from "./setters.js";

const SVG_NS = "http://www.w3.org/2000/svg";

function poly(points) {
  return `polygon(${points.map(([x, y]) => `${fmt(x * 100)}% ${fmt(y * 100)}%`).join(", ")})`;
}

function closed(n, fn) {
  const pts = [];
  for (let i = 0; i < n; i++) {
    const t = (i / n) * Math.PI * 2;
    pts.push(fn(t));
  }
  return pts;
}

function blob(seed) {
  const k = [0.08, 0.06, 0.05, 0.07].map((v, i) => v * (1 + ((seed * (i + 3)) % 5) / 6));
  return poly(closed(72, (t) => {
    const r = 0.46 + k[0] * Math.sin(2 * t + seed) + k[1] * Math.cos(3 * t + seed * 2) + k[2] * Math.sin(5 * t + seed);
    return [0.5 + r * Math.cos(t), 0.5 + r * Math.sin(t)];
  }));
}

/** Named mask → CSS `clip-path` value or `border-radius` (as `{ radius }`). */
export function namedMask(name) {
  switch (name) {
    case "round": return { radius: "var(--lk-r-m, 12px)" };
    case "pill": return { radius: "999px" };
    case "squircle": return { radius: "28%" };
    case "circle": return { clip: "circle(50% at 50% 50%)" };
    case "hex": return { clip: poly([[0.25, 0], [0.75, 0], [1, 0.5], [0.75, 1], [0.25, 1], [0, 0.5]]) };
    case "octagon": return { clip: poly([[0.3, 0], [0.7, 0], [1, 0.3], [1, 0.7], [0.7, 1], [0.3, 1], [0, 0.7], [0, 0.3]]) };
    case "diamond": return { clip: poly([[0.5, 0], [1, 0.5], [0.5, 1], [0, 0.5]]) };
    case "slant_l": return { clip: poly([[0.08, 0], [1, 0], [0.92, 1], [0, 1]]) };
    case "slant_r": return { clip: poly([[0, 0], [0.92, 0], [1, 1], [0.08, 1]]) };
    case "notch": return { clip: poly([[0, 0], [0.86, 0], [1, 0.14], [1, 1], [0.14, 1], [0, 0.86]]) };
    case "tab": return { clip: poly([[0, 0.12], [0.06, 0], [0.4, 0], [0.46, 0.12], [1, 0.12], [1, 1], [0, 1]]) };
    case "ticket": return { clip: poly([[0, 0], [1, 0], [1, 0.4], [0.975, 0.43], [0.965, 0.5], [0.975, 0.57], [1, 0.6], [1, 1], [0, 1], [0, 0.6], [0.025, 0.57], [0.035, 0.5], [0.025, 0.43], [0, 0.4]]) };
    case "arch": return { clip: poly([...closed(32, (t) => [0.5 - 0.5 * Math.cos(t / 2), 0.5 - 0.5 * Math.sin(t / 2)]), [1, 0.5], [1, 1], [0, 1], [0, 0.5]]) };
    case "star": return { clip: poly(closed(10, (t) => {
      const r = Math.round(t / (Math.PI / 5)) % 2 === 0 ? 0.5 : 0.22;
      return [0.5 + r * Math.sin(t), 0.52 - r * Math.cos(t)];
    })) };
    case "heart": return { clip: poly(closed(60, (t) => {
      const x = 16 * Math.sin(t) ** 3;
      const y = 13 * Math.cos(t) - 5 * Math.cos(2 * t) - 2 * Math.cos(3 * t) - Math.cos(4 * t);
      return [0.5 + x / 34, 0.45 - y / 34];
    })) };
    case "blob_1": return { clip: blob(1) };
    case "blob_2": return { clip: blob(2) };
    case "blob_3": return { clip: blob(3) };
    case "blob_4": return { clip: blob(4) };
    default: return {};
  }
}

let clipCounter = 0;

/** Path mask → clip path in `defs` (an SVG of the stage); returns the CSS value. */
export function pathMask(defs, cmds) {
  if (!defs || !Array.isArray(cmds) || !cmds.length || cmds.length > 64)
    return null;
  const parts = [];
  for (const c of cmds) {
    const need = { M: 2, L: 2, Q: 4, C: 6, Z: 0 }[c.op];
    if (need === undefined || !Array.isArray(c.pts) || c.pts.length !== need)
      return null;
    const ns = c.pts.map((v) => num(v, -0.25, 1.25));
    if (ns.some((v) => v === null))
      return null;
    parts.push(c.op + (ns.length ? " " + ns.map(fmt).join(" ") : ""));
  }
  const id = `lk-clip-${++clipCounter}`;
  const cp = document.createElementNS(SVG_NS, "clipPath");
  cp.setAttribute("id", id);
  cp.setAttribute("clipPathUnits", "objectBoundingBox");
  const p = document.createElementNS(SVG_NS, "path");
  p.setAttribute("d", parts.join(" "));
  cp.appendChild(p);
  defs.appendChild(cp);
  return `url(#${id})`;
}

/** Edge shape at the bottom (or top) of a surface → polygon over the whole surface.
 * The edge occupies `h` px at the end; x in %, y in px from that end. */
export function edgePolygon(shape, h, top = false) {
  const H = num(h, 8, 96) ?? 32;
  const samples = [];
  const n = 48;
  for (let i = 0; i <= n; i++) {
    const x = i / n;
    let y; // 0 = full height, 1 = edge fully in (H px)
    switch (shape) {
      case "wave": y = 0.5 + 0.5 * Math.sin(x * Math.PI * 4); break;
      case "wave_soft": y = 0.5 + 0.5 * Math.sin(x * Math.PI * 2 - Math.PI / 2); break;
      case "slant_l": y = 1 - x; break;
      case "slant_r": y = x; break;
      case "curve_in": y = 1 - 4 * (x - 0.5) ** 2; break;
      case "curve_out": y = 4 * (x - 0.5) ** 2; break;
      case "zigzag": y = Math.abs(((x * 24) % 2) - 1); break;
      case "torn": y = 0.5 + 0.35 * Math.sin(x * 61) * Math.cos(x * 23); break;
      case "steps": y = Math.floor(x * 8) % 2; break;
      case "drip": y = 1 - Math.max(0, Math.sin(x * Math.PI * 6)) ** 6; break;
      default: return null;
    }
    samples.push([x, Math.min(1, Math.max(0, y))]);
  }
  const edge = samples.map(([x, y]) => `${fmt(x * 100)}% ${top ? `${fmt(y * H)}px` : `calc(100% - ${fmt(y * H)}px)`}`);
  const pts = top ? ["100% 100%", "0% 100%", ...edge] : ["0% 0%", "100% 0%", ...edge.reverse()];
  return `polygon(${pts.join(", ")})`;
}
