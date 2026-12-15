// Age rating badges (server guide §4, age badge guidelines): only when a rating exists.
// Image source: 1) local label pack `ratings/` (not in the repository, only with
// usage rights), 2) server image verified by the core (product page only),
// 3) our own neutral text badge – no imitation of official marks.
import { h } from "./dom.js";
import { t } from "./i18n/index.js";

/** @type {Promise<Map<string, {file: string, alt: string}>> | null} */
let local = null;

/// Mapping from `ratings/ratings.json` (system + level → file); empty if missing.
export function localBadges() {
  if (!local) {
    local = fetch("ratings/ratings.json")
      .then((r) => (r.ok ? r.json() : { badges: [] }))
      .then((j) => {
        const m = new Map();
        for (const b of Array.isArray(j?.badges) ? j.badges : []) {
          const file = String(b.file ?? "");
          // Only plain file names in our own folder, only PNG/WebP.
          if (!/^[a-z0-9][a-z0-9._-]*\.(png|webp)$/i.test(file))
            continue;
          const key = `${String(b.system ?? "").toLowerCase()}-${String(b.value ?? "").toLowerCase().replace(/[ +]/g, "")}`;
          m.set(key, { file, alt: String(b.alt ?? "") });
        }
        return m;
      })
      .catch(() => new Map());
  }
  return local;
}

const SOURCES = ["authority", "iarc", "self", "store_survey"];

/// Source as short text.
export function sourceLabel(r) {
  return t(`rate.source.${SOURCES.includes(r.source) ? r.source : "unknown"}`);
}

/// Display text of the level from the fields ("USK 16"), never from the image.
export function ratingText(r) {
  const sys = r.system === "ALTER" ? t("rate.age") : r.system;
  if (r.rating_type === "exempt" || (r.value === "0" && /^\d+$/.test(r.value)))
    return t("rate.textExempt", { system: sys });
  return t("rate.text", { system: sys, value: r.value });
}

/// Text for screen readers, e.g. "USK ages 16+, stated by the provider".
function ariaText(r) {
  const age = r.min_age === null || r.min_age === undefined ? r.value : r.min_age === 0 ? t("rate.noLimit") : t("rate.ageFrom", { n: r.min_age });
  return t("rate.aria", { system: r.system, age, source: sourceLabel(r) });
}

/**
 * Neutral badge: rounded rectangle, system name on top, level below;
 * graded only by fill. `size`: `s` (20 px, level only), `m` (40 px), `l` (72 px).
 * @param {import("./types").RatingView} r
 */
export function neutralBadge(r, size = "m") {
  const value = r.rating_type === "exempt" ? "0" : r.value;
  return h("span", {
    class: `rating rating-${size} rating-${r.fill}${r.adult_only ? " rating-adult" : ""}`,
    role: "img",
    ariaLabel: ariaText(r),
    title: size === "s" ? ariaText(r) : undefined,
  },
  size === "s" ? null : h("span", { class: "rating-sys" }, r.system === "ALTER" ? t("rate.age") : r.system),
  h("span", { class: "rating-val" }, value),
  r.adult_only && size === "l" ? h("span", { class: "rating-sys" }, t("rate.adult")) : null);
}

/// Image from the local pack, if present; otherwise `null`.
function localImage(file, alt, size) {
  const img = h("img", { class: `rating-img rating-img-${size}` });
  if (/^[a-z0-9][a-z0-9._-]*\.(png|webp)$/i.test(file))
    img.src = `ratings/${file}`;
  img.alt = alt;
  return img;
}

/**
 * Badge with image precedence: local pack → (product page only) server image →
 * neutral text badge. Loads the local pack later and then replaces in place.
 * @param {import("./types").RatingView} r
 * @param {"s"|"m"|"l"} size
 * @param {string | null} serverImage verified data: URL from the core (product page only)
 */
export function ratingBadge(r, size = "m", serverImage = null) {
  const holder = h("span", { class: `rating-holder rating-holder-${size}` }, neutralBadge(r, size));
  const alt = r.badge?.alt || ariaText(r);
  localBadges().then((m) => {
    const hit = m.get(r.local_key);
    if (hit) {
      holder.replaceChildren(localImage(hit.file, hit.alt || alt, size));
      return;
    }
    if (serverImage && /^data:image\/png;base64,[A-Za-z0-9+/=]+$/.test(serverImage)) {
      const img = h("img", { class: `rating-img rating-img-${size}` });
      img.src = serverImage;
      img.alt = alt;
      img.addEventListener("error", () => holder.replaceChildren(neutralBadge(r, size)));
      holder.replaceChildren(img);
    }
  }, () => undefined);
  return holder;
}
