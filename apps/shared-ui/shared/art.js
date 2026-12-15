// Generated tiles. Items without an icon: a calm plate in the store colour (hue
// shifted slightly per name) with a thin symbol for the item type, never letters.
// Server tiles (`exact`) keep one or two letters in the server's colour. Text only as
// textContent; the colour only as a checked `#rrggbb` value.
import { h, setColorVar, svgIcon } from "./dom.js";

/** Symbol for the item type. */
const GLYPH = { app: "kind-app", game: "kind-game", document: "open", media: "kind-media", course: "kind-course", plugin: "kind-plugin", font: "kind-font" };
import { darkEnough, tilePair } from "./color.js";

/** Up to two letters: first letter of the first and second word. */
export function monogram(name) {
  const words = String(name ?? "").trim().split(/[\s\-_.:/]+/u).filter(Boolean);
  const first = [...(words[0] ?? "")][0] ?? "?";
  const second = words.length > 1 ? [...words[1]][0] ?? "" : "";
  const pick = /\p{L}|\p{N}/u.test(second) ? second : "";
  return (first + pick).toLocaleUpperCase();
}

/**
 * Tile for an item or server. Items without an image: type symbol on a plate in the
 * store colour; `img` (checked data: URL) replaces the content later. Servers
 * (`exact`): letters on the server's colour.
 * @param {{ name: string, color?: string | null, size?: "xs" | "s" | "m" | "l", label?: boolean, exact?: boolean, kind?: string }} o
 */
export function tile(o) {
  const base = o.color ?? "#3d5a80";
  const pair = tilePair(base, o.name);
  const fill = o.exact ? darkEnough(base) : pair[0];
  const el = h("span", { class: `tile tile-${o.size ?? "m"}${o.exact ? "" : " tile-item"}`, attrs: { "aria-hidden": o.label ? null : "true", role: o.label ? "img" : null, "aria-label": o.label ? o.name : null } },
    o.exact ? h("span", { class: "tile-mono" }, monogram(o.name)) : svgIcon(GLYPH[o.kind ?? ""] ?? "box", "ico tile-glyph"));
  setColorVar(el, "--tile", fill);
  if (!o.exact)
    setColorVar(el, "--tile-2", pair[1]);
  return el;
}

/** Replaces the content of a tile with a checked image. */
export function tileImage(el, img) {
  while (el.firstChild)
    el.removeChild(el.firstChild);
  el.classList.add("tile-img");
  el.appendChild(img);
}
