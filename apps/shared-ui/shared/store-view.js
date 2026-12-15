// Store home page as DOM from a `StoreView` of the core: masthead (with a look), hero,
// rows and grids of tiles, category chips, text and notices. Shared by the client
// (real actions) and the FSIP Studio look preview (inert actions), so both draw the
// same. Guard elements (main button, price, age plaque) carry the class `guard`.
import { h, svgIcon } from "./dom.js";
import { t } from "./i18n/index.js";
import { plain } from "./markdown.js";
import { ratingBadge } from "./ratings.js";
import { itemTile } from "./tiles.js";
import { newsSection } from "./news-view.js";
import { ratingShort } from "./rating-view.js";
import { applyCommon, designedBlock, isDesignedKind } from "./sections.js";

/**
 * @typedef {{
 *   rt: any,
 *   libs: Map<string, any>,
 *   open: (c: any) => void,
 *   action: (c: any, lib: any, size: "l" | "s") => { el: HTMLElement },
 *   withMenu?: (el: HTMLElement, c: any) => HTMLElement,
 *   search?: (q: string, tile?: any) => void,
 *   color?: string | null,
 *   name?: string,
 * }} StoreOpts
 */

const KIND_GLYPH = { app: "kind-app", game: "kind-game", document: "open", media: "kind-media", course: "kind-course", plugin: "kind-plugin", font: "kind-font" };

const ART_VARIANTS = ["card", "cover", "capsule", "banner", "icon_grid", "ticket", "polaroid", "frame"];

/** Tile style of a block: `block.tile`, the block style's tile, or `default`. */
function tileName(o, b) {
  const st = o.rt?.style(b?.style);
  return b?.tile ?? st?.tile ?? "default";
}

/**
 * Store tile. Without a look (or with variant `row`): icon, name, one line and the
 * compact main button. With a designed variant: art area, name, line, footer with
 * the guard (plaque and main button) on its plate.
 * @param {any} c Card of the core
 * @param {StoreOpts} o
 */
export function storeCard(c, o, layout = "tile", tile = "default") {
  const summary = plain(c.summary);
  const lib = o.libs?.get(c.item_id) ?? null;
  const ts = o.rt && layout === "tile" ? o.rt.sv.tiles?.[tile] ?? o.rt.sv.tiles?.default ?? null : null;
  const art = !!ts && ART_VARIANTS.includes(ts.variant);
  const act = o.action(c, lib, "s");
  const badge = c.rating ? h("span", { class: "guard guard-pill guard-badge" }, ratingBadge(c.rating, "s")) : null;
  const title = h("span", { class: "card-title lk-heading" }, h("span", { class: "ellipsis" }, c.name), art ? null : badge);
  // Rating only when the store asks for it in its layout (`tile.rating`), quiet.
  const score = c.score && (c.score.value != null || c.score.count) ? h("span", { class: "card-score guard" }, ratingShort(c.score.scale, c.score.value, c.score.count)) : null;
  const text = h("span", { class: "card-text" }, title, summary ? h("span", { class: "card-summary lk-text" }, summary) : null, score);
  let el;
  if (art) {
    // With an icon: the icon on the art surface; without: the type symbol alone.
    const icon = c.icon ? itemTile({ serverId: c.server_id, hash: c.icon, name: c.name, color: o.color, size: "l", kind: c.kind }) : svgIcon(KIND_GLYPH[c.kind] ?? "box", "ico card-glyph");
    const artEl = h("span", { class: "card-art", attrs: { "aria-hidden": "true" } }, icon);
    o.rt.tileMask(artEl, ts);
    el = h("div", { class: `card card-${layout}`, attrs: { "data-item": c.item_id } },
      h("button", { class: "card-open", onClick: () => o.open(c), title: summary ? `${c.name}\n${summary}` : c.name, ariaLabel: c.name }, artEl, text),
      h("div", { class: "card-foot" }, badge ?? h("span"), h("span", { class: "card-act guard guard-pill" }, act.el)));
  }
  else {
    el = h("div", { class: `card card-${layout}`, attrs: { "data-item": c.item_id } },
      h("button", { class: "card-open", onClick: () => o.open(c), title: summary ? `${c.name}\n${summary}` : c.name, ariaLabel: c.name },
        itemTile({ serverId: c.server_id, hash: c.icon, name: c.name, color: o.color, size: layout === "hero" ? "l" : "m", kind: c.kind }),
        text),
      h("span", { class: `card-act${o.rt ? " guard guard-pill" : ""}` }, act.el));
  }
  if (o.rt && ts)
    o.rt.tileStyle(el, tile);
  return o.withMenu ? o.withMenu(el, c) : el;
}

function grid(cards, art) {
  return h("div", { class: art ? "card-grid card-grid-art" : "card-grid" }, ...cards);
}

function row(cards, art) {
  return h("div", { class: art ? "card-row-scroll card-row-art" : "card-row-scroll", role: "list" }, ...cards.map((c, i) => {
    c.setAttribute("role", "listitem");
    c.dataset.lkIndex = String(i);
    return c;
  }));
}

function title(b, st) {
  if (!b.title)
    return null;
  const el = h("h2", { class: "block-title lk-heading" }, h("span", { class: "ellipsis" }, b.title));
  if (st?.title?.role === "display")
    el.classList.replace("lk-heading", "lk-display");
  return el;
}

/** Hero: the first or featured item, large, with its main button. */
export function storeHero(c, o) {
  const lib = o.libs?.get(c.item_id) ?? null;
  const act = o.action(c, lib, "l");
  const summary = plain(c.summary);
  const el = h("section", { class: "hero", ariaLabel: c.name, attrs: { "data-item": c.item_id } },
    h("div", { class: "hero-text" },
      h("h2", { class: "hero-title lk-display" }, h("button", { class: "hero-open", onClick: () => o.open(c) }, c.name)),
      summary ? h("p", { class: "hero-summary lk-text" }, summary) : null,
      h("div", { class: `hero-act${o.rt ? " guard guard-pill" : ""}` }, act.el)),
    h("button", { class: "hero-art", onClick: () => o.open(c), attrs: { tabindex: "-1", "aria-hidden": "true" } },
      itemTile({ serverId: c.server_id, hash: c.icon, name: c.name, color: o.color, size: "l", kind: c.kind })));
  if (o.rt?.designed("hero"))
    o.rt.paint(el, o.rt.surface("hero"));
  return o.withMenu ? o.withMenu(el, c) : el;
}

/** Masthead of a look (draft 5.5): store name in the display role on the surface. */
export function masthead(o) {
  if (!o.rt?.designed("masthead"))
    return null;
  const el = h("header", { class: "masthead" }, h("h1", { class: "masthead-title lk-display" }, o.name ?? ""));
  o.rt.paint(el, o.rt.surface("masthead"));
  o.rt.motion(el.querySelector(".masthead-title"), [{ on: "enter", use: "rise" }]);
  return el;
}

/** One block of the layout. */
export function storeBlock(b, o, first) {
  const tile = tileName(o, b);
  const ts = o.rt?.sv.tiles?.[tile] ?? o.rt?.sv.tiles?.default;
  const art = !!ts && ART_VARIANTS.includes(ts.variant);
  const st = o.rt?.style(b.style);
  const cards = (list, layout = "tile") => list.map((c) => storeCard(c, o, layout, tile));
  // Designed blocks (change 2027-01-K1) are drawn by shared/sections.js.
  if (isDesignedKind(b.kind))
    return designedBlock(b, o, { cards, row: (els) => row(els, art), block: (c) => storeBlock(c, o, false), withMenu: o.withMenu });
  let el = null;
  switch (b.kind) {
    case "hero":
    case "featured":
      el = b.items.length ? h("div", { class: "block" }, storeHero(b.items[0], o), b.items.length > 1 ? title(b, st) : null, b.items.length > 1 ? row(cards(b.items.slice(1)), art) : null) : null;
      break;
    case "row":
      el = b.items.length ? h("section", { class: "block" }, first ? storeHero(b.items[0], o) : null, title(b, st), row(cards(b.items), art)) : null;
      break;
    case "grid":
      el = h("section", { class: "block" }, first && b.items.length ? storeHero(b.items[0], o) : null, title(b, st), b.items.length ? grid(cards(b.items), art) : h("p", { class: "text-muted" }, t("store.blockEmpty")));
      break;
    case "list":
      el = b.items.length ? h("section", { class: "block" }, title(b, st), h("div", { class: "card-list" }, ...cards(b.items, "row"))) : null;
      break;
    case "category_tiles":
      el = h("section", { class: "block" }, title(b, st), h("div", { class: "categories" }, ...b.tiles.map((x) => h("button", { class: "category", title: x.name, attrs: { "data-filter": x.filter }, onClick: () => o.search?.("", x) }, h("span", { class: "ellipsis" }, x.name)))));
      break;
    case "text":
      el = h("section", { class: "block" }, title(b, st), b.text ? h("p", { class: "lead lk-text" }, b.text) : null);
      break;
    case "news":
      el = b.news ? newsSection(b.news, o.news ?? {}, b.title) : o.preview ? h("section", { class: "block block-placeholder" }, title(b, st) ?? h("h2", { class: "block-title lk-heading" }, t("news.title")), h("p", { class: "text-muted" }, t("sec.newsPreview"))) : null;
      break;
    case "notice":
      el = h("div", { class: "note note-info guard" }, svgIcon("info"), h("span", null, b.title ? h("strong", null, b.title) : null, b.title && b.text ? " " : "", b.text ?? ""));
      break;
    default:
      return null; // search sits in the frame bar; unknown blocks are skipped
  }
  // Common fields (gap, id, place for the Studio); the style follows below.
  applyCommon(el, { ...b, style: null }, o);
  if (el && o.rt) {
    if (st)
      o.rt.paint(el, st.surface);
    else if (o.rt.designed("section") && el.tagName === "SECTION")
      o.rt.paint(el, o.rt.surface("section"));
    if (st?.motion?.length)
      o.rt.motion(el, st.motion, "content");
  }
  return el;
}

/** All blocks of a tab, with the masthead first when the look designs one. */
export function storeTab(tab, o, withMasthead) {
  const firstItems = tab.blocks.findIndex((b) => ["hero", "featured", "row", "grid"].includes(b.kind) && b.items.length);
  // A tab with designed blocks (2027-01-K1) is arranged by the store: no automatic
  // hero and no automatic masthead.
  const designed = tab.blocks.some((b) => isDesignedKind(b.kind));
  const hasHero = designed || tab.blocks.some((b) => (b.kind === "hero" || b.kind === "featured") && b.items.length);
  const out = [];
  if (withMasthead && !tab.blocks.some((b) => b.kind === "masthead")) {
    const m = masthead(o);
    if (m)
      out.push(m);
  }
  tab.blocks.forEach((b, i) => {
    const el = storeBlock(b, o, !hasHero && i === firstItems);
    if (el)
      out.push(el);
  });
  return out;
}
