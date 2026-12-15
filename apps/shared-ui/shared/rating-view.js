// Ratings (feedback@1, stage 1, change 2027-01-J): numbers and symbols are drawn by the
// client on its own plate; the store's labels only stand next to them. Ratings are
// statements of the store about others: no badge, no comparison across stores.
import { h, svgIcon } from "./dom.js";
import { number, percent } from "./format.js";
import { t } from "./i18n/index.js";
import { tip } from "./tip.js";

/** Short form for the metadata strip and tiles: symbol, value, count. */
export function ratingShort(scale, value, count, onClick = null) {
  if (!count && !value)
    return null;
  const ico = scale === "binary" ? "thumb-up" : scale === "stars" ? "star-fill" : null;
  const shown = value == null ? null : scale === "binary" ? percent(Number(value)) : value;
  const label = shown == null ? t("fb.countOnly", { n: number(count) }) : t(`fb.short.${scale}`, { value: shown, n: number(count) });
  const el = h(onClick ? "button" : "span", { class: "rating-short", ariaLabel: label, title: label, onClick },
    ico ? svgIcon(ico) : null,
    shown != null ? h("span", { class: "rating-value" }, shown) : null,
    h("span", { class: "rating-count" }, t("fb.count", { n: number(count) })));
  return el;
}

function bars(dist, scale) {
  const max = Math.max(1, ...dist);
  const rows = dist.map((n, i) => {
    const fill = h("span", { class: "rating-bar-fill" });
    fill.style.width = `${Math.round((n / max) * 100)}%`;
    const label = scale === "stars" ? String(i + 1) : String(i);
    return h("div", { class: "rating-bar", attrs: { role: "listitem", "aria-label": t("fb.barAria", { value: label, n: number(n) }) } },
      h("span", { class: "rating-bar-label" }, label), h("span", { class: "rating-bar-track" }, fill));
  });
  return h("div", { class: `rating-bars rating-bars-${scale}`, role: "list" }, ...(scale === "stars" ? rows.reverse() : rows));
}

function split(dist) {
  const [down, up] = dist;
  const total = Math.max(1, up + down);
  const fill = h("span", { class: "rating-split-up" });
  fill.style.width = `${Math.round((up / total) * 100)}%`;
  return h("div", { class: "rating-split", attrs: { "aria-hidden": "true" } }, fill);
}

/** Own rating: thumbs, five stars or a slider with its value. */
function rater(r, onRate) {
  const mine = r.mine;
  if (r.scale === "binary") {
    const b = (v, ico, key) => h("button", {
      class: `btn btn-sm rating-thumb${mine === v ? " is-on" : ""}`,
      attrs: { "aria-pressed": String(mine === v), "data-action": `rate-${v}` },
      ariaLabel: t(key), title: t(key), onClick: () => onRate(mine === v ? null : v),
    }, svgIcon(ico));
    return h("div", { class: "rating-rater", role: "group", ariaLabel: t("fb.yours") }, b(1, "thumb-up", "fb.up"), b(0, "thumb-down", "fb.down"));
  }
  if (r.scale === "stars") {
    const group = h("div", { class: "rating-rater rating-stars", role: "radiogroup", ariaLabel: t("fb.yours") });
    for (let v = 1; v <= 5; v++) {
      const on = mine != null && v <= mine;
      group.appendChild(h("button", {
        class: `rating-star${on ? " is-on" : ""}`, role: "radio",
        attrs: { "aria-checked": String(mine === v), "data-action": `rate-${v}` },
        ariaLabel: t("fb.stars", { n: v }), onClick: () => onRate(v),
      }, svgIcon(on ? "star-fill" : "star")));
    }
    return group;
  }
  const max = r.tenths ? 100 : 10;
  const input = h("input", { type: "range", class: "rating-range", min: "0", max: String(max), step: "1", value: String(mine ?? Math.round(max * 0.7)), attrs: { "aria-label": t("fb.yours") } });
  const shown = h("span", { class: "rating-range-value" });
  const paint = () => { shown.textContent = r.tenths ? (Number(input.value) / 10).toFixed(1) : input.value; };
  input.addEventListener("input", paint);
  paint();
  return h("div", { class: "rating-rater rating-points" }, input, shown,
    h("button", { class: "btn btn-sm", attrs: { "data-action": "rate-points" }, onClick: () => onRate(Number(input.value)) }, mine == null ? t("fb.rate") : t("fb.change")));
}

/**
 * Section “Ratings” on a guard plate. `o.rate(value|null)`, `o.load()` (unverified
 * stores load after a click), `o.signIn()`.
 */
export function ratingSection(r, o, guard = "") {
  if (!r)
    return null;
  const info = t("fb.collected", { host: r.host }) + " " + t(`fb.verify.${r.verification}`);
  const head = h("div", { class: "section-head" },
    h("h2", { class: "section-title" }, t("fb.title"), " ", tip(info)));
  const body = [];
  if (r.deferred) {
    body.push(h("button", { class: "btn btn-quiet btn-sm", attrs: { "data-action": "ratings-load" }, onClick: o.load }, t("fb.show")));
    return h("section", { class: `section rating-section${guard}`, attrs: { "data-section": "ratings" } }, head, ...body);
  }
  const s = r.summary;
  if (s && s.count) {
    const big = r.scale === "binary"
      ? (s.up_percent != null ? h("span", { class: "rating-big" }, svgIcon("thumb-up"), percent(s.up_percent)) : null)
      : (s.mean ? h("span", { class: "rating-big" }, r.scale === "stars" ? svgIcon("star-fill") : null, s.mean, r.scale === "points" ? h("span", { class: "rating-of" }, t("fb.ofTen")) : null) : null);
    const dist = s.dist.length ? (r.scale === "binary" ? split(s.dist) : bars(s.dist, r.scale)) : null;
    // The split fills from the left with thumbs up, so “up” stands on the left.
    const lo = r.scale === "binary" ? r.labels.up : r.scale === "stars" ? r.labels["1"] : r.labels.min;
    const hi = r.scale === "binary" ? r.labels.down : r.scale === "stars" ? r.labels["5"] : r.labels.max;
    body.push(h("div", { class: "rating-summary" },
      h("div", { class: "rating-figure" }, big, h("span", { class: "rating-count" }, t("fb.ratings", { n: number(s.count) }))),
      dist,
      lo || hi ? h("div", { class: "rating-labels" }, h("span", null, lo ?? ""), h("span", null, hi ?? "")) : null));
  }
  else
    body.push(h("p", { class: "text-muted rating-none" }, t("fb.none")));
  if (r.can_rate)
    body.push(h("div", { class: "rating-own" }, h("span", { class: "rating-own-label" }, t("fb.yours")), rater(r, o.rate),
      r.mine != null && r.scale !== "binary" ? h("button", { class: "btn btn-quiet btn-sm", attrs: { "data-action": "rate-remove" }, onClick: () => o.rate(null) }, t("fb.remove")) : null));
  else if (r.has_auth && o.signIn)
    body.push(h("div", { class: "rating-own" }, h("button", { class: "btn btn-sm", attrs: { "data-action": "rate-sign-in" }, onClick: o.signIn }, t("fb.signIn")),
      r.owners_only ? h("span", { class: "text-s text-muted" }, t("fb.ownersOnly")) : null));
  return h("section", { class: `section rating-section${guard}`, attrs: { "data-section": "ratings" } }, head, ...body);
}
