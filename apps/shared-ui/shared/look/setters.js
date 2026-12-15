// Typed setters of the look translator (look@1, draft 7.1): every value reaches the
// page only through CSSOM (`style.setProperty`) after a second check against fixed
// patterns and limits. Store strings never become CSS: colours are `#rrggbb` turned
// into `rgb()` by this code, numbers are finite and clamped, names come from lists.
// No style elements, no style attributes in markup, no innerHTML.

const HEX = /^#[0-9a-f]{6}$/i;
const VAR = /^--[a-z0-9-]+$/;
const DATA_URL = /^data:(image\/png|video\/webm|video\/mp4);base64,[A-Za-z0-9+/]+={0,2}$/;

/** Finite number clamped to [lo, hi]; `null` for anything else. */
export function num(v, lo, hi) {
  if (typeof v !== "number" || !Number.isFinite(v))
    return null;
  return Math.min(hi, Math.max(lo, v));
}

/** Rounded number for CSS text (at most 3 decimals, never exponent notation). */
export function fmt(v) {
  const r = Math.round(v * 1000) / 1000;
  return Object.is(r, -0) ? "0" : String(r);
}

/** `#rrggbb` check. */
export function isHex(v) {
  return typeof v === "string" && HEX.test(v);
}

/** `#rrggbb` plus alpha → `rgb(r g b / a)`; `null` if invalid. */
export function rgba(hex, alpha = 1) {
  if (!isHex(hex))
    return null;
  const n = parseInt(hex.slice(1), 16);
  const a = num(alpha, 0, 1) ?? 1;
  return `rgb(${(n >> 16) & 255} ${(n >> 8) & 255} ${n & 255} / ${fmt(a)})`;
}

/** Relative luminance of `#rrggbb`. */
export function luminance(hex) {
  const n = parseInt(hex.slice(1), 16);
  const ch = (v) => {
    const c = v / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * ch((n >> 16) & 255) + 0.7152 * ch((n >> 8) & 255) + 0.0722 * ch(n & 255);
}

/** Sets a custom property from a built value; names must be `--lk-…` or `--guard-…`. */
function setVar(el, name, value) {
  if (VAR.test(name) && (name.startsWith("--lk-") || name.startsWith("--guard-") || name === "--accent" || name === "--on-accent" || name.startsWith("--c-")))
    el.style.setProperty(name, value);
}

/** Colour variable from a checked `#rrggbb` (and alpha). */
export function setColorVar(el, name, hex, alpha = 1) {
  const v = rgba(hex, alpha);
  if (v)
    setVar(el, name, v);
}

/** Length variable in px from a finite number within limits. */
export function setLenVar(el, name, px, lo, hi) {
  const v = num(px, lo, hi);
  if (v !== null)
    setVar(el, name, `${fmt(v)}px`);
}

/** Plain number variable within limits. */
export function setNumVar(el, name, n, lo, hi) {
  const v = num(n, lo, hi);
  if (v !== null)
    setVar(el, name, fmt(v));
}

/** `data-lk-<attr>` from a fixed list; anything else removes the attribute. */
export function setEnum(el, attr, value, list) {
  const key = `lk${attr.charAt(0).toUpperCase()}${attr.slice(1)}`;
  if (/^[a-z][a-zA-Z]*$/.test(attr) && list.includes(value))
    el.dataset[key] = value;
  else
    delete el.dataset[key];
}

/** Checked `data:` URL of a file the core rebuilt; `null` otherwise. */
export function dataUrl(u) {
  return typeof u === "string" && DATA_URL.test(u) ? u : null;
}

/** CSS properties the translator may set, each with a value built by this module. */
const PROPS = new Set([
  "background-image", "background-size", "background-position", "background-repeat", "background-color",
  "box-shadow", "border-radius", "border-width", "border-style", "border-color", "clip-path",
  "opacity", "mix-blend-mode", "filter", "transform", "left", "top", "right", "bottom", "width", "height",
  "inset", "min-height", "backdrop-filter", "-webkit-backdrop-filter", "font-size", "translate",
  "border-image-source", "border-image-slice", "border-image-width", "border-image-repeat", "image-rendering",
]);

/** Sets one whitelisted property to a value this module built from numbers. */
export function setProp(el, prop, value) {
  if (PROPS.has(prop) && typeof value === "string" && !/[;{}<>\\"']/.test(value.replace(/url\("data:[^"]*"\)/g, "")))
    el.style.setProperty(prop, value);
}

/** Sets a `--lk-…` variable to a value this module built (same character rules as `setProp`). */
export function setLkVar(el, name, value) {
  if (/^--lk-[a-z0-9-]+$/.test(name) && typeof value === "string" && !/[;{}<>\\"']/.test(value.replace(/url\("data:[^"]*"\)/g, "")))
    el.style.setProperty(name, value);
}

const BLENDS = ["normal", "multiply", "screen", "overlay", "soft_light"];

/** Blend name of look@1 → CSS keyword. */
export function blend(name) {
  return BLENDS.includes(name) ? name.replace("_", "-") : "normal";
}

/** Stop list → CSS colour stops. */
function stops(list) {
  const out = [];
  for (const s of Array.isArray(list) ? list.slice(0, 160) : []) {
    const c = rgba(s.color, s.alpha);
    const at = num(s.at, 0, 1);
    if (c && at !== null)
      out.push(`${c} ${fmt(at * 100)}%`);
  }
  return out.length >= 2 ? out.join(", ") : null;
}

/** A gradient fill of the resolved look → CSS gradient text, or `null`. */
export function gradient(f) {
  const s = stops(f.stops);
  if (!s)
    return null;
  if (f.kind === "linear") {
    const a = num(f.angle, 0, 360);
    return a === null ? null : `linear-gradient(${fmt(a)}deg, ${s})`;
  }
  const at = Array.isArray(f.at) ? f.at.map((v) => num(v, 0, 1)) : [];
  if (at.length !== 2 || at.some((v) => v === null))
    return null;
  const pos = `${fmt(at[0] * 100)}% ${fmt(at[1] * 100)}%`;
  if (f.kind === "radial") {
    const r = num(f.radius, 0.05, 2);
    const shape = f.shape === "circle" ? "circle" : "ellipse";
    if (r === null)
      return null;
    const size = shape === "circle" ? `${fmt(r * 100)}vmax` : `${fmt(r * 100)}% ${fmt(r * 100)}%`;
    return `radial-gradient(${shape} ${size} at ${pos}, ${s})`;
  }
  if (f.kind === "conic") {
    const from = num(f.from, 0, 360);
    return from === null ? null : `conic-gradient(from ${fmt(from)}deg at ${pos}, ${s})`;
  }
  return null;
}

/** Shadow layers → CSS `box-shadow`. */
export function shadow(list) {
  const out = [];
  for (const s of Array.isArray(list) ? list.slice(0, 2) : []) {
    const c = rgba(s.color, num(s.alpha, 0, 0.6) ?? 0);
    const x = num(s.x, -24, 24);
    const y = num(s.y, -24, 24);
    const b = num(s.blur, 0, 48);
    const sp = num(s.spread, -8, 8);
    if (c && x !== null && y !== null && b !== null && sp !== null)
      out.push(`${fmt(x)}px ${fmt(y)}px ${fmt(b)}px ${fmt(sp)}px ${c}`);
  }
  return out.length ? out.join(", ") : null;
}
