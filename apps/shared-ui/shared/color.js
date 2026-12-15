// Small color math for generated tiles: only from verified `#rrggbb` values,
// result again `#rrggbb`. No server data except the verified color.
import { isHex } from "./dom.js";

/** FNV-1a over a text – stable randomness for pattern and hue. */
export function hash(text) {
  let h = 0x811c9dc5;
  for (const ch of String(text ?? "")) {
    h ^= ch.codePointAt(0) ?? 0;
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h >>> 0;
}

/** `#rrggbb` → [h 0..360, s 0..1, l 0..1]; `null` for an invalid value. */
export function toHsl(hex) {
  if (!isHex(hex))
    return null;
  const n = parseInt(hex.slice(1), 16);
  const r = ((n >> 16) & 255) / 255;
  const g = ((n >> 8) & 255) / 255;
  const b = (n & 255) / 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  if (max === min)
    return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  let h = max === r ? (g - b) / d + (g < b ? 6 : 0) : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  h *= 60;
  return [h, s, l];
}

/** [h, s, l] → `#rrggbb`. */
export function fromHsl([h, s, l]) {
  const k = (n) => (n + h / 30) % 12;
  const a = s * Math.min(l, 1 - l);
  const f = (n) => l - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)));
  const to = (x) => Math.round(Math.max(0, Math.min(1, x)) * 255).toString(16).padStart(2, "0");
  return `#${to(f(0))}${to(f(8))}${to(f(4))}`;
}

/**
 * Two colors for a tile: base tone from the server color, hue shifted slightly
 * per name; dark enough for white text to read well (L ≤ 0.46).
 * @returns {[string, string]}
 */
export function tilePair(baseHex, name) {
  const hsl = toHsl(baseHex) ?? [228, 0.7, 0.5];
  const seed = hash(name);
  const shift = ((seed % 61) - 30);
  const h = (hsl[0] + shift + 360) % 360;
  const s = Math.min(0.85, Math.max(0.45, hsl[1]));
  const l = Math.min(0.46, Math.max(0.34, hsl[2]));
  const a = darkEnough(fromHsl([h, s, l + 0.06]));
  const b = darkEnough(fromHsl([(h + 28 + (seed % 17)) % 360, Math.min(0.9, s + 0.06), l - 0.1]));
  return [a, b];
}

/** WCAG relative luminance of `#rrggbb`. */
export function luminance(hex) {
  const n = parseInt(hex.slice(1), 16);
  const ch = (v) => {
    const c = v / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * ch((n >> 16) & 255) + 0.7152 * ch((n >> 8) & 255) + 0.0722 * ch(n & 255);
}

/** Darkens a colour until white text on it reaches 4.5:1 (WCAG AA). */
export function darkEnough(hex) {
  const hsl = toHsl(hex);
  if (!hsl)
    return hex;
  let [h, s, l] = hsl;
  let out = hex;
  while (1.05 / (luminance(out) + 0.05) < 4.5 && l > 0.05) {
    l -= 0.02;
    out = fromHsl([h, s, l]);
  }
  return out;
}
