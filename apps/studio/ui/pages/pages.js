// Pages: a visual page builder for the store front (layout tabs and blocks) and for
// the custom sections of product pages (`page_blocks`, spec change 2027-01-K1).
// Left: tabs and the block list (add from a palette, drag and drop or move with the
// arrow buttons, duplicate, hide, schedule, delete). Middle: the live preview drawn
// with the client's own renderer (shared/store-view.js, shared/product-view.js) on
// the store's look. Right: the inspector for the selected block. Everything is data;
// the core checks it with the same rules as publishing.
import { api } from "../api.js";
import { clear, h, setImage, svgIcon } from "../shared/dom.js";
import { t, tOr } from "../shared/i18n/index.js";
import { storeTab } from "../shared/store-view.js";
import { productView } from "../shared/product-view.js";
import { stageLook } from "../shared/look/look.js";
import { actionButton } from "../shared/action.js";
import { busy, button, dropZone, pageHead } from "../form.js";
import { dialog, fail, toast } from "../ui.js";

// ---------------------------------------------------------------- palettes

/** Store blocks: kind, icon, group, new block. */
const STORE_KINDS = [
  ["masthead", "sparkle", "design", () => ({ type: "masthead", title: t("pb.new.mastheadTitle"), text: t("pb.new.mastheadText") })],
  ["poster", "star", "design", (s) => ({ type: "poster", item: s.items[0]?.id ?? "" })],
  ["media_text", "news", "design", () => ({ type: "media_text", title: t("pb.new.mtTitle"), text: t("pb.new.mtText") })],
  ["banner", "bell", "design", () => ({ type: "banner", title: t("pb.new.bannerTitle"), text: t("pb.new.bannerText") })],
  ["collection", "library", "design", (s) => ({ type: "collection", title: t("pb.new.collTitle"), source: { ids: s.items.slice(0, 4).map((x) => x.id) } })],
  ["mosaic", "store", "design", (s) => ({ type: "mosaic", cells: s.items.slice(0, 3).map((x, i) => ({ item: x.id, size: i === 0 ? "l" : "s" })) })],
  ["columns", "sidebar", "design", () => ({ type: "columns", blocks: [{ type: "text", title: t("pb.new.colA"), text: t("pb.new.colText") }, { type: "text", title: t("pb.new.colB"), text: t("pb.new.colText") }] })],
  ["marquee", "play", "design", () => ({ type: "marquee", texts: [t("pb.new.mq1"), t("pb.new.mq2"), t("pb.new.mq3")] })],
  ["divider", "grip", "design", () => ({ type: "divider" })],
  ["spacer", "chevron-down", "design", () => ({ type: "spacer", size: "m" })],
  ["hero", "star-fill", "items", () => ({ type: "featured", title: t("pb.new.featured"), source: { query: { sort: "updated", limit: 6 } } })],
  ["row", "chevron-right", "items", () => ({ type: "row", title: t("pb.new.row"), source: { query: { sort: "updated", limit: 12 } } })],
  ["grid", "box", "items", () => ({ type: "grid", title: t("pb.new.grid"), source: { query: { sort: "title", limit: 100 } } })],
  ["list", "more", "items", () => ({ type: "list", title: t("pb.new.list"), source: { query: { sort: "updated", limit: 8 } } })],
  ["category_tiles", "folder", "items", () => ({ type: "category_tiles", title: t("pb.new.categories") })],
  ["text", "news", "text", () => ({ type: "text", title: t("pb.new.textTitle"), text: t("pb.new.textText") })],
  ["notice", "info", "text", () => ({ type: "notice", text: t("pb.new.notice") })],
  ["search", "search", "text", () => ({ type: "search" })],
  ["news", "bell", "text", (s) => ({ type: "news", feed: s.items.find((x) => x.kind === "feed")?.id ?? "", limit: 3 })],
];

/** Product page sections. */
const PAGE_KINDS = [
  ["heading", "sparkle", "text", () => ({ type: "heading", text: t("pb.new.heading"), level: 2 })],
  ["paragraph", "news", "text", () => ({ type: "paragraph", text: t("pb.new.paragraph") })],
  ["list", "more", "text", () => ({ type: "list", items: [t("pb.new.li1"), t("pb.new.li2")] })],
  ["quote", "star", "text", () => ({ type: "quote", text: t("pb.new.quote"), cite: t("pb.new.cite") })],
  ["image", "box", "media", () => ({ type: "image", image: null })],
  ["gallery", "store", "media", () => ({ type: "gallery", images: [] })],
  ["media_text", "news", "design", () => ({ type: "media_text", title: t("pb.new.mtTitle"), text: t("pb.new.mtText") })],
  ["columns", "sidebar", "design", () => ({ type: "columns", blocks: [{ type: "paragraph", text: t("pb.new.colText") }, { type: "paragraph", text: t("pb.new.colText") }] })],
  ["banner", "bell", "design", () => ({ type: "banner", title: t("pb.new.bannerTitle"), text: t("pb.new.bannerText") })],
  ["divider", "grip", "design", () => ({ type: "divider" })],
  ["spacer", "chevron-down", "design", () => ({ type: "spacer", size: "m" })],
];

const STORE_COLUMN_KINDS = ["text", "notice", "media_text", "banner", "poster", "divider", "spacer"];
const PAGE_COLUMN_KINDS = ["heading", "paragraph", "list", "quote", "image", "media_text", "banner", "divider", "spacer"];
const KIND_OF_TYPE = { featured: "hero" };

const iconOf = (kinds, type) => kinds.find(([k]) => k === (KIND_OF_TYPE[type] ?? type))?.[1] ?? "box";
const kindLabel = (type) => tOr(`pb.kind.${type}`, type);

// ---------------------------------------------------------------- text helpers

/** Localized text as plain string for editing (language objects: English first). */
function txt(v) {
  if (v === null || v === undefined)
    return "";
  if (typeof v === "string")
    return v;
  return v.en ?? v.default ?? Object.values(v)[0] ?? "";
}

/** Writes an edited string back; keeps other languages of a language object. */
function setTxt(obj, key, value) {
  const cur = obj[key];
  if (!value.trim()) {
    delete obj[key];
    return;
  }
  if (cur && typeof cur === "object")
    obj[key] = { ...cur, en: value };
  else
    obj[key] = value;
}

function summaryOf(b, state) {
  const item = (id) => state.items.find((x) => x.id === id)?.name ?? id;
  const s = txt(b.title) || txt(b.text) || txt(b.label) || (b.item ? item(b.item) : "") || (b.texts ? b.texts.map(txt).join(" · ") : "")
    || (b.items && Array.isArray(b.items) && typeof b.items[0] !== "object" ? b.items.map(txt).join(" · ") : "")
    || (b.cells ? b.cells.map((c) => txt(c.title) || (c.item ? item(c.item) : txt(c.link?.label))).filter(Boolean).join(" · ") : "")
    || (b.blocks ? tOr("pb.nBlocks", "", { n: b.blocks.length }) : "")
    || (b.image?.alt ? txt(b.image.alt) : "") || (b.images ? tOr("pb.nImages", "", { n: b.images.length }) : "");
  return s.replace(/\s+/g, " ").slice(0, 80);
}

function scheduled(b) {
  return !!(b.visible && (b.visible.from || b.visible.until));
}

/** `2027-01-01T10:00:00Z` ⇄ the value of a datetime-local input (local time). */
function toLocal(iso) {
  if (!iso)
    return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime()))
    return "";
  const p = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

function fromLocal(v) {
  if (!v)
    return null;
  const d = new Date(v);
  return Number.isNaN(d.getTime()) ? null : d.toISOString().replace(/\.\d{3}Z$/, "Z");
}

const clone = (x) => JSON.parse(JSON.stringify(x));

// ---------------------------------------------------------------- inspector controls

let rowSeq = 0;
/**
 * Field row. Only a single form control goes into a <label>: a label forwards
 * every click inside it to its first control, which broke button groups
 * (segmented controls, lists) by always picking their first button.
 */
function row(label, control, hint = "") {
  const single = control instanceof HTMLInputElement || control instanceof HTMLSelectElement || control instanceof HTMLTextAreaElement;
  const extra = hint ? h("span", { class: "pb-hint" }, hint) : null;
  if (single)
    return h("label", { class: "pb-field" }, h("span", { class: "pb-label" }, label), control, extra);
  const id = `pb-l-${++rowSeq}`;
  control.setAttribute("aria-labelledby", id);
  return h("div", { class: "pb-field", role: "group", attrs: { "aria-labelledby": id } }, h("span", { class: "pb-label", attrs: { id } }, label), control, extra);
}

function textIn(obj, key, onChange, o = {}) {
  const el = o.multi ? h("textarea", { class: "input textarea pb-textarea" }) : h("input", { class: "input" });
  if (o.multi)
    el.rows = o.rows ?? 4;
  el.value = txt(obj[key]);
  if (o.max)
    el.maxLength = o.max;
  if (o.placeholder)
    el.placeholder = o.placeholder;
  el.addEventListener("input", () => {
    setTxt(obj, key, el.value);
    onChange(false);
  });
  el.addEventListener("change", () => onChange(true));
  return el;
}

function choose(obj, key, options, onChange, empty = null) {
  const el = h("select", { class: "input select" },
    ...(empty !== null ? [h("option", { value: "" }, empty)] : []),
    ...options.map(([v, l]) => h("option", { value: v }, l)));
  el.value = obj[key] ?? "";
  el.addEventListener("change", () => {
    if (el.value === "")
      delete obj[key];
    else
      obj[key] = /^\d+$/.test(el.value) && typeof options[0]?.[0] === "number" ? Number(el.value) : el.value;
    onChange(true);
  });
  return el;
}

function seg(obj, key, options, def, onChange) {
  const wrap = h("div", { class: "segmented segmented-s pb-seg", role: "radiogroup" });
  const paint = () => {
    clear(wrap);
    for (const [v, l] of options) {
      const on = (obj[key] ?? def) === v;
      wrap.appendChild(h("button", { class: "segment", role: "radio", attrs: { "aria-checked": String(on) }, onClick: () => {
        if (v === def)
          delete obj[key];
        else
          obj[key] = v;
        paint();
        onChange(true);
      } }, l));
    }
  };
  paint();
  return wrap;
}

function itemSelect(obj, key, state, onChange, kinds = null) {
  const list = state.items.filter((x) => !kinds || kinds.includes(x.kind));
  return choose(obj, key, list.map((x) => [x.id, x.name]), onChange, t("pb.pickItem"));
}

/** Item list (ids) with add, remove and order. */
function idList(ids, state, onChange) {
  const box = h("div", { class: "pb-chips" });
  const paint = () => {
    clear(box);
    ids.forEach((id, i) => {
      const name = state.items.find((x) => x.id === id)?.name ?? id;
      box.appendChild(h("span", { class: "pb-chip" }, h("span", { class: "ellipsis" }, name),
        i > 0 ? h("button", { class: "pb-chip-btn", title: t("pb.moveUp"), ariaLabel: t("pb.moveUp"), onClick: () => { [ids[i - 1], ids[i]] = [ids[i], ids[i - 1]]; paint(); onChange(true); } }, svgIcon("up")) : null,
        h("button", { class: "pb-chip-btn", title: t("pb.remove"), ariaLabel: t("pb.remove"), onClick: () => { ids.splice(i, 1); paint(); onChange(true); } }, svgIcon("close"))));
    });
    const add = h("select", { class: "input select pb-add-item", ariaLabel: t("pb.addItem") }, h("option", { value: "" }, t("pb.addItem")),
      ...state.items.filter((x) => !ids.includes(x.id)).map((x) => h("option", { value: x.id }, x.name)));
    add.addEventListener("change", () => {
      if (add.value) {
        ids.push(add.value);
        paint();
        onChange(true);
      }
    });
    box.appendChild(add);
  };
  paint();
  return box;
}

/** Source of tiles: chosen items or a query (sort, category, kind, number). */
function sourceEditor(b, state, onChange) {
  b.source ??= { query: { sort: "updated", limit: 12 } };
  const src = b.source;
  const box = h("div", { class: "pb-group" });
  const paint = () => {
    clear(box);
    const mode = src.ids ? "ids" : "query";
    box.append(seg({ mode }, "mode", [["ids", t("pb.src.ids")], ["query", t("pb.src.query")]], "x", () => undefined));
    box.firstChild?.querySelectorAll("button").forEach((btn, i) => btn.addEventListener("click", () => {
      if (i === 0 && !src.ids) {
        delete src.query; delete src.kind; delete src.filter; delete src.sort; delete src.limit; delete src.facet;
        src.ids = state.items.slice(0, 4).map((x) => x.id);
      }
      else if (i === 1 && src.ids) {
        delete src.ids;
        src.query = { sort: "updated", limit: 12 };
      }
      paint();
      onChange(true);
    }));
    if (src.ids)
      box.append(idList(src.ids, state, onChange));
    else {
      src.query ??= {};
      const q = src.query;
      const filter = (q.filter && !Array.isArray(q.filter)) ? q.filter : (q.filter = {});
      box.append(
        row(t("pb.src.sort"), choose(q, "sort", ["updated", "released", "title", "price", "popularity"].map((x) => [x, t(`pb.sort.${x}`)]), onChange)),
        row(t("pb.src.kind"), choose(filter, "kind", [...new Set(state.items.map((x) => x.kind))].map((k) => [k, tOr(`kind.${k}`, k)]), () => { if (!Object.keys(filter).length) delete q.filter; onChange(true); }, t("pb.any"))),
        row(t("pb.src.category"), textIn(filter, "category", (c) => { if (!Object.keys(filter).length) delete q.filter; onChange(c); }, { placeholder: t("pb.any") })),
        row(t("pb.src.limit"), (() => {
          const el = h("input", { class: "input input-num", type: "number", value: String(q.limit ?? 12) });
          el.min = "1";
          el.max = "100";
          el.addEventListener("change", () => { q.limit = Math.max(1, Math.min(100, Number(el.value) || 12)); onChange(true); });
          return el;
        })()));
    }
  };
  paint();
  return box;
}

/** Image: from the look's images or an uploaded file; alt text or decorative. */
function imageEditor(holder, key, ctx, onChange, required = false) {
  const box = h("div", { class: "pb-group pb-image" });
  const paint = () => {
    clear(box);
    const img = holder[key];
    const thumb = h("span", { class: "pb-thumb" });
    if (img?.look) {
      const a = ctx.assets?.[img.look];
      if (a?.url) {
        const el = h("img");
        setImage(el, a.url, "");
        thumb.appendChild(el);
      }
      else
        thumb.appendChild(h("span", { class: "text-xs text-muted" }, img.look));
    }
    else if (img?.asset)
      api.asset(img.asset).then((u) => { const el = h("img"); setImage(el, u, ""); thumb.appendChild(el); }, () => undefined);
    else
      thumb.appendChild(svgIcon("box"));
    const pick = h("select", { class: "input select", ariaLabel: t("pb.img.pick") },
      h("option", { value: "" }, required ? t("pb.img.choose") : t("pb.img.none")),
      ...(ctx.state.look_images.length ? [h("optgroup", { attrs: { label: t("pb.img.fromLook") } }, ...ctx.state.look_images.map((x) => h("option", { value: `look:${x.key}` }, x.key)))] : []),
      ...(img?.asset ? [h("option", { value: `asset:${img.asset}` }, t("pb.img.uploaded"))] : []));
    pick.value = img?.look ? `look:${img.look}` : img?.asset ? `asset:${img.asset}` : "";
    pick.addEventListener("change", () => {
      const [kind, v] = pick.value.split(/:(.*)/s);
      if (!kind) {
        if (required)
          holder[key] = null;
        else
          delete holder[key];
      }
      else {
        const alt = ctx.state.look_images.find((x) => x.key === v)?.alt ?? holder[key]?.alt ?? "";
        holder[key] = kind === "look" ? { look: v, alt } : { asset: v, alt };
      }
      paint();
      onChange(true);
    });
    const upload = dropZone(t("pb.img.upload"), t("pb.img.uploadHint"), async (paths) => {
      try {
        const r = await api.pageImageImport(paths[0]);
        holder[key] = { asset: r.hash, alt: holder[key]?.alt ?? "" };
        paint();
        onChange(true);
      }
      catch (e) {
        fail(e);
      }
    }, "pb-image-upload");
    upload.classList.add("pb-drop");
    box.append(h("div", { class: "pb-image-row" }, thumb, pick), upload);
    if (img) {
      const deco = h("label", { class: "check" }, h("input", { type: "checkbox", checked: !!img.decorative }), h("span", { class: "check-box", attrs: { "aria-hidden": "true" } }, svgIcon("check")), h("span", { class: "check-label" }, t("pb.img.decorative")));
      deco.querySelector("input")?.addEventListener("change", (e) => {
        if (e.target.checked)
          img.decorative = true;
        else
          delete img.decorative;
        paint();
        onChange(true);
      });
      if (!img.decorative)
        box.append(row(t("pb.img.alt"), textIn(img, "alt", onChange, { max: 300, placeholder: t("pb.img.altHint") })));
      box.append(deco);
    }
  };
  paint();
  return box;
}

/** Typed link: item, tab, collection, result list or website (https only). */
function linkEditor(holder, key, ctx, onChange) {
  const box = h("div", { class: "pb-group pb-link" });
  const paint = () => {
    clear(box);
    const l = holder[key];
    const to = h("select", { class: "input select", ariaLabel: t("pb.link.to") },
      h("option", { value: "" }, t("pb.link.none")),
      ...["item", "collection", "tab", "query", "url"].filter((x) => ctx.mode === "store" || x !== "tab").map((x) => h("option", { value: x }, t(`pb.link.${x}`))));
    to.value = l?.to ?? "";
    to.addEventListener("change", () => {
      if (!to.value)
        delete holder[key];
      else {
        const label = l?.label;
        holder[key] = { to: to.value, ...(label ? { label } : {}) };
        if (to.value === "item")
          holder[key].id = ctx.state.items[0]?.id ?? "";
        if (to.value === "collection")
          holder[key].id = ctx.state.items.find((x) => x.kind === "collection")?.id ?? "";
        if (to.value === "tab")
          holder[key].id = ctx.tabs()[0]?.id ?? "";
        if (to.value === "query")
          holder[key].query = { sort: "updated", limit: 24 };
        if (to.value === "url")
          holder[key].url = "https://";
      }
      paint();
      onChange(true);
    });
    box.append(to);
    if (!l)
      return;
    if (l.to === "item")
      box.append(itemSelect(l, "id", ctx.state, onChange));
    else if (l.to === "collection")
      box.append(itemSelect(l, "id", ctx.state, onChange, ["collection"]));
    else if (l.to === "tab")
      box.append(choose(l, "id", ctx.tabs().map((x) => [x.id, txt(x.title) || x.id]), onChange));
    else if (l.to === "query") {
      l.query ??= {};
      const filter = (l.query.filter && !Array.isArray(l.query.filter)) ? l.query.filter : (l.query.filter = {});
      box.append(
        choose(l.query, "sort", ["updated", "released", "title", "price"].map((x) => [x, t(`pb.sort.${x}`)]), onChange),
        textIn(filter, "category", (c) => { if (!Object.keys(filter).length) delete l.query.filter; onChange(c); }, { placeholder: t("pb.src.category") }));
    }
    else if (l.to === "url") {
      const u = textIn(l, "url", onChange, { placeholder: "https://" });
      u.type = "url";
      box.append(u, h("span", { class: "pb-hint" }, t("pb.link.urlHint")));
    }
    box.append(row(t("pb.link.label"), textIn(l, "label", onChange, { max: 40, placeholder: t("pb.link.labelHint") })));
  };
  paint();
  return box;
}

function linksEditor(b, ctx, onChange) {
  const box = h("div", { class: "pb-group" });
  const paint = () => {
    clear(box);
    (b.links ?? []).forEach((_, i) => {
      const holder = { v: b.links[i] };
      const ed = linkEditor(holder, "v", ctx, (c) => {
        if (holder.v)
          b.links[i] = holder.v;
        else {
          b.links.splice(i, 1);
          if (!b.links.length)
            delete b.links;
          paint();
        }
        onChange(c);
      });
      box.append(h("div", { class: "pb-sub" }, h("span", { class: "pb-sub-title" }, t("pb.link.n", { n: i + 1 })), ed));
    });
    if ((b.links?.length ?? 0) < 2)
      box.append(button(t("pb.link.add"), "pb-link-add", () => { (b.links ??= []).push({ to: "item", id: ctx.state.items[0]?.id ?? "" }); paint(); onChange(true); }, "quiet sm", "plus"));
  };
  paint();
  return box;
}

function linesEditor(b, key, onChange, max) {
  const el = h("textarea", { class: "input textarea pb-textarea" });
  el.rows = 5;
  el.value = (b[key] ?? []).map(txt).join("\n");
  el.addEventListener("input", () => {
    b[key] = el.value.split("\n").map((s) => s.trim()).filter(Boolean).slice(0, max);
    onChange(false);
  });
  el.addEventListener("change", () => onChange(true));
  return el;
}

function cellsEditor(b, ctx, onChange) {
  b.cells ??= [];
  const box = h("div", { class: "pb-group" });
  const paint = () => {
    clear(box);
    b.cells.forEach((c, i) => {
      const kind = c.link ? "link" : "item";
      const kindSel = seg({ k: kind }, "k", [["item", t("pb.cell.item")], ["link", t("pb.cell.link")]], "x", () => undefined);
      kindSel.querySelectorAll("button").forEach((btn, j) => btn.addEventListener("click", () => {
        if (j === 0 && c.link) { delete c.link; c.item = ctx.state.items[0]?.id ?? ""; }
        if (j === 1 && !c.link) { delete c.item; c.link = { to: "query", query: { sort: "updated" }, label: t("sec.seeAll") }; }
        paint();
        onChange(true);
      }));
      const sub = h("div", { class: "pb-sub" },
        h("div", { class: "pb-sub-head" }, h("span", { class: "pb-sub-title" }, t("pb.cell.n", { n: i + 1 })),
          h("button", { class: "pb-icon-btn", title: t("pb.remove"), ariaLabel: t("pb.remove"), onClick: () => { b.cells.splice(i, 1); paint(); onChange(true); } }, svgIcon("trash"))),
        kindSel,
        c.link ? linkEditor(c, "link", ctx, onChange) : itemSelect(c, "item", ctx.state, onChange),
        row(t("pb.f.size"), seg(c, "size", [["s", t("pb.size.s")], ["m", t("pb.size.wide")], ["l", t("pb.size.l")]], "s", onChange)),
        row(t("pb.f.title"), textIn(c, "title", onChange, { max: 120, placeholder: t("pb.cell.titleHint") })),
        row(t("pb.f.image"), imageEditor(c, "image", ctx, onChange)));
      box.append(sub);
    });
    if (b.cells.length < 7)
      box.append(button(t("pb.cell.add"), "pb-cell-add", () => { b.cells.push({ item: ctx.state.items[0]?.id ?? "" }); paint(); onChange(true); }, "quiet sm", "plus"));
  };
  paint();
  return box;
}

function galleryEditor(b, ctx, onChange) {
  b.images ??= [];
  const box = h("div", { class: "pb-group" });
  const paint = () => {
    clear(box);
    b.images.forEach((_, i) => {
      const holder = { v: b.images[i] };
      box.append(h("div", { class: "pb-sub" },
        h("div", { class: "pb-sub-head" }, h("span", { class: "pb-sub-title" }, t("pb.img.n", { n: i + 1 })),
          h("button", { class: "pb-icon-btn", title: t("pb.remove"), ariaLabel: t("pb.remove"), onClick: () => { b.images.splice(i, 1); paint(); onChange(true); } }, svgIcon("trash"))),
        imageEditor(holder, "v", ctx, (c) => { b.images[i] = holder.v; onChange(c); }, true)));
    });
    if (b.images.length < 12)
      box.append(button(t("pb.img.add"), "pb-img-add", () => { b.images.push(ctx.state.look_images[0] ? { look: ctx.state.look_images[0].key, alt: ctx.state.look_images[0].alt ?? "" } : null); paint(); onChange(true); }, "quiet sm", "plus"));
  };
  paint();
  return box;
}

/** Visibility: hidden (draft) and a time window. */
function visibilityEditor(b, onChange) {
  const box = h("div", { class: "pb-group" });
  const hidden = h("label", { class: "check" }, h("input", { type: "checkbox", checked: b.hidden === true }), h("span", { class: "check-box", attrs: { "aria-hidden": "true" } }, svgIcon("check")), h("span", { class: "check-label" }, t("pb.vis.hidden")));
  hidden.querySelector("input")?.addEventListener("change", (e) => {
    if (e.target.checked)
      b.hidden = true;
    else
      delete b.hidden;
    onChange(true);
  });
  const when = (k) => {
    const el = h("input", { class: "input", type: "datetime-local", value: toLocal(b.visible?.[k]) });
    el.addEventListener("change", () => {
      const v = fromLocal(el.value);
      b.visible ??= {};
      if (v)
        b.visible[k] = v;
      else
        delete b.visible[k];
      if (!Object.keys(b.visible).length)
        delete b.visible;
      onChange(true);
    });
    return el;
  };
  box.append(hidden, h("div", { class: "pb-two" }, row(t("pb.vis.from"), when("from")), row(t("pb.vis.until"), when("until"))));
  return box;
}

/** Inspector fields for one block. `inColumns`: a block inside `columns`. */
function inspect(b, ctx, onChange, inColumns) {
  const s = ctx.state;
  const out = [];
  const sec = (title, ...kids) => out.push(h("section", { class: "pb-section" }, h("h3", { class: "pb-section-title" }, title), ...kids.filter(Boolean)));
  const title = (max = 120) => row(t("pb.f.title"), textIn(b, "title", onChange, { max }));
  const text = (max = 600, label = "pb.f.text") => row(t(label), textIn(b, "text", onChange, { multi: true, max }));
  const eyebrow = () => row(t("pb.f.eyebrow"), textIn(b, "eyebrow", onChange, { max: 40, placeholder: t("pb.f.eyebrowHint") }));
  switch (b.type) {
    case "masthead":
      sec(t("pb.s.content"), eyebrow(), row(t("pb.f.title"), textIn(b, "title", onChange, { max: 120, placeholder: t("pb.f.storeName") })), text(),
        row(t("pb.f.align"), seg(b, "align", [["start", t("pb.align.start")], ["center", t("pb.align.center")]], "start", onChange)));
      sec(t("pb.f.image"), imageEditor(b, "image", ctx, onChange));
      sec(t("pb.f.links"), linksEditor(b, ctx, onChange));
      break;
    case "poster":
      sec(t("pb.s.content"), row(t("pb.f.item"), itemSelect(b, "item", s, onChange)), eyebrow(),
        row(t("pb.f.title"), textIn(b, "title", onChange, { max: 120, placeholder: t("pb.f.itemName") })),
        row(t("pb.f.text"), textIn(b, "text", onChange, { multi: true, max: 600, placeholder: t("pb.f.itemSummary") })),
        row(t("pb.f.align"), seg(b, "align", [["start", t("pb.align.start")], ["center", t("pb.align.center")]], "start", onChange)));
      sec(t("pb.f.image"), imageEditor(b, "image", ctx, onChange));
      break;
    case "media_text":
      sec(t("pb.s.content"), eyebrow(), title(), text(),
        row(t("pb.f.side"), seg(b, "side", [["start", t("pb.side.start")], ["end", t("pb.side.end")]], "start", onChange)));
      sec(t("pb.f.image"), imageEditor(b, "image", ctx, onChange));
      sec(t("pb.f.links"), linksEditor(b, ctx, onChange));
      break;
    case "banner":
      sec(t("pb.s.content"), title(), text(),
        row(t("pb.f.tone"), seg(b, "tone", [["neutral", t("pb.tone.neutral")], ["accent", t("pb.tone.accent")], ["inverse", t("pb.tone.inverse")]], "neutral", onChange)));
      sec(t("pb.f.link"), linkEditor(b, "link", ctx, onChange));
      sec(t("pb.f.image"), imageEditor(b, "image", ctx, onChange));
      break;
    case "collection":
      sec(t("pb.s.content"), title(), text());
      sec(t("pb.f.items"), sourceEditor(b, s, onChange));
      sec(t("pb.f.link"), linkEditor(b, "link", ctx, onChange));
      sec(t("pb.f.image"), imageEditor(b, "image", ctx, onChange));
      break;
    case "mosaic":
      sec(t("pb.s.content"), title());
      sec(t("pb.f.cells"), cellsEditor(b, ctx, onChange));
      break;
    case "columns":
      sec(t("pb.s.content"), ctx.mode === "store" ? title() : null, h("p", { class: "pb-hint" }, t("pb.columnsHint")));
      break;
    case "marquee":
      sec(t("pb.s.content"), row(t("pb.f.lines"), linesEditor(b, "texts", onChange, 12), t("pb.f.linesHint")),
        row(t("pb.f.speed"), seg(b, "speed", [["slow", t("pb.speed.slow")], ["normal", t("pb.speed.normal")]], "slow", onChange)),
        h("p", { class: "pb-hint" }, t("pb.marqueeHint")));
      break;
    case "divider":
      sec(t("pb.s.content"), row(t("pb.f.label"), textIn(b, "label", onChange, { max: 40 })));
      break;
    case "spacer":
      sec(t("pb.s.content"), row(t("pb.f.size"), seg(b, "size", [["s", "S"], ["m", "M"], ["l", "L"], ["xl", "XL"]], "m", onChange)));
      break;
    case "hero": case "featured": case "row": case "grid": case "list":
      if (ctx.mode === "store") {
        sec(t("pb.s.content"), title());
        sec(t("pb.f.items"), sourceEditor(b, s, onChange));
        break;
      }
      sec(t("pb.s.content"), row(t("pb.f.lines"), linesEditor(b, "items", onChange, 20), t("pb.f.linesHint")),
        row(t("pb.f.ordered"), seg(b, "ordered", [[false, t("pb.list.bullets")], [true, t("pb.list.numbers")]], false, onChange)));
      break;
    case "category_tiles":
      sec(t("pb.s.content"), title(), h("p", { class: "pb-hint" }, t("pb.categoriesHint")));
      break;
    case "text":
      sec(t("pb.s.content"), title(), text(2000));
      break;
    case "notice":
      sec(t("pb.s.content"), title(), text(2000));
      break;
    case "search":
      sec(t("pb.s.content"), h("p", { class: "pb-hint" }, t("pb.searchHint")));
      break;
    case "news":
      sec(t("pb.s.content"), title(), row(t("pb.f.feed"), itemSelect(b, "feed", s, onChange, ["feed"])));
      break;
    case "repeat":
      sec(t("pb.s.content"), h("p", { class: "pb-hint" }, t("pb.repeatHint")));
      break;
    case "heading":
      sec(t("pb.s.content"), row(t("pb.f.text"), textIn(b, "text", onChange, { max: 120 })),
        row(t("pb.f.level"), seg(b, "level", [[2, t("pb.level.2")], [3, t("pb.level.3")]], 2, onChange)));
      break;
    case "paragraph":
      sec(t("pb.s.content"), row(t("pb.f.text"), textIn(b, "text", onChange, { multi: true, rows: 7, max: 2000 }), t("pb.f.markdownHint")));
      break;
    case "quote":
      sec(t("pb.s.content"), text(600), row(t("pb.f.cite"), textIn(b, "cite", onChange, { max: 80 })));
      break;
    case "image":
      sec(t("pb.f.image"), imageEditor(b, "image", ctx, onChange, true), row(t("pb.f.caption"), textIn(b, "caption", onChange, { max: 300 })),
        row(t("pb.f.width"), seg(b, "width", [["normal", t("pb.width.normal")], ["wide", t("pb.width.wide")]], "normal", onChange)));
      break;
    case "gallery":
      sec(t("pb.f.images"), galleryEditor(b, ctx, onChange));
      break;
    default:
      sec(t("pb.s.content"), h("p", { class: "pb-hint" }, t("pb.unknownHint")));
  }
  const design = [];
  if (inColumns) {
    const span = h("input", { class: "input input-num", type: "number", value: b.span ? String(b.span) : "" });
    span.min = "1";
    span.max = "12";
    span.placeholder = t("pb.f.spanAuto");
    span.addEventListener("change", () => {
      const n = Number(span.value);
      if (n >= 1 && n <= 12)
        b.span = n;
      else
        delete b.span;
      onChange(true);
    });
    design.push(row(t("pb.f.span"), span, t("pb.f.spanHint")));
  }
  if (s.styles.length)
    design.push(row(t("pb.f.style"), choose(b, "style", s.styles.map((x) => [x, x]), onChange, t("pb.none"))));
  if (ctx.mode === "store" && s.tiles.length && ["hero", "featured", "row", "grid", "list", "collection", "poster"].includes(b.type))
    design.push(row(t("pb.f.tile"), choose(b, "tile", s.tiles.map((x) => [x, x]), onChange, t("pb.none"))));
  if (!inColumns)
    design.push(row(t("pb.f.gap"), seg(b, "gap_before", [["none", "0"], ["s", "S"], ["m", "M"], ["l", "L"], ["xl", "XL"]], "m", onChange)));
  design.push(row(t("pb.f.id"), textIn(b, "id", onChange, { max: 64, placeholder: t("pb.f.idHint") })));
  sec(t("pb.s.design"), ...design);
  sec(t("pb.s.visibility"), visibilityEditor(b, onChange));
  return out;
}

// ---------------------------------------------------------------- the builder

/**
 * Block editor shared by the store front and product pages.
 * @param {HTMLElement} root
 * @param {{ mode: "store" | "page", item?: string }} o
 */
export async function pageBuilder(root, o) {
  const mode = o.mode;
  const kinds = mode === "store" ? STORE_KINDS : PAGE_KINDS;
  const colKinds = mode === "store" ? STORE_COLUMN_KINDS : PAGE_COLUMN_KINDS;
  let state;
  let doc; // store: layout; page: { blocks }
  let saved = "";
  let tabIx = 0;
  let sel = null; // [i] or [i, j]
  let issues = [];
  let look = { view: null, assets: {} };
  let rt = null;
  let timer = 0;
  let width = 1280;
  let previewSeq = 0;
  const list = h("div", { class: "pb-list", role: "list", ariaLabel: t("pb.blocks") });
  const tabsBox = h("div", { class: "pb-tabs" });
  const inspector = h("div", { class: "pb-inspector", ariaLabel: t("pb.inspector") });
  const stageBox = h("div", { class: "pb-stage-box" });
  const frame = h("div", { class: "pb-frame pb-preview" }, stageBox);
  const issueBox = h("div", { class: "pb-issues", role: "status" });
  const saveBtn = button(t("pb.save"), "pb-save", async () => busy(saveBtn, save), "primary");
  const autoBtn = mode === "store" ? button(t("pb.auto"), "pb-auto", () => resetAuto(), "quiet", "undo") : null;
  const widthSeg = h("div", { class: "segmented segmented-s pb-seg", role: "radiogroup", ariaLabel: t("pb.width") });
  const addBtn = button(t("pb.add"), "pb-add", () => palette(null), "", "plus");
  const left = h("div", { class: "pb-left" }, mode === "store" ? tabsBox : null, list, h("div", { class: "pb-left-foot" }, addBtn));
  const toolbar = h("div", { class: "pb-toolbar" }, widthSeg, h("span", { class: "pb-spacer" }), issueBox);
  const middle = h("div", { class: "pb-middle" }, toolbar, frame);
  root.append(h("div", { class: `pb pb-${mode}` }, left, middle, inspector));

  const blocks = () => (mode === "store" ? doc.tabs[tabIx]?.blocks ?? [] : doc.blocks);
  const base = () => (mode === "store" ? `/tabs/${tabIx}/blocks` : "/page_blocks");
  const pathOf = (s) => (s.length === 1 ? `${base()}/${s[0]}` : `${base()}/${s[0]}/blocks/${s[1]}`);
  const at = (s) => (s ? (s.length === 1 ? blocks()[s[0]] : blocks()[s[0]]?.blocks?.[s[1]]) : null);
  const siblings = (s) => (s.length === 1 ? blocks() : blocks()[s[0]].blocks);
  const changed = () => JSON.stringify(doc) !== saved;
  const ctx = { mode, get state() { return state; }, get assets() { return look.assets; }, tabs: () => doc.tabs ?? [] };

  function markDirty() {
    saveBtn.disabled = !changed();
  }

  function touch(full) {
    markDirty();
    if (full)
      paintList();
    clearTimeout(timer);
    timer = setTimeout(preview, full ? 60 : 280);
  }

  // ---- left: tabs
  function paintTabs() {
    if (mode !== "store")
      return;
    clear(tabsBox);
    doc.tabs.forEach((x, i) => {
      tabsBox.appendChild(h("button", { class: `pb-tab${i === tabIx ? " active" : ""}`, attrs: { "aria-pressed": String(i === tabIx), "data-tab": x.id }, onClick: () => {
        tabIx = i;
        sel = null;
        paintAll();
      } }, h("span", { class: "ellipsis" }, txt(x.title) || x.id)));
    });
    tabsBox.appendChild(h("button", { class: "pb-tab pb-tab-add", title: t("pb.tab.add"), ariaLabel: t("pb.tab.add"), onClick: () => {
      let n = doc.tabs.length + 1;
      while (doc.tabs.some((x) => x.id === `tab-${n}`))
        n++;
      doc.tabs.push({ id: `tab-${n}`, title: t("pb.tab.newTitle"), blocks: [] });
      tabIx = doc.tabs.length - 1;
      sel = null;
      paintAll();
      touch(false);
    } }, svgIcon("plus")));
  }

  // ---- left: block list
  let dragFrom = null;
  function blockRow(b, s, depth) {
    const sib = siblings(s);
    const i = s[s.length - 1];
    const selected = sel && pathOf(sel) === pathOf(s);
    const badges = [b.hidden ? h("span", { class: "badge badge-muted" }, t("pb.hiddenBadge")) : null, scheduled(b) ? h("span", { class: "badge badge-info", title: [b.visible.from, b.visible.until].filter(Boolean).join(" → ") }, svgIcon("clock"), t("pb.scheduled")) : null];
    const el = h("div", { class: `pb-row${selected ? " selected" : ""}${b.hidden ? " is-hidden" : ""}${depth ? " pb-row-child" : ""}`, role: "listitem", attrs: { draggable: "true", "data-at": pathOf(s) } },
      h("span", { class: "pb-grip", attrs: { "aria-hidden": "true" } }, svgIcon("grip")),
      h("button", { class: "pb-row-main", attrs: { "aria-current": selected ? "true" : null }, onClick: () => select(s) },
        h("span", { class: "pb-row-ico" }, svgIcon(iconOf(kinds, b.type))),
        h("span", { class: "pb-row-text" }, h("span", { class: "pb-row-kind" }, kindLabel(b.type)), h("span", { class: "pb-row-sum ellipsis" }, summaryOf(b, state) || " ")),
        ...badges),
      h("span", { class: "pb-row-tools" },
        h("button", { class: "pb-icon-btn", title: t("pb.moveUp"), ariaLabel: t("pb.moveUpNamed", { name: kindLabel(b.type) }), attrs: { disabled: i === 0 ? true : null, "data-dir": "up" }, onClick: () => move(s, -1) }, svgIcon("up")),
        h("button", { class: "pb-icon-btn", title: t("pb.moveDown"), ariaLabel: t("pb.moveDownNamed", { name: kindLabel(b.type) }), attrs: { disabled: i === sib.length - 1 ? true : null, "data-dir": "down" }, onClick: () => move(s, 1) }, svgIcon("down")),
        h("button", { class: "pb-icon-btn", title: t("pb.more"), ariaLabel: t("pb.moreNamed", { name: kindLabel(b.type) }), onClick: (e) => rowMenu(s, e.currentTarget) }, svgIcon("more"))));
    el.addEventListener("dragstart", (e) => {
      dragFrom = s;
      el.classList.add("is-dragging");
      e.dataTransfer?.setData("text/plain", pathOf(s));
      if (e.dataTransfer)
        e.dataTransfer.effectAllowed = "move";
    });
    el.addEventListener("dragend", () => {
      dragFrom = null;
      el.classList.remove("is-dragging");
      list.querySelectorAll(".drop-before, .drop-after").forEach((x) => x.classList.remove("drop-before", "drop-after"));
    });
    el.addEventListener("dragover", (e) => {
      if (!dragFrom || dragFrom.length !== s.length || (s.length === 2 && dragFrom[0] !== s[0]))
        return;
      e.preventDefault();
      const r = el.getBoundingClientRect();
      const after = e.clientY > r.top + r.height / 2;
      el.classList.toggle("drop-after", after);
      el.classList.toggle("drop-before", !after);
    });
    el.addEventListener("dragleave", () => el.classList.remove("drop-before", "drop-after"));
    el.addEventListener("drop", (e) => {
      e.preventDefault();
      if (!dragFrom)
        return;
      const after = el.classList.contains("drop-after");
      el.classList.remove("drop-before", "drop-after");
      const from = dragFrom[dragFrom.length - 1];
      let to = i + (after ? 1 : 0);
      if (from < to)
        to--;
      if (from === to)
        return;
      const [moved] = sib.splice(from, 1);
      sib.splice(to, 0, moved);
      sel = s.length === 1 ? [to] : [s[0], to];
      touch(true);
      paintInspector();
    });
    return el;
  }

  function paintList() {
    clear(list);
    const bl = blocks();
    if (!bl.length)
      list.appendChild(h("div", { class: "pb-empty" }, svgIcon("plus", "ico ico-l"), h("p", null, t("pb.emptyList")), button(t("pb.add"), "pb-add-empty", () => palette(null), "sm")));
    bl.forEach((b, i) => {
      list.appendChild(blockRow(b, [i], 0));
      if (b.type === "columns") {
        (b.blocks ?? []).forEach((c, j) => list.appendChild(blockRow(c, [i, j], 1)));
        if ((b.blocks ?? []).length < 4)
          list.appendChild(h("button", { class: "pb-add-child", attrs: { "data-action": "pb-add-column" }, onClick: () => palette(i) }, svgIcon("plus"), t("pb.addColumn")));
      }
    });
  }

  function move(s, d) {
    const sib = siblings(s);
    const i = s[s.length - 1];
    const j = i + d;
    if (j < 0 || j >= sib.length)
      return;
    [sib[i], sib[j]] = [sib[j], sib[i]];
    sel = s.length === 1 ? [j] : [s[0], j];
    touch(true);
    paintInspector();
    const btn = list.querySelector(`[data-at="${pathOf(sel)}"] [data-dir="${d < 0 ? "up" : "down"}"]`);
    if (btn instanceof HTMLButtonElement && !btn.disabled)
      btn.focus();
    else
      list.querySelector(`[data-at="${pathOf(sel)}"] .pb-row-main`)?.focus();
  }

  function rowMenu(s, anchor) {
    const b = at(s);
    import("../shared/menu.js").then(({ openMenu }) => openMenu({
      anchor,
      label: kindLabel(b.type),
      items: [
        { label: t("pb.duplicate"), icon: "copy", onSelect: () => { const sib = siblings(s); const c = clone(b); delete c.id; sib.splice(s[s.length - 1] + 1, 0, c); sel = s.length === 1 ? [s[0] + 1] : [s[0], s[1] + 1]; touch(true); paintInspector(); } },
        { label: b.hidden ? t("pb.show") : t("pb.hide"), icon: b.hidden ? "check" : "close", onSelect: () => { if (b.hidden) delete b.hidden; else b.hidden = true; touch(true); paintInspector(); } },
        { label: t("pb.schedule"), icon: "clock", onSelect: () => { select(s); inspector.querySelector("input[type='datetime-local']")?.focus(); } },
        "separator",
        { label: t("pb.delete"), icon: "trash", danger: true, onSelect: () => remove(s) },
      ],
    }));
  }

  async function remove(s) {
    const b = at(s);
    const ok = await dialog(t("pb.deleteTitle", { kind: kindLabel(b.type) }), [h("p", null, t("pb.deleteText"))], [{ label: t("pb.delete"), value: "yes", kind: "danger" }], { tone: "danger" });
    if (!ok)
      return;
    siblings(s).splice(s[s.length - 1], 1);
    sel = null;
    touch(true);
    paintInspector();
  }

  /** Palette of blocks; `into`: index of a `columns` block to add a column to. */
  async function palette(into) {
    const allowed = into === null ? kinds : kinds.filter(([k]) => colKinds.includes(k));
    const groups = [...new Set(allowed.map(([, , g]) => g))];
    let picked = null;
    let closeFn = null;
    const body = h("div", { class: "pb-palette" }, ...groups.map((g) => h("section", { class: "pb-pal-group" },
      h("h3", { class: "pb-section-title" }, t(`pb.group.${g}`)),
      h("div", { class: "pb-pal-grid" }, ...allowed.filter(([, , gg]) => gg === g).map(([k, ico, , make]) => h("button", { class: "pb-pal-item", attrs: { "data-kind": k }, onClick: () => {
        picked = make(state);
        closeFn?.("pick");
      } }, h("span", { class: "pb-pal-ico" }, svgIcon(ico)), h("span", { class: "pb-pal-name" }, kindLabel(k)), h("span", { class: "pb-pal-desc" }, tOr(`pb.desc.${k}`, ""))))))));
    await dialog(into === null ? t("pb.addTitle") : t("pb.addColumnTitle"), [body], [], { cls: "pb-pal-dialog", onOpen: (c) => (closeFn = c) });
    if (!picked)
      return;
    if (into === null) {
      const bl = blocks();
      const pos = sel ? sel[0] + 1 : bl.length;
      bl.splice(pos, 0, picked);
      sel = [pos];
    }
    else {
      const c = blocks()[into];
      c.blocks ??= [];
      c.blocks.push(picked);
      sel = [into, c.blocks.length - 1];
    }
    touch(true);
    paintInspector();
  }

  // ---- right: inspector
  function paintInspector() {
    clear(inspector);
    const b = at(sel);
    if (!b) {
      if (mode === "store" && doc.tabs[tabIx]) {
        const tab = doc.tabs[tabIx];
        const idIn = h("input", { class: "input mono", value: tab.id });
        idIn.addEventListener("change", () => {
          const v = idIn.value.trim().toLowerCase().replace(/[^a-z0-9_-]/g, "-").slice(0, 64);
          if (v && !doc.tabs.some((x, i) => i !== tabIx && x.id === v))
            tab.id = v;
          idIn.value = tab.id;
          touch(true);
          paintTabs();
        });
        inspector.append(
          h("div", { class: "pb-insp-head" }, h("span", { class: "pb-row-ico" }, svgIcon("sidebar")), h("div", null, h("h2", { class: "pb-insp-title" }, t("pb.tab.title")), h("p", { class: "pb-hint" }, t("pb.tab.hint")))),
          h("section", { class: "pb-section" },
            row(t("pb.f.title"), textIn(tab, "title", (c) => { if (!tab.title) tab.title = tab.id; touch(c); paintTabs(); }, { max: 40 })),
            row(t("pb.tab.id"), idIn, t("pb.tab.idHint"))),
          h("div", { class: "pb-insp-actions" },
            button(t("pb.tab.left"), "pb-tab-left", () => moveTab(-1), "quiet sm", "back"),
            button(t("pb.tab.right"), "pb-tab-right", () => moveTab(1), "quiet sm", "chevron-right"),
            doc.tabs.length > 1 ? button(t("pb.tab.delete"), "pb-tab-delete", deleteTab, "quiet sm danger", "trash") : null));
      }
      else
        inspector.append(h("div", { class: "pb-insp-empty" }, svgIcon("info", "ico ico-l"), h("p", null, t("pb.selectHint"))));
      return;
    }
    const inCols = sel.length === 2;
    inspector.append(
      h("div", { class: "pb-insp-head" }, h("span", { class: "pb-row-ico" }, svgIcon(iconOf(kinds, b.type))),
        h("div", null, h("h2", { class: "pb-insp-title" }, kindLabel(b.type)), h("p", { class: "pb-hint" }, tOr(`pb.desc.${KIND_OF_TYPE[b.type] ?? b.type}`, "")))),
      ...inspect(b, ctx, (full) => touch(full), inCols),
      h("div", { class: "pb-insp-actions" },
        button(t("pb.duplicate"), "pb-duplicate", () => { const sib = siblings(sel); const c = clone(b); delete c.id; sib.splice(sel[sel.length - 1] + 1, 0, c); sel = sel.length === 1 ? [sel[0] + 1] : [sel[0], sel[1] + 1]; touch(true); paintInspector(); }, "quiet sm", "copy"),
        button(t("pb.delete"), "pb-delete", () => remove(sel), "quiet sm danger", "trash")));
  }

  function moveTab(d) {
    const j = tabIx + d;
    if (j < 0 || j >= doc.tabs.length)
      return;
    [doc.tabs[tabIx], doc.tabs[j]] = [doc.tabs[j], doc.tabs[tabIx]];
    tabIx = j;
    paintAll();
    touch(false);
  }

  async function deleteTab() {
    const tab = doc.tabs[tabIx];
    const ok = await dialog(t("pb.tab.deleteTitle", { name: txt(tab.title) || tab.id }), [h("p", null, t("pb.tab.deleteText"))], [{ label: t("pb.tab.delete"), value: "yes", kind: "danger" }], { tone: "danger" });
    if (!ok)
      return;
    doc.tabs.splice(tabIx, 1);
    tabIx = Math.max(0, tabIx - 1);
    sel = null;
    paintAll();
    touch(false);
  }

  function select(s) {
    sel = s;
    paintList();
    paintInspector();
    highlight(true);
  }

  // ---- middle: preview
  function highlight(scroll) {
    frame.querySelectorAll(".pb-selected").forEach((x) => x.classList.remove("pb-selected"));
    if (!sel)
      return;
    const el = frame.querySelector(`[data-at="${pathOf(sel)}"]`);
    if (el) {
      el.classList.add("pb-selected");
      if (scroll)
        el.scrollIntoView({ block: "nearest", behavior: "smooth" });
    }
  }

  frame.addEventListener("click", (e) => {
    const target = e.target instanceof Element ? e.target.closest("[data-at]") : null;
    if (!target)
      return;
    e.preventDefault();
    e.stopPropagation();
    const m = /\/(\d+)(?:\/blocks\/(\d+))?$/.exec(target.getAttribute("data-at") ?? "");
    if (!m || !target.getAttribute("data-at")?.startsWith(base()))
      return;
    select(m[2] !== undefined ? [Number(m[1]), Number(m[2])] : [Number(m[1])]);
  }, true);
  frame.addEventListener("mouseover", (e) => {
    frame.querySelectorAll(".pb-hover").forEach((x) => x.classList.remove("pb-hover"));
    const target = e.target instanceof Element ? e.target.closest("[data-at]") : null;
    target?.classList.add("pb-hover");
  });

  function paintWidth() {
    clear(widthSeg);
    for (const [w, key] of [[900, "pb.w900"], [1280, "pb.w1280"]])
      widthSeg.appendChild(h("button", { class: "segment", role: "radio", attrs: { "aria-checked": String(w === width) }, onClick: () => { width = w; paintWidth(); preview(); } }, t(key)));
  }

  function paintIssues() {
    clear(issueBox);
    if (!issues.length) {
      issueBox.append(h("span", { class: "pb-state pb-state-ok" }, svgIcon("check"), t("pb.noIssues")));
      return;
    }
    const d = h("details", { class: "pb-issue-list" }, h("summary", { class: "pb-state pb-state-warn" }, svgIcon("warning"), t("pb.issues", { n: issues.length })),
      h("ul", null, ...issues.slice(0, 30).map((x) => h("li", null, h("button", { class: "link-btn", onClick: () => {
        const m = new RegExp(`^${base().replace(/\//g, "\\/")}\\/(\\d+)(?:\\/blocks\\/(\\d+))?`).exec(x.path);
        if (m)
          select(m[2] !== undefined ? [Number(m[1]), Number(m[2])] : [Number(m[1])]);
      } }, x.text)))));
    issueBox.append(d);
  }

  const inert = (c, lib, size) => {
    const a = actionButton({ size, progressLabel: t("preview.install") });
    a.set({ label: c?.price || t("preview.install"), filled: true, disabled: true });
    return a;
  };

  async function preview() {
    const seq = ++previewSeq;
    try {
      let r;
      if (mode === "store")
        r = await api.pagesPreview(doc, null);
      else
        r = await api.itemPagePreview(o.item, doc.blocks, "DE");
      issues = r.issues;
      if (seq !== previewSeq)
        return;
      rt?.destroy();
      clear(stageBox);
      stageBox.style.setProperty("--pv-w", `${width}px`);
      const stage = h("div", { class: "stage" });
      stageBox.appendChild(stage);
      rt = look.view ? stageLook(stage, look.view, { scheme: "light", asset: (key) => Promise.resolve(look.assets[key] ?? null), reducedMotion: window.matchMedia("(prefers-reduced-motion: reduce)").matches, scroller: frame }) : null;
      if (rt) {
        rt.page(stage);
        stage.dataset.lkMotion = rt.level;
      }
      const content = h("div", { class: "stage-content" });
      stage.appendChild(content);
      const lookAsset = (key) => Promise.resolve(look.assets[key] ?? null);
      if (mode === "store") {
        const tab = r.tabs[tabIx];
        const body = h("div", { class: "store-body" });
        if (tab) {
          const els = storeTab(tab, { rt, libs: new Map(), open: () => undefined, action: inert, color: null, name: state.store_name ?? "", lookAsset, preview: true, serverId: "" }, tabIx === 0);
          if (els[0]?.classList.contains("masthead"))
            content.appendChild(els.shift());
          body.append(...els);
        }
        if (!body.childNodes.length)
          body.append(h("p", { class: "text-muted pb-empty-preview" }, t("pb.emptyPreview")));
        content.append(body);
      }
      else {
        const a = inert(r.view.card, null, "l");
        content.append(...productView(r.view, { rt, action: a.el, lookAsset, preview: true }));
      }
      paintIssues();
      highlight(false);
      requestAnimationFrame(() => {
        const scale = Math.min(1, (frame.clientWidth - 2) / width);
        stageBox.style.setProperty("--pv-scale", String(scale));
      });
    }
    catch (e) {
      if (seq === previewSeq) {
        clear(stageBox);
        stageBox.append(h("div", { class: "note note-danger" }, svgIcon("warning"), h("span", null, e?.message ?? String(e))));
      }
    }
  }

  async function save() {
    try {
      if (mode === "store")
        issues = await api.pagesSave(doc);
      else
        issues = await api.itemPageSave(o.item, doc.blocks);
      saved = JSON.stringify(doc);
      markDirty();
      paintIssues();
      if (mode === "store")
        state.custom = true;
      toast(issues.length ? t("pb.savedIssues", { n: issues.length }) : t("pb.saved"), issues.length ? "info" : "ok", issues.length ? t("pb.savedIssuesHint") : t("pb.savedHint"));
      paintAuto();
    }
    catch (e) {
      fail(e);
    }
  }

  async function resetAuto() {
    const ok = await dialog(t("pb.autoTitle"), [h("p", null, t("pb.autoText"))], [{ label: t("pb.autoConfirm"), value: "yes", kind: "danger" }], { tone: "danger" });
    if (!ok)
      return;
    try {
      await api.pagesSave(null);
      await load();
      toast(t("pb.autoDone"), "ok");
    }
    catch (e) {
      fail(e);
    }
  }

  function paintAuto() {
    if (!autoBtn)
      return;
    autoBtn.hidden = !state.custom;
  }

  function paintAll() {
    paintTabs();
    paintList();
    paintInspector();
    preview();
  }

  async function load() {
    const [st, lk] = await Promise.all([
      mode === "store" ? api.pagesGet() : Promise.all([api.pagesGet(), api.itemPageGet(o.item)]).then(([s, p]) => ({ ...s, page: p })),
      api.lookGet().then((l) => (l.doc ? api.lookCheck(l.doc, null, -new Date().getTimezoneOffset()) : null)).catch(() => null),
    ]);
    state = st;
    look = lk && !lk.rejected ? { view: lk.view, assets: lk.assets ?? {} } : { view: null, assets: {} };
    if (mode === "store") {
      doc = clone(st.layout);
      issues = st.issues;
    }
    else {
      doc = { blocks: clone(Array.isArray(st.page.blocks) ? st.page.blocks : []) };
      issues = st.page.issues;
    }
    saved = JSON.stringify(doc);
    tabIx = Math.min(tabIx, Math.max(0, (doc.tabs?.length ?? 1) - 1));
    sel = null;
    markDirty();
    paintAuto();
    paintWidth();
    paintIssues();
    paintAll();
  }

  return { load, saveBtn, autoBtn, changed };
}

/** Store → Pages: the store front builder. */
export function pagesPage(root) {
  root.closest(".page")?.classList.add("page-wide");
  const host = h("div");
  root.append(host);
  pageBuilder(host, { mode: "store" }).then((b) => {
    host.before(pageHead(t("pb.title"), t("pb.sub"), ...[b.autoBtn, b.saveBtn].filter(Boolean)));
    return b.load();
  }).catch(fail);
}

/** Item → Page sections: the same builder for `page_blocks`. */
export function itemSectionsPanel(root, item) {
  const host = h("div");
  root.append(host);
  pageBuilder(host, { mode: "page", item }).then((b) => {
    host.before(h("div", { class: "pb-item-bar" }, h("p", { class: "text-muted" }, t("pb.itemIntro")), b.saveBtn));
    return b.load();
  }).catch(fail);
}
