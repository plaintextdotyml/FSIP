// Product page as DOM from a `ProductView` of the core. Order: header (icon, name,
// publisher, the one action), screenshots, a metadata strip (age plaque, version,
// platforms, type), description, what's new, information. Shared by the client (with
// real actions) and the FSIP Studio preview (action disabled), so both look the same.
import { h, svgIcon } from "./dom.js";
import { bytes, date, money } from "./format.js";
import { openLink } from "./host.js";
import { tip } from "./tip.js";
import { t, tOr } from "./i18n/index.js";
import { plain } from "./markdown.js";
import { ratingBadge, ratingText, sourceLabel } from "./ratings.js";
import { textBlocks } from "./blocks.js";
import { itemTile } from "./tiles.js";
import { newsSection } from "./news-view.js";
import { ratingSection, ratingShort } from "./rating-view.js";
import { pageSections } from "./sections.js";

/// Is the (possibly shortened) summary the start of the first paragraph? Then the
/// description already says it and the lead is left out.
function summaryInDescription(summary, blocks) {
  const lead = plain(summary).replace(/…$/, "").trim();
  const first = blocks.find((b) => b.kind === "paragraph");
  return !!lead && !!first && plain(first.text ?? "").trim().startsWith(lead);
}

/// Reasons and usage risks: translated by code, core text as fallback.
function descriptorText(d) {
  return tOr(`desc.${d.code}`, d.text);
}

export function kindText(kind) {
  return tOr(`kind.${kind}`, kind);
}

/// Platform keys (`linux/x64`) as short names (“Linux”), without duplicates.
export function platformNames(list) {
  const names = list.map((p) => tOr(`os.${String(p).split("/")[0]}`, String(p)));
  return [...new Set(names)];
}

/// Definition list (information table).
export function factList(facts) {
  return h("dl", { class: "kv" }, ...facts.filter(([, v]) => v).flatMap(([k, v, cls]) => [h("dt", null, k), h("dd", { class: cls ?? "", title: v ?? "" }, v ?? "")]));
}

export function changelogSection(id, version, blocks, key) {
  return h("section", { class: "section" },
    h("div", { class: "section-head" }, h("h2", { class: "section-title lk-heading" }, t(key)), h("span", { class: "section-meta" }, t("prod.versionShort", { version }))),
    textBlocks(id, blocks, { skipTitle: version }));
}

/// One cell of the metadata strip: small label above, value below.
function metaCell(label, value, extra = null) {
  return h("div", { class: "meta-cell" }, h("span", { class: "meta-label" }, label), h("span", { class: "meta-value" }, extra, h("span", { class: "ellipsis", title: value }, value)));
}

/// Screenshots: image blocks of the description, shown as a gallery on top.
function gallery(id, blocks) {
  const images = blocks.filter((b) => b.kind === "image" && b.asset);
  if (!images.length)
    return null;
  return h("div", { class: "gallery", role: "list", ariaLabel: t("prod.screenshots") }, ...images.map((b) => h("div", { class: "gallery-item", attrs: { role: "listitem" } }, textBlocks(id, [b]))));
}

/// Price as the country profile wants it: gross with the profile's note ("inkl. MwSt.",
/// "税込"), or net with "plus tax" (USA, Canada). Texts of the profile keep their language.
export function priceLine(p) {
  const pr = p.price;
  if (!pr)
    return null;
  const note = pr.net
    ? h("span", { class: "price-note" }, t("price.plusTax"), tip(t("price.plusTaxTip")))
    : pr.tax_note ? h("span", { class: "price-note", lang: pr.tax_note.lang }, pr.tax_note.text) : null;
  return h("p", { class: "price-line", attrs: { "data-price": pr.net ? "net" : "gross" } },
    h("span", { class: "price-amount" }, money(pr.amount, pr.currency)),
    note,
    pr.previous_lowest ? h("span", { class: "price-note" }, t("price.lowest30", { price: money(pr.previous_lowest, pr.currency) })) : null,
    pr.personalised ? h("span", { class: "price-note" }, t("price.personalised")) : null);
}

/// Mandatory page next to the price (Japan: 特定商取引法に基づく表記), with the
/// profile's own wording.
export function disclosureLink(p) {
  const l = (p.legal_links ?? []).find((x) => x.kind === "commerce_disclosure" && x.label);
  if (!l)
    return null;
  return h("button", { class: "link-btn disclosure-link", lang: l.label.lang, onClick: () => openLink(l.url) }, l.label.text);
}

/// “Add-on for FSIP Snake”: a quiet link under the title.
function relLink(label, c, o) {
  return h("span", { class: "rel-by" }, h("span", null, label), " ",
    o.rel ? h("button", { class: "link-btn", onClick: () => o.rel?.open(c), attrs: { "data-item": c.item_id } }, c.name) : h("span", null, c.name));
}

const SHOWN_ROWS = 6;

/// Rows with hairlines: icon 40 px, name, one line, the compact pill on the right.
/// More than six: “Show all 14”.
function relSection(key, cards, role, o, g) {
  if (!cards || !cards.length)
    return null;
  const list = h("div", { class: "rel-list", role: "list" });
  const row = (c) => h("div", { class: "rel-row", attrs: { role: "listitem", "data-item": c.item_id } },
    h("button", { class: "rel-open", onClick: () => o.rel?.open(c), ariaLabel: c.name, title: c.name },
      itemTile({ serverId: c.server_id, hash: c.icon, name: c.name, size: "s", kind: c.kind }),
      h("span", { class: "rel-text" }, h("span", { class: "rel-name ellipsis" }, c.name), c.summary ? h("span", { class: "rel-summary ellipsis" }, plain(c.summary)) : null)),
    h("span", { class: `rel-act${g ? " guard guard-pill" : ""}` }, o.rel?.pill(c, role) ?? null));
  cards.slice(0, SHOWN_ROWS).forEach((c) => list.appendChild(row(c)));
  const rest = cards.length > SHOWN_ROWS ? h("button", { class: "link-btn rel-all", onClick: () => {
    cards.slice(SHOWN_ROWS).forEach((c) => list.appendChild(row(c)));
    rest?.remove();
  } }, t("prod.showAll", { n: cards.length })) : null;
  return h("section", { class: `section product-rel-section${g}`, attrs: { "data-rel": role } }, h("h2", { class: "section-title lk-heading" }, t(key)), list, rest);
}

const ARRANGES = ["plain", "art_right", "art_left", "art_behind", "banner_top", "split"];

/**
 * Product page elements: `[tools, product]` (without `tools`: `[product]`).
 * @param {any} p ProductView from the core
 * @param {{ lib?: any, action: Node | null, below?: (Node | null)[], tools?: (Node | null)[], trust?: Node | null, rt?: any,
 *   rel?: { pill: (c: any, role: string) => Node | null, open: (c: any) => void, tiles: (cards: any[]) => Node | null },
 *   lookAsset?: (key: string) => any, preview?: boolean }} o
 *   `action`: the one main button with its “…” menu; `below`: notes and fields that
 *   belong to the action (license key, purchase); `tools`: back and sync state;
 *   `rt`: look runtime of the stage (look@1): the head on the surface
 *   `product_header`, guard elements on plates.
 */
export function productView(p, o) {
  const c = p.card;
  const lib = o.lib ?? null;
  const id = c.server_id;
  const r = p.age.rating;
  const below = (o.below ?? []).filter(Boolean);
  const notice = p.not_in_country ? h("p", { class: "product-notice" }, svgIcon("warning"), h("span", null, t("prod.notInCountry", { country: p.not_in_country }))) : null;
  const platforms = platformNames(p.platforms);
  const meta = [
    r ? metaCell(t("prod.m.age"), ratingText(r), ratingBadge(r, "s", null)) : null,
    p.rating?.summary?.count ? metaCell(t("fb.title"), "", ratingShort(p.rating.scale, p.rating.scale === "binary" ? p.rating.summary.up_percent : p.rating.summary.mean, p.rating.summary.count, () => document.querySelector("[data-section=ratings]")?.scrollIntoView({ block: "start" }))) : null,
    p.release ? metaCell(t("prod.f.version"), p.release.version) : null,
    metaCell(t("prod.f.platforms"), platforms.join(", ") || t("prod.allPlatforms")),
    metaCell(t("prod.f.kind"), kindText(c.kind)),
    p.developer ? metaCell(t("prod.f.developer"), p.developer) : null,
  ].filter(Boolean);
  // Supplementary facts only: what the metadata strip shows is not repeated here.
  const publisherDiffers = p.publisher && (p.publisher !== p.developer || p.verified_publisher);
  const facts = [
    [t("prod.f.publisher"), publisherDiffers ? (p.verified_publisher ? t("prod.verifiedPublisher", { name: p.publisher }) : p.publisher) : null],
    [t("prod.f.released"), p.release?.released ? date(p.release.released) : null],
    [t("prod.f.channel"), p.release && p.release.channel !== "stable" ? p.release.channel : null],
    [t("prod.f.installedVersion"), lib && lib.version !== p.release?.version ? lib.version : null],
    [t("prod.f.size"), lib && lib.size ? bytes(lib.size) : null],
    [t("prod.f.location"), lib ? lib.install_dir : null, "path"],
    [t("rate.label"), r && r.label ? r.label : null],
    [t("rate.source"), r ? sourceLabel(r) : null],
    [t("rate.issued"), r && r.issued ? date(r.issued) : null],
    [t("rate.reasons"), r && r.descriptors.length ? r.descriptors.map(descriptorText).join(", ") : null],
    [t("rate.usage"), r && r.interactive.length ? r.interactive.map(descriptorText).join(", ") : null],
    [t("prod.f.license"), p.license],
    [t("prod.f.seller"), p.seller],
    [t("prod.f.supportUntil"), p.support_until ? date(p.support_until) || p.support_until : null],
    [t("prod.f.report"), p.report_contact ? (p.report_contact === "reports" ? t("prod.reportServer") : p.report_contact) : null],
  ];
  const description = p.description.filter((b) => !(b.kind === "image" && b.asset));
  const rt = o.rt ?? null;
  const g = rt ? " guard" : "";
  const info = factList(facts);
  const head = h("header", { class: "product-head" },
    itemTile({ serverId: id, hash: c.icon, name: c.name, color: p.accent.color, size: "l", kind: c.kind }),
    h("div", { class: "product-names" },
      h("h1", { class: "ellipsis-2 lk-display", title: c.name }, c.name),
      h("p", { class: "product-by lk-text" },
        h("span", null, p.publisher || p.developer),
        !c.runs_here ? h("span", { class: `product-warn${g}` }, t("prod.otherSystem")) : null),
      c.summary && !summaryInDescription(c.summary, p.description) ? h("p", { class: "product-summary lk-text" }, plain(c.summary)) : null),
    h("div", { class: `product-action${g}` },
      p.not_in_country ? null : priceLine(p),
      p.not_in_country ? null : o.action,
      ...below,
      p.not_in_country ? null : disclosureLink(p)));
  if (rt) {
    const arrange = rt.resolved.product?.arrange;
    head.dataset.lkArrange = ARRANGES.includes(arrange) ? arrange : "plain";
    if (rt.designed("product_header"))
      rt.paint(head, rt.surface("product_header"));
    if (notice)
      notice.classList.add("guard");
  }
  const rel = p.relations ?? null;
  const by = [];
  if (rel?.base)
    by.push(relLink(t("prod.addonFor"), rel.base, o));
  if (rel?.full_version)
    by.push(relLink(t("prod.fullVersion"), rel.full_version, o));
  if (by.length)
    head.querySelector(".product-names")?.appendChild(h("p", { class: "product-rel lk-text" }, ...by));
  const article = h("article", { class: "product" },
    head,
    notice,
    gallery(id, p.description),
    h("div", { class: `meta-strip${g}` }, ...meta),
    h("div", { class: "product-body" },
      // Custom sections of the store (2027-01-K1), below the client's header.
      pageSections(p.page ?? [], { rt, serverId: id, lookAsset: o.lookAsset, open: o.rel?.open, preview: o.preview, color: p.accent?.color }),
      description.length ? h("section", { class: "section product-description lk-text" }, textBlocks(id, description, { skipTitle: c.name })) : null,
      p.release && p.release.changelog.length ? changelogSection(id, p.release.version, p.release.changelog, "prod.whatsNew") : null,
      rel ? relSection("prod.addons", rel.addons, "addon", o, g) : null,
      rel ? relSection("prod.extras", rel.extras, "extra", o, g) : null,
      rel ? relSection("prod.contains", rel.contains, "contains", o, g) : null,
      o.news ? newsSection(p.news, o.news, null, g) : null,
      o.ratings ? ratingSection(p.rating, o.ratings, g) : null,
      info.childNodes.length ? h("section", { class: `section${g}` }, h("h2", { class: "section-title" }, t("prod.details")), info) : null,
      rel && rel.more.length && o.rel ? h("section", { class: "section product-more" }, h("h2", { class: "section-title lk-heading" }, t("prod.more")), o.rel.tiles(rel.more)) : null));
  if (!o.tools)
    return [article];
  return [h("div", { class: "page-tools product-tools" }, ...o.tools.filter(Boolean)), article];
}
