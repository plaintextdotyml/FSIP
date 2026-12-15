// Designed pages (spec change 2027-01-K1): the new store layout blocks (masthead,
// poster, media_text, banner, collection, mosaic, columns, marquee, divider, spacer)
// and the custom sections of product pages (`page_blocks`). Shared by the client and
// the FSIP Studio page builder, so both draw the same.
//
// Everything arrives checked by the core: texts are set as text only, images come
// from the look (`look` key) or as verified files (`asset` hash), links are typed
// (item, tab, collection, query, url) and never buy, install or sign in. External
// links go through the app's confirm dialog (host.openLink).
import { h, setImage, svgIcon } from "./dom.js";
import { asset, openLink } from "./host.js";
import { t } from "./i18n/index.js";
import { inline, plain } from "./markdown.js";
import { itemTile } from "./tiles.js";

const md = { onLink: (url) => openLink(url) };

const GAPS = ["none", "s", "m", "l", "xl"];
const STAGE_KINDS = ["masthead", "poster", "media_text", "banner", "collection", "mosaic", "columns", "marquee", "divider", "spacer"];

/** Kinds this module draws on the store page. */
export function isDesignedKind(kind) {
  return STAGE_KINDS.includes(kind);
}

/**
 * Image of a block. `o.lookAsset(key)` loads an image of the look (→ `{url}`),
 * `o.serverId` and host.asset a verified file. Broken or missing: the figure hides.
 */
export function sectionImage(img, o, cls = "sec-img") {
  if (!img)
    return null;
  const el = h("img", { class: "sec-img-el" });
  el.alt = img.decorative ? "" : img.alt ?? "";
  el.loading = "lazy";
  el.decoding = "async";
  const fig = h("span", { class: `${cls} is-loading`, attrs: { "aria-hidden": img.decorative ? "true" : null } }, el);
  const done = (u) => {
    const url = typeof u === "string" ? u : u?.url;
    if (!url) {
      fig.classList.add("is-broken");
      return;
    }
    setImage(el, url, el.alt);
    fig.classList.remove("is-loading");
  };
  const fail = () => fig.classList.add("is-broken");
  if (img.look)
    (o.lookAsset ? Promise.resolve(o.lookAsset(img.look)) : Promise.reject(new Error("no look"))).then(done, fail);
  else if (img.asset)
    asset(o.serverId ?? "", img.asset).then(done, fail);
  else
    fail();
  return fig;
}

/** Follows a typed link. Nothing here buys, installs or signs in. */
export function followLink(l, o) {
  if (o.preview)
    return;
  switch (l.to) {
    case "item":
    case "collection":
      o.open?.({ server_id: l.server_id, item_id: l.id, name: l.label });
      break;
    case "tab":
      o.tab?.(l.id);
      break;
    case "query":
      o.results?.(l.label || t("sec.results"), l.items ?? []);
      break;
    case "url":
      if (l.url)
        openLink(l.url);
      break;
    default:
      break;
  }
}

/** A link as a quiet button (the filled accent pill is the main button's). */
export function linkButton(l, o, kind = "outline") {
  const label = l.label || (l.to === "query" ? t("sec.seeAll") : t("sec.open"));
  const icon = l.to === "url" ? "external" : "chevron-right";
  return h("button", {
    class: `sec-link sec-link-${kind}`,
    title: l.to === "url" && l.host ? t("sec.opensSite", { host: l.host }) : label,
    attrs: { "data-to": l.to, "data-link": l.id ?? l.host ?? "" },
    onClick: () => followLink(l, o),
  }, h("span", { class: "ellipsis" }, label), svgIcon(icon));
}

function links(list, o) {
  if (!list?.length)
    return null;
  return h("div", { class: "sec-links" }, ...list.map((l, i) => linkButton(l, o, i === 0 ? "outline" : "text")));
}

function eyebrow(text) {
  return text ? h("p", { class: "sec-eyebrow lk-text" }, text) : null;
}

/** Common fields: gap, id, place in the document (Studio), look style. */
export function applyCommon(el, b, o) {
  if (!el)
    return el;
  if (GAPS.includes(b.gap_before))
    el.dataset.gap = b.gap_before;
  if (b.id)
    el.dataset.blockId = b.id;
  if (b.at)
    el.dataset.at = b.at;
  if (b.span)
    el.dataset.span = String(Math.max(1, Math.min(12, b.span)));
  const st = o.rt?.style?.(b.style);
  if (st && b.kind !== "masthead") {
    o.rt.paint(el, st.surface);
    el.classList.add("sec-styled");
    if (st.motion?.length)
      o.rt.motion(el, st.motion, "content");
  }
  return el;
}

// ---------------------------------------------------------------- store blocks

function mastheadBlock(b, o) {
  const title = b.title || o.name || "";
  const img = sectionImage(b.image, o, "mh-art");
  const el = h("header", { class: "masthead mh", attrs: { "data-align": b.variant === "center" ? "center" : "start", "data-image": img ? "1" : null } },
    h("div", { class: "mh-text" },
      eyebrow(b.eyebrow),
      h("h1", { class: "masthead-title lk-display" }, title),
      b.text ? h("p", { class: "masthead-line lk-text" }, b.text) : null,
      links(b.links, o)),
    img);
  if (o.rt?.designed?.("masthead"))
    o.rt.paint(el, o.rt.surface("masthead"));
  else
    el.classList.add("mh-plain");
  const st = o.rt?.style?.(b.style);
  if (st)
    o.rt.paint(el, st.surface);
  if (o.rt)
    o.rt.motion(el.querySelector(".masthead-title"), [{ on: "enter", use: "rise" }]);
  return el;
}

function posterBlock(b, o, x) {
  const c = b.items[0];
  if (!c)
    return null;
  const lib = o.libs?.get(c.item_id) ?? null;
  const act = o.action(c, lib, "l");
  const name = b.title || c.name;
  const text = b.text ?? plain(c.summary ?? "");
  const art = sectionImage(b.image, o, "poster-art") ?? h("span", { class: "poster-art poster-art-icon", attrs: { "aria-hidden": "true" } },
    itemTile({ serverId: c.server_id, hash: c.icon, name: c.name, color: o.color, size: "l", kind: c.kind }));
  const el = h("section", { class: "poster", ariaLabel: name, attrs: { "data-item": c.item_id, "data-align": b.variant === "center" ? "center" : "start" } },
    h("div", { class: "poster-text" },
      eyebrow(b.eyebrow),
      h("h2", { class: "poster-title lk-display" }, h("button", { class: "poster-open", onClick: () => o.open(c) }, name)),
      text ? h("p", { class: "poster-line lk-text" }, text) : null,
      h("div", { class: `poster-act${o.rt ? " guard guard-pill" : ""}` }, act.el)),
    h("button", { class: "poster-art-btn", onClick: () => o.open(c), attrs: { tabindex: "-1", "aria-hidden": "true" } }, art));
  if (o.rt?.designed?.("hero") && !b.style)
    o.rt.paint(el, o.rt.surface("hero"));
  return x.withMenu ? x.withMenu(el, c) : el;
}

function mediaText(b, o, tag = "section") {
  const img = sectionImage(b.image, o, "mt-art");
  return h(tag, { class: "media-text", attrs: { "data-side": b.variant === "end" ? "end" : "start", "data-image": img ? "1" : null } },
    img,
    h("div", { class: "mt-text" },
      eyebrow(b.eyebrow),
      b.title ? h("h2", { class: "mt-title lk-heading" }, b.title) : null,
      b.text ? h("p", { class: "mt-line lk-text" }, ...inline(b.text, md)) : null,
      links(b.links, o)));
}

function banner(b, o) {
  const tone = ["accent", "inverse"].includes(b.variant) ? b.variant : "neutral";
  const img = sectionImage(b.image, o, "banner-art");
  const l = b.links?.[0] ?? null;
  return h("aside", { class: "banner", attrs: { "data-tone": tone } },
    img,
    h("p", { class: "banner-text lk-text" },
      b.title ? h("strong", { class: "banner-title" }, b.title) : null,
      b.title && b.text ? " " : null,
      b.text ? h("span", null, b.text) : null),
    l ? linkButton(l, o, tone === "neutral" ? "outline" : "on") : null);
}

function collection(b, o, x) {
  const img = sectionImage(b.image, o, "coll-art");
  const l = b.links?.[0] ?? null;
  const head = h("div", { class: "coll-head" },
    img,
    h("div", { class: "coll-text" },
      b.title ? h("h2", { class: "coll-title lk-heading" }, b.title) : null,
      b.text ? h("p", { class: "coll-line lk-text" }, b.text) : null,
      l ? linkButton(l, o, "text") : null));
  return h("section", { class: "collection" }, head, x.row(x.cards(b.items)));
}

function cell(c, o) {
  const img = sectionImage(c.image, o, "cell-art");
  const open = () => {
    if (o.preview)
      return;
    if (c.card)
      o.open(c.card);
    else if (c.link)
      followLink(c.link, o);
  };
  const icon = !img && c.card ? h("span", { class: "cell-icon", attrs: { "aria-hidden": "true" } }, itemTile({ serverId: c.card.server_id, hash: c.card.icon, name: c.card.name, color: o.color, size: c.size === "l" ? "l" : "m", kind: c.card.kind })) : null;
  return h("button", {
    class: "cell",
    title: c.text ? `${c.title}\n${plain(c.text)}` : c.title,
    attrs: { "data-size": ["m", "l"].includes(c.size) ? c.size : "s", "data-image": img ? "1" : null, "data-item": c.card?.item_id ?? null, "data-to": c.link?.to ?? null },
    onClick: open,
  }, img, icon,
  h("span", { class: "cell-text" },
    h("span", { class: "cell-title lk-heading" }, c.title),
    c.text ? h("span", { class: "cell-line lk-text" }, plain(c.text)) : null,
    c.link?.to === "url" ? svgIcon("external", "ico cell-ext") : null));
}

function mosaic(b, o) {
  return h("section", { class: "block mosaic-block" },
    b.title ? h("h2", { class: "block-title lk-heading" }, h("span", { class: "ellipsis" }, b.title)) : null,
    h("div", { class: "mosaic", attrs: { "data-n": String(b.cells.length) } }, ...b.cells.map((c) => cell(c, o))));
}

function columns(children, title, draw) {
  const n = children.length;
  const used = children.reduce((s, c) => s + (c.span ?? 0), 0);
  const free = children.filter((c) => !c.span).length;
  const each = free ? Math.max(1, Math.floor((12 - used) / free)) : 0;
  const cols = children.map((c) => {
    const inner = draw(c);
    const col = h("div", { class: "col" }, inner);
    col.dataset.span = String(Math.max(1, Math.min(12, c.span ?? each ?? Math.floor(12 / n))));
    if (c.at)
      col.dataset.at = c.at;
    return col;
  });
  return h("section", { class: "columns-block" },
    title ? h("h2", { class: "block-title lk-heading" }, h("span", { class: "ellipsis" }, title)) : null,
    h("div", { class: "columns", attrs: { "data-n": String(n) } }, ...cols));
}

/**
 * Marquee: a band of texts or tiles that runs slowly. It only runs with full motion,
 * stops with “Pause motion”, after 60 s without input and outside the view (with a
 * look the stage's director decides; without one, a small local watcher). With
 * reduced or no motion it stands still as a wrapped row.
 */
function marquee(b, o, x) {
  const items = b.lines?.length
    ? b.lines.map((s) => h("span", { class: "mq-item lk-heading" }, s))
    : (b.items ?? []).map((c) => h("button", { class: "mq-card", title: c.name, onClick: () => !o.preview && o.open(c) },
      itemTile({ serverId: c.server_id, hash: c.icon, name: c.name, color: o.color, size: "s", kind: c.kind }), h("span", { class: "ellipsis" }, c.name)));
  const copy = items.map((n) => {
    const d = n.cloneNode(true);
    if (d instanceof HTMLElement)
      d.setAttribute("tabindex", "-1");
    return d;
  });
  const track = h("div", { class: "mq-track" },
    h("div", { class: "mq-group", role: "list", ariaLabel: b.title ?? null }, ...items.map((n) => { n.setAttribute("role", "listitem"); return n; })),
    h("div", { class: "mq-group mq-copy", attrs: { "aria-hidden": "true" } }, ...copy));
  const el = h("section", { class: "marquee", attrs: { "data-speed": b.variant === "normal" ? "normal" : "slow", "data-run": "0" } }, track);
  copy.forEach((n, i) => n.addEventListener("click", () => items[i].click()));
  const set = (on) => {
    el.dataset.run = on ? "1" : "0";
  };
  if (o.rt?.director)
    o.rt.director.addMedia(el, set);
  else
    localMotion(el, set);
  void x;
  return el;
}

/** Without a look: run only with full motion, in view, with input in the last 60 s. */
function localMotion(el, set) {
  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");
  let visible = false;
  let idle = false;
  let timer = 0;
  const sync = () => set(!reduce.matches && visible && !idle && !document.hidden);
  const wake = () => {
    clearTimeout(timer);
    idle = false;
    timer = setTimeout(() => { idle = true; sync(); }, 60000);
    sync();
  };
  const io = new IntersectionObserver((es) => {
    visible = es.some((e) => e.isIntersecting);
    if (!el.isConnected) {
      io.disconnect();
      ["pointermove", "keydown", "wheel"].forEach((ev) => window.removeEventListener(ev, wake));
      return;
    }
    sync();
  });
  io.observe(el);
  ["pointermove", "keydown", "wheel"].forEach((ev) => window.addEventListener(ev, wake, { passive: true }));
  reduce.addEventListener?.("change", sync);
  wake();
}

function divider(b) {
  return h("div", { class: "sec-divider", role: "separator", attrs: { "data-label": b.title ? "1" : null } },
    b.title ? h("span", { class: "sec-divider-label" }, b.title) : null);
}

function spacer(b) {
  return h("div", { class: "sec-spacer", attrs: { "aria-hidden": "true", "data-size": ["s", "l", "xl"].includes(b.variant) ? b.variant : "m" } });
}

/**
 * One designed store block. `x`: helpers of the store renderer
 * `{ cards(list) → tile elements, row(tiles) → scroll row, block(b) → element, withMenu }`.
 */
export function designedBlock(b, o, x) {
  let el = null;
  switch (b.kind) {
    case "masthead": el = mastheadBlock(b, o); break;
    case "poster": el = posterBlock(b, o, x); break;
    case "media_text": el = mediaText(b, o); break;
    case "banner": el = banner(b, o); break;
    case "collection": el = b.items?.length ? collection(b, o, x) : null; break;
    case "mosaic": el = b.cells?.length ? mosaic(b, o) : null; break;
    case "columns": el = b.children?.length ? columns(b.children, b.title, (c) => x.block(c)) : null; break;
    case "marquee": el = marquee(b, o, x); break;
    case "divider": el = divider(b); break;
    case "spacer": el = spacer(b); break;
    default: return null;
  }
  return applyCommon(el, b, o);
}

// ---------------------------------------------------------------- product pages

function pageImage(b, o) {
  const img = sectionImage(b.image, o, "pg-img");
  if (!img)
    return null;
  return h("figure", { class: "pg-figure", attrs: { "data-width": b.variant === "wide" ? "wide" : "normal" } }, img, b.caption ? h("figcaption", { class: "lk-text" }, b.caption) : null);
}

function gallery(b, o) {
  return h("div", { class: "pg-gallery", role: "list", attrs: { "data-n": String(b.images.length) } },
    ...b.images.map((i) => h("div", { class: "pg-gallery-item", attrs: { role: "listitem" } }, sectionImage(i, o, "pg-img"))));
}

function pageSection(b, o) {
  switch (b.kind) {
    case "heading":
      return h(b.variant === "3" ? "h3" : "h2", { class: `pg-heading lk-heading${b.variant === "3" ? " pg-heading-3" : ""}` }, b.title ?? "");
    case "paragraph":
      return h("p", { class: "pg-para lk-text" }, ...inline(b.text ?? "", md));
    case "list":
      return h(b.variant === "ordered" ? "ol" : "ul", { class: "pg-list lk-text" }, ...(b.lines ?? []).map((s) => h("li", null, ...inline(s, md))));
    case "quote":
      return h("figure", { class: "pg-quote" }, h("blockquote", { class: "lk-display" }, b.text ?? ""), b.caption ? h("figcaption", { class: "lk-text" }, b.caption) : null);
    case "image":
      return pageImage(b, o);
    case "gallery":
      return gallery(b, o);
    case "media_text":
      return mediaText(b, o, "div");
    case "banner":
      return banner(b, o);
    case "columns":
      return columns(b.children ?? [], null, (c) => applyCommon(pageSection(c, o), { ...c, at: null }, o));
    case "divider":
      return divider(b);
    case "spacer":
      return spacer(b);
    default:
      return null;
  }
}

/**
 * Custom sections of a product page (`page_blocks`): below the client's header,
 * metadata strip and screenshots, above the description. The header with title,
 * main button, price and age plaque stays the client's.
 * @param {any[]} blocks
 * @param {{ rt?: any, serverId?: string, lookAsset?: (key: string) => any, open?: (c: any) => void, preview?: boolean }} o
 */
export function pageSections(blocks, o) {
  if (!blocks?.length)
    return null;
  const out = h("section", { class: "section product-page-sections", attrs: { "data-section": "page" } });
  for (const b of blocks) {
    const el = applyCommon(pageSection(b, o), b, o);
    if (el)
      out.appendChild(el);
  }
  return out.childNodes.length ? out : null;
}
