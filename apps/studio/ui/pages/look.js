// Store → Look (look@1, draft 6.3): templates, colours, type, tiles, motion and
// effects, media and a schedule for seasonal looks on the left; on the right the live
// preview with the same renderer as the client (shared/look, shared/store-view) and
// the check bar of the core (budgets, corrections, errors). Nothing is published while
// the check reports errors.
import { api } from "../api.js";
import { clear, h, setColorVar, svgIcon } from "../shared/dom.js";
import { date } from "../shared/format.js";
import { t, tn } from "../shared/i18n/index.js";
import { stageLook } from "../shared/look/look.js";
import { productView } from "../shared/product-view.js";
import { storeTab } from "../shared/store-view.js";
import { actionButton } from "../shared/action.js";
import { swatchPicker } from "../shared/swatches.js";
import { tip } from "../shared/tip.js";
import { busy, button, check as checkBox, dropZone, select } from "../form.js";
import { fail, toast } from "../ui.js";

/** Templates with their card colours (preview of the gallery, not of the look). */
export const TEMPLATES = [
  ["klar", "#ffffff", "#1f6f5c", "#1a1b1f", "inter"],
  ["arcade", "#09081a", "#ff4f9a", "#f4f2ff", "space_grotesk"],
  ["papier", "#f4efe5", "#a8321c", "#1d1a15", "fraunces"],
  ["natur", "#f3f5ee", "#2f6b45", "#1a2a1e", "fraunces"],
  ["pixel", "#141027", "#ffc93c", "#f6f1e3", "pixelify"],
  ["winter", "#0a1424", "#8fd3ff", "#eef5ff", "fraunces"],
  ["kino", "#0c0a09", "#e8b341", "#f7f1e6", "bebas_neue"],
];
const FONTS = ["inter", "space_grotesk", "fraunces", "nunito", "bebas_neue", "pixelify", "atkinson_mono"];
const TILES = ["row", "card", "polaroid", "frame", "capsule"];
const EFFECTS = ["none", "snow", "stars", "particles_soft", "grain", "waves", "light_rays", "aurora", "grid_floor", "scanlines"];
/** Surfaces that take effect layers (crates/fsip-look check.rs LAYER_SURFACES). */
const FX_SURFACES = ["page", "masthead", "hero", "product_header", "footer"];
/** Effects that may run in front of the content (fx.rs front_ok). */
const FRONT_OK = ["snow", "grain", "scanlines", "vignette"];
/** Front effects are capped at this opacity by the check (fx.rs FRONT_ALPHA). */
const FRONT_ALPHA = 0.4;
/** Sliders per effect: parameter, label key. */
const FX_PARAMS = {
  snow: ["density", "size", "speed", "wind", "alpha"],
  stars: ["density", "size", "speed", "alpha"],
  particles_soft: ["density", "size", "speed", "alpha"],
  grain: ["alpha"],
  waves: ["speed", "amplitude", "alpha"],
  light_rays: ["angle", "spread", "speed", "alpha"],
  aurora: ["height", "speed", "alpha"],
  grid_floor: ["speed", "perspective", "alpha"],
  scanlines: ["alpha"],
};
const PARAM_RANGE = { wind: [-1, 1, 0], angle: [0, 360, 200], alpha: [0, 1, 1] };
/** Button styles (2027-01-K2): kinds, shapes, motions; surfaces that take a nine-slice frame. */
const BTN_KINDS = ["primary", "secondary", "link"];
const BTN_MASKS = ["pill", "round", "rect", "squircle", "hex", "octagon", "notch", "slant_r", "ticket"];
const BTN_MOTIONS = ["none", "sink", "squish", "pop"];
const BTN_STATES = ["idle", "hover", "press", "busy", "disabled"];
const SLICE_SURFACES = ["hero", "section", "panel", "tile", "masthead", "footer"];
const COLOR_ROLES = ["accent", "accent_2", "surface", "surface_2", "text", "bg", "line"];
const REPEATS = ["stretch", "round", "repeat", "space"];
const SEASONS = [
  ["winter", "#9fd8ff", "snow"],
  ["autumn", "#c8742c", "particles_soft"],
  ["festive", "#d4a72c", "stars"],
];

function fmtParam(k, v) {
  if (k === "angle")
    return `${Math.round(v)}°`;
  if (k === "wind")
    return v === 0 ? "0" : `${v > 0 ? "→" : "←"} ${Math.round(Math.abs(v) * 100)}%`;
  return `${Math.round(v * 100)}%`;
}

function clone(v) {
  return JSON.parse(JSON.stringify(v ?? null));
}

/** Palette value for all schemes of a document. */
function setRole(doc, role, hex) {
  doc.palette ??= {};
  const p = doc.palette;
  if (p.light || p.dark) {
    for (const s of ["light", "dark"])
      if (p[s])
        p[s][role] = hex;
  }
  else
    p[role] = hex;
}

function getRole(doc, role) {
  const p = doc.palette ?? {};
  return (p.light ?? p.dark ?? p)[role] ?? null;
}

/** Sets the effect of a surface (`page` or `masthead`), keeping other layers. */
function setEffect(doc, surface, fx) {
  doc.surfaces ??= {};
  const s = (doc.surfaces[surface] ??= {});
  const layers = (s.layers ?? []).filter((l) => l.kind !== "fx");
  if (fx !== "none") {
    const front = surface === "page" && ["snow", "grain", "scanlines"].includes(fx);
    const params = fx === "snow" ? { density: 0.45, size: 0.5, speed: 0.4, wind: 0.15, alpha: front ? FRONT_ALPHA : 0.9 }
      : front ? { alpha: 0.35, density: 0.35 } : { density: 0.4, alpha: 0.7 };
    layers.push({ kind: "fx", fx, z: front ? "front" : "back", params, fallback: "none" });
  }
  s.layers = layers;
  if (!s.layers.length)
    delete s.layers;
}

function fxLayer(doc, surface) {
  return doc.surfaces?.[surface]?.layers?.find((l) => l.kind === "fx") ?? null;
}

function getEffect(doc, surface) {
  return doc.surfaces?.[surface]?.layers?.find((l) => l.kind === "fx")?.fx ?? "none";
}

/** Store view for the preview from the project's items (as the client shows it). */
function previewView(items, name) {
  const card = (r) => ({ server_id: "", item_id: r.id, name: r.name, summary: r.summary ?? "", kind: r.kind, kind_supported: true, runs_here: true, icon: r.no_icon ? "" : r.icon ?? "", access: "free", price: null, installed: false, update_available: false, rating: null });
  const cards = items.map(card);
  return {
    server_name: name,
    tabs: [{ id: "start", title: t("look.pv.start"), blocks: [
      { kind: "hero", items: cards.slice(0, 1), tiles: [] },
      { kind: "row", title: t("look.pv.new"), items: cards.slice(0, 8), tiles: [] },
      { kind: "grid", title: t("look.pv.all"), items: cards, tiles: [] },
    ] }],
  };
}

/** The nine-slice fill of a fill list, if any. */
function sliceOf(fills) {
  return Array.isArray(fills) ? fills.find((f) => f && typeof f.slice === "string") ?? null : null;
}

export function lookPage(content, app) {
  let btnKind = "primary";
  /** Button kind waiting for its first nine-slice image. */
  let pendingSlice = null;
  let frameSurface = "hero";
  let btnRt = null;
  const btnStrip = h("div", { class: "look-btn-strip", attrs: { "aria-label": t("look.btn.preview") } });
  let state = null;
  let doc = null;
  let saved = "";
  let items = [];
  let product = null;
  let rt = null;
  let opts = { scheme: "light", width: 1280, page: "store", motion: "full", off: false, at: null };
  let timer = 0;
  let last = null;
  const tools = h("div", { class: "look-tools" });
  const stageBox = h("div", { class: "look-stage-box" });
  const frame = h("div", { class: "look-frame" }, stageBox);
  const bar = h("div", { class: "look-checkbar", role: "status" });
  const switches = h("div", { class: "look-switches" });
  const preview = h("div", { class: "look-preview-col" }, switches, frame, btnStrip, bar);
  const saveBtn = button(t("look.save"), "look-save", async () => busy(saveBtn, save), "primary");
  const resetBtn = button(t("look.standard"), "look-standard", async () => busy(resetBtn, standard), "quiet");
  const actions = h("div", { class: "form-actions look-actions" }, saveBtn, resetBtn);
  content.append(h("div", { class: "look-page" }, h("div", { class: "look-left" }, tools, actions), preview));
  content.closest(".page")?.classList.add("page-wide");

  const changed = () => JSON.stringify(doc) !== saved;
  const schedule = () => {
    clearTimeout(timer);
    timer = setTimeout(check, 180);
    saveBtn.disabled = !changed() && !!state?.doc;
  };

  async function load() {
    state = await api.lookGet();
    items = await api.items().catch(() => []);
    doc = clone(state.doc) ?? null;
    if (!doc) {
      doc = await api.lookTemplate("klar", state.accent || null);
      saved = "";
    }
    else
      saved = JSON.stringify(doc);
    if (items[0])
      product = await api.itemPreview(items[0].id, "DE").catch(() => null);
    paintTools();
    paintSwitches();
    await check();
  }

  async function check() {
    try {
      last = await api.lookCheck(doc, opts.at, -new Date().getTimezoneOffset());
    }
    catch (e) {
      fail(e);
      return;
    }
    paintPreview();
    paintBar();
    tools.querySelectorAll(".slice-img").forEach(frameUrl);
  }

  async function save() {
    try {
      const c = await api.lookSave(doc);
      saved = JSON.stringify(doc);
      last = c;
      toast(t("look.saved"), "ok", t("look.savedHint"));
      paintBar();
    }
    catch (e) {
      fail(e);
    }
  }

  async function standard() {
    await api.lookSave(null).catch(fail);
    toast(t("look.standardSaved"), "ok", t("look.savedHint"));
    await load();
  }

  function group(title, hint, ...body) {
    return h("section", { class: "look-group" }, h("h3", { class: "look-group-title" }, title, hint ? tip(hint) : null), ...body);
  }

  function templateGallery() {
    const cur = doc?.name?.toLowerCase?.() ?? "";
    return h("div", { class: "tpl-grid", role: "radiogroup", ariaLabel: t("look.templates") }, ...TEMPLATES.map(([name, bg, accent, text, font]) => {
      const on = cur === name;
      const card = h("button", { class: `tpl${on ? " tpl-on" : ""}`, role: "radio", attrs: { "aria-checked": String(on), "data-action": `template-${name}`, "data-font": font }, onClick: async () => {
        try {
          doc = await api.lookTemplate(name, null);
          paintTools();
          schedule();
        }
        catch (e) {
          fail(e);
        }
      } },
      h("span", { class: "tpl-swatch", attrs: { "aria-hidden": "true" } }, h("span", { class: "tpl-aa" }, "Aa"), h("span", { class: "tpl-dot" })),
      h("span", { class: "tpl-name" }, t(`look.tpl.${name}`)));
      const sw = card.querySelector(".tpl-swatch");
      if (sw) {
        setColorVar(sw, "--tpl-bg", bg);
        setColorVar(sw, "--tpl-text", text);
        setColorVar(sw, "--tpl-accent", accent);
      }
      return card;
    }));
  }

  function mediaList() {
    const list = h("ul", { class: "look-media" });
    for (const [key, a] of Object.entries(doc.assets ?? {})) {
      const remove = h("button", { class: "btn btn-quiet btn-sm btn-icon", title: t("look.media.remove"), ariaLabel: t("look.media.remove"), onClick: () => {
        delete doc.assets[key];
        if (doc.surfaces?.masthead?.layers?.some((l) => l.asset === key) || doc.surfaces?.masthead?.fills?.some((f) => f.image === key)) {
          delete doc.surfaces.masthead.fills;
          doc.surfaces.masthead.layers = (doc.surfaces.masthead.layers ?? []).filter((l) => l.asset !== key);
        }
        paintTools();
        schedule();
      } }, svgIcon("trash"));
      const size = a.kind === "video" ? a.renditions?.[0]?.bytes : a.bytes;
      list.appendChild(h("li", null, svgIcon(a.kind === "video" ? "kind-media" : a.kind === "font" ? "kind-font" : "box"), h("span", { class: "grow ellipsis" }, key), h("span", { class: "text-muted text-s" }, t(`look.kind.${a.kind}`, {}), " ", size ? `${Math.round(size / 1000)} KB` : ""), remove));
    }
    return list;
  }

  /** Uses an imported image or video as the masthead background. */
  function useForMasthead(key, entry) {
    doc.surfaces ??= {};
    const m = (doc.surfaces.masthead ??= {});
    m.min_height = Math.max(m.min_height ?? 0, 300);
    if (entry.kind === "video") {
      m.layers = [{ kind: "video", asset: key }, ...(m.layers ?? []).filter((l) => l.kind === "fx")];
    }
    else if (entry.kind === "anim") {
      m.layers = [{ kind: "anim", asset: key, size: { pct: 100 }, anchor: [0.5, 0.5] }, ...(m.layers ?? []).filter((l) => l.kind === "fx")];
    }
    else {
      m.fills = [{ image: key, fit: "cover" }];
    }
  }

  async function addMedia(paths) {
    for (const p of paths.slice(0, 4)) {
      try {
        const r = await api.lookImport(p);
        doc.assets ??= {};
        let key = r.key;
        let n = 2;
        while (doc.assets[key] && JSON.stringify(doc.assets[key]) !== JSON.stringify(r.entry))
          key = `${r.key.slice(0, 28)}_${n++}`;
        doc.assets[key] = r.entry;
        if (r.entry.kind === "video") {
          // A video needs a poster: the first still image of the look, if any.
          const poster = Object.entries(doc.assets).find(([, a]) => a.kind === "image");
          if (poster)
            r.entry.poster = poster[0];
        }
        if (r.entry.kind !== "font" && (r.entry.kind !== "video" || r.entry.poster))
          useForMasthead(key, r.entry);
        toast(t("look.media.added", { name: key }), "ok");
      }
      catch (e) {
        fail(e);
      }
    }
    paintTools();
    schedule();
  }

  function schedulePanel() {
    const list = h("ul", { class: "look-media" });
    (doc.variants ?? []).forEach((v, i) => {
      list.appendChild(h("li", null, svgIcon("clock"), h("span", { class: "grow" }, t(`look.season.${v.id}`)), h("span", { class: "text-muted text-s" }, t("look.season.range", { from: date(v.from), until: date(v.until) })),
        h("button", { class: "btn btn-quiet btn-sm btn-icon", title: t("look.season.remove"), ariaLabel: t("look.season.remove"), onClick: () => {
          doc.variants.splice(i, 1);
          if (!doc.variants.length)
            delete doc.variants;
          paintTools();
          schedule();
        } }, svgIcon("trash"))));
    });
    const pick = select("season", SEASONS.map(([id]) => [id, t(`look.season.${id}`)]), "winter");
    const add = button(t("look.season.add"), "season-add", () => {
      const [id, accent, fx] = SEASONS.find(([x]) => x === pick.value) ?? SEASONS[0];
      const y = new Date().getUTCFullYear();
      const ranges = { winter: [`${y}-12-01`, `${y + 1}-01-07`], autumn: [`${y}-10-01`, `${y}-11-15`], festive: [`${y}-12-20`, `${y + 1}-01-02`] };
      const [from, until] = ranges[id];
      doc.variants = (doc.variants ?? []).filter((v) => v.id !== id);
      const page = clone(doc.surfaces?.page ?? {});
      page.layers = [...(page.layers ?? []).filter((l) => l.kind !== "fx"), { kind: "fx", fx, z: fx === "snow" ? "front" : "back", params: { density: 0.35, alpha: fx === "snow" ? 0.35 : 0.6 }, fallback: "none" }];
      doc.variants.push({ id, from: `${from}T00:00:00Z`, until: `${until}T00:00:00Z`, patch: { palette: doc.palette?.light || doc.palette?.dark ? { light: { accent }, dark: { accent } } : { accent }, surfaces: { page } } });
      paintTools();
      schedule();
    }, "sm", "plus");
    return [list, h("div", { class: "look-inline" }, pick, add)];
  }

  /** Small labelled range with its value. */
  function range(label, value, lo, hi, step, fmtV, onInput, key) {
    const out = h("span", { class: "text-muted text-s look-range-val" }, fmtV(value));
    const r = h("input", { type: "range", class: "look-range", value: String(value), attrs: { min: String(lo), max: String(hi), step: String(step), "aria-label": label, "data-field": key } });
    r.addEventListener("input", () => {
      out.textContent = fmtV(Number(r.value));
      onInput(Number(r.value));
      schedule();
    });
    return h("label", { class: "look-range-row" }, h("span", { class: "text-s" }, label), r, out);
  }

  /** Colour from the palette or #rrggbb. */
  function colorField(label, value, onChange, key) {
    const custom = typeof value === "string" && value.startsWith("#");
    const sel = select(key, [...COLOR_ROLES.map((r) => [r, t(`look.role.c.${r}`)]), ["custom", t("look.role.c.custom")]], custom ? "custom" : COLOR_ROLES.includes(value) ? value : "accent");
    const hex = h("input", { class: "input look-hex", value: custom ? value : "", placeholder: "#rrggbb", ariaLabel: t("look.btn.hex"), attrs: { maxlength: "7", spellcheck: "false" } });
    hex.hidden = !custom;
    sel.addEventListener("change", () => {
      hex.hidden = sel.value !== "custom";
      if (sel.value !== "custom") {
        onChange(sel.value);
        schedule();
      }
      else
        hex.focus();
    });
    hex.addEventListener("input", () => {
      if (/^#[0-9a-f]{6}$/i.test(hex.value)) {
        onChange(hex.value.toLowerCase());
        schedule();
      }
    });
    return h("label", { class: "field" }, h("span", { class: "field-label" }, label), h("div", { class: "look-inline" }, sel, hex));
  }

  function field(label, el) {
    return h("label", { class: "field" }, h("span", { class: "field-label" }, label), el);
  }

  /** Shows a frame image once the check has rebuilt it (data URL from the core). */
  function frameUrl(img) {
    const url = last?.assets?.[img.dataset.key ?? ""]?.url;
    if (typeof url === "string" && url.startsWith("data:image/") && img.src !== url)
      img.src = url;
  }

  /** Imports one image for a nine-slice frame (not used as a header image). */
  async function importFrame(paths) {
    for (const p of paths.slice(0, 1)) {
      try {
        const r = await api.lookImport(p);
        if (r.entry.kind !== "image") {
          toast(t("look.slice.onlyImages"), "error");
          return null;
        }
        doc.assets ??= {};
        let key = r.key;
        let n = 2;
        while (doc.assets[key] && JSON.stringify(doc.assets[key]) !== JSON.stringify(r.entry))
          key = `${r.key.slice(0, 28)}_${n++}`;
        doc.assets[key] = r.entry;
        toast(t("look.media.added", { name: key }), "ok");
        return key;
      }
      catch (e) {
        fail(e);
      }
    }
    return null;
  }

  /** Images that can be a nine-slice frame (image or pattern, at most 1024 px). */
  function frameImages() {
    return Object.entries(doc.assets ?? {}).filter(([, a]) => (a.kind === "image" || a.kind === "pattern") && (a.w ?? 0) <= 1024 && (a.h ?? 0) <= 1024 && a.w && a.h);
  }

  /**
   * Nine-slice editor: the image with four draggable guides (insets in image
   * pixels), numbers for each edge, repeat, scale, sharp pixels and the middle.
   * `fill` is the slice fill in the document; `onPick(key)` creates it.
   */
  function sliceEditor(fill, onPick, name) {
    const box = h("div", { class: "slice-editor", attrs: { "data-slice": name } });
    const images = frameImages();
    const pick = select(`slice_${name}`, [["", t("look.slice.choose")], ...images.map(([k]) => [k, k])], fill?.slice ?? "");
    pick.addEventListener("change", () => {
      if (pick.value)
        onPick(pick.value);
      paintTools();
      schedule();
    });
    const add = dropZone(t("look.slice.drop"), t("look.slice.dropHint"), async (paths) => {
      const key = await importFrame(paths);
      if (key) {
        onPick(key);
        paintTools();
        await check();
        paintTools();
      }
    }, `slice-${name}`);
    box.append(h("div", { class: "look-fields" }, field(t("look.slice.image"), pick)));
    if (!fill) {
      box.append(add);
      return box;
    }
    const a = doc.assets?.[fill.slice];
    const w = a?.w ?? 1;
    const hh = a?.h ?? 1;
    fill.insets ??= [Math.floor(hh / 3), Math.floor(w / 3), Math.floor(hh / 3), Math.floor(w / 3)];
    const zoom = Math.max(1, Math.min(16, Math.floor(Math.min(280 / w, 180 / hh))));
    const zoomF = zoom > 1 ? zoom : Math.min(280 / w, 180 / hh, 1);
    const img = h("img", { class: "slice-img", attrs: { "data-key": fill.slice } });
    img.alt = "";
    img.draggable = false;
    frameUrl(img);
    const area = h("div", { class: `slice-area${zoom >= 3 ? " slice-sharp" : ""}` }, img);
    area.style.setProperty("--sw", `${Math.round(w * zoomF)}px`);
    area.style.setProperty("--sh", `${Math.round(hh * zoomF)}px`);
    const edges = ["top", "right", "bottom", "left"];
    const nums = edges.map((e, i) => {
      const n = h("input", { class: "input slice-num", type: "number", value: String(fill.insets[i]), ariaLabel: t(`look.slice.${e}`), attrs: { min: "0", max: "256", step: "1", "data-edge": e } });
      n.addEventListener("input", () => {
        setEdge(i, Number(n.value));
      });
      return n;
    });
    const guides = edges.map((e, i) => {
      const g = h("div", { class: "slice-guide", role: "slider", ariaLabel: t(`look.slice.${e}`), attrs: { tabindex: "0", "data-edge": e, "aria-valuemin": "0", "aria-valuemax": String(i % 2 ? w : hh) } });
      area.appendChild(g);
      return g;
    });
    const place = () => {
      edges.forEach((e, i) => {
        const v = fill.insets[i];
        const px = (e === "top" || e === "left" ? v : (e === "bottom" ? hh : w) - v) * zoomF;
        guides[i].style.setProperty("--at", `${px}px`);
        guides[i].setAttribute("aria-valuenow", String(v));
        if (document.activeElement !== nums[i])
          nums[i].value = String(v);
      });
      area.style.setProperty("--it", `${fill.insets[0] * zoomF}px`);
      area.style.setProperty("--ir", `${fill.insets[1] * zoomF}px`);
      area.style.setProperty("--ib", `${fill.insets[2] * zoomF}px`);
      area.style.setProperty("--il", `${fill.insets[3] * zoomF}px`);
    };
    const setEdge = (i, v) => {
      if (!Number.isFinite(v))
        return;
      const side = i % 2 ? w : hh;
      const other = fill.insets[(i + 2) % 4];
      fill.insets[i] = Math.max(0, Math.min(256, side - other - 1, Math.round(v)));
      place();
      schedule();
    };
    guides.forEach((g, i) => {
      g.addEventListener("pointerdown", (e) => {
        e.preventDefault();
        g.setPointerCapture(e.pointerId);
        g.classList.add("is-drag");
        const r = area.getBoundingClientRect();
        const move = (ev) => {
          const x = (ev.clientX - r.left) / zoomF;
          const y = (ev.clientY - r.top) / zoomF;
          setEdge(i, [y, w - x, hh - y, x][i]);
        };
        const up = () => {
          g.classList.remove("is-drag");
          g.removeEventListener("pointermove", move);
          g.removeEventListener("pointerup", up);
        };
        g.addEventListener("pointermove", move);
        g.addEventListener("pointerup", up);
      });
      g.addEventListener("keydown", (e) => {
        const d = { ArrowUp: -1, ArrowLeft: -1, ArrowDown: 1, ArrowRight: 1 }[e.key];
        if (!d)
          return;
        e.preventDefault();
        // Keys move the guide on screen; right and bottom count from the far edge.
        setEdge(i, fill.insets[i] + (i === 1 || i === 2 ? -d : d));
      });
    });
    place();
    const repeat = select(`slice_repeat_${name}`, REPEATS.map((r) => [r, t(`look.slice.repeat.${r}`)]), fill.repeat ?? "stretch");
    repeat.addEventListener("change", () => {
      fill.repeat = repeat.value;
      schedule();
    });
    const pixel = checkBox(`slice-pixel-${name}`, t("look.slice.pixelated"), !!fill.pixelated);
    pixel.querySelector("input")?.addEventListener("change", (e) => {
      fill.pixelated = e.target.checked;
      schedule();
    });
    const middle = checkBox(`slice-center-${name}`, t("look.slice.middle"), fill.center !== "none");
    middle.querySelector("input")?.addEventListener("change", (e) => {
      fill.center = e.target.checked ? "fill" : "none";
      schedule();
    });
    box.append(
      h("div", { class: "slice-stage" }, area, h("span", { class: "text-xs text-muted" }, t("look.slice.size", { w, h: hh }))),
      h("div", { class: "slice-nums" }, ...edges.map((e, i) => h("label", { class: "slice-num-field" }, h("span", { class: "text-xs text-muted" }, t(`look.slice.${e}`)), nums[i]))),
      h("div", { class: "look-fields" }, field(t("look.slice.repeat"), repeat)),
      range(t("look.slice.scale"), fill.scale ?? 1, 0.5, 4, 0.5, (v) => `${v}×`, (v) => (fill.scale = v), `slice-scale-${name}`),
      pixel,
      middle,
      h("details", { class: "drop-advanced" }, h("summary", { class: "text-xs text-muted" }, t("look.slice.other")), add));
    return box;
  }

  /** Buttons: style of the main action, secondary actions and layout links. */
  function buttonsPanel() {
    const kinds = h("div", { class: "segmented segmented-s", role: "radiogroup", ariaLabel: t("look.btn.kind") }, ...BTN_KINDS.map((k) =>
      h("button", { class: "segment", role: "radio", attrs: { "aria-checked": String(k === btnKind), "data-action": `btn-kind-${k}` }, onClick: () => {
        btnKind = k;
        paintTools();
      } }, t(`look.btn.kind.${k}`))));
    const b = doc.buttons?.[btnKind] ?? null;
    const sl = sliceOf(b?.fills);
    const mode = pendingSlice === btnKind || sl ? "slice" : !b ? "client" : b.fills?.some((f) => f.gradient) ? "gradient" : b.fills?.length ? "color" : "clear";
    const modes = ["client", "color", "gradient", "slice", ...(btnKind === "primary" ? [] : ["clear"])];
    const modeSel = select("btn_mode", modes.map((m) => [m, t(`look.btn.mode.${m}`)]), mode);
    const ensure = () => {
      doc.buttons ??= {};
      return (doc.buttons[btnKind] ??= {});
    };
    modeSel.addEventListener("change", () => {
      const m = modeSel.value;
      pendingSlice = null;
      if (m === "client") {
        delete doc.buttons?.[btnKind];
        if (doc.buttons && !Object.keys(doc.buttons).length)
          delete doc.buttons;
      }
      else if (m === "color")
        ensure().fills = [{ color: btnKind === "primary" ? "accent" : "surface_2" }];
      else if (m === "gradient")
        ensure().fills = [{ gradient: "linear", angle: 180, space: "oklab", stops: [{ at: 0, color: "accent_2" }, { at: 1, color: "accent" }] }];
      else if (m === "clear")
        delete ensure().fills;
      else {
        const first = frameImages()[0]?.[0];
        if (first) {
          const bb = ensure();
          bb.fills = [{ slice: first, insets: defaultInsets(first), scale: 2, repeat: "stretch" }];
          delete bb.radius;
          bb.mask = "rect";
        }
        else
          pendingSlice = btnKind;
      }
      paintTools();
      schedule();
    });
    const body = [h("div", { class: "look-fields" }, kinds, field(t("look.btn.style"), modeSel))];
    if (!b && mode !== "slice") {
      body.push(h("p", { class: "text-s text-muted" }, t("look.btn.clientHint")));
      return body;
    }
    if (mode === "color") {
      const f = b.fills.find((x) => x.color) ?? b.fills[0];
      body.push(colorField(t("look.btn.fill"), f.color, (v) => (f.color = v), "btn_fill"));
    }
    else if (mode === "gradient") {
      const g = b.fills.find((x) => x.gradient);
      body.push(colorField(t("look.btn.top"), g.stops[0].color, (v) => (g.stops[0].color = v), "btn_top"),
        colorField(t("look.btn.bottom"), g.stops[g.stops.length - 1].color, (v) => (g.stops[g.stops.length - 1].color = v), "btn_bottom"));
    }
    else if (mode === "slice") {
      body.push(sliceEditor(sl, (key) => {
        pendingSlice = null;
        const bb = ensure();
        const keep = sliceOf(bb.fills);
        bb.fills = [{ ...(keep ?? { scale: 2, repeat: "stretch" }), slice: key, insets: keep && keep.slice === key ? keep.insets : defaultInsets(key) }];
        bb.mask ??= "rect";
      }, `btn-${btnKind}`));
    }
    if (!b)
      return body;
    const mask = select("btn_mask", BTN_MASKS.map((m) => [m, t(`look.btn.mask.${m}`)]), b.mask ?? (b.radius ? "round" : "pill"));
    mask.addEventListener("change", () => {
      b.mask = mask.value;
      schedule();
    });
    const shadows = Object.keys(doc.shape?.shadows ?? {});
    const shadow = select("btn_shadow", [["none", t("look.btn.noShadow")], ...shadows.map((n) => [n, n])], b.shadow ?? "none");
    shadow.addEventListener("change", () => {
      if (shadow.value === "none")
        delete b.shadow;
      else
        b.shadow = shadow.value;
      schedule();
    });
    const kase = select("btn_case", [["none", t("look.btn.case.none")], ["upper", t("look.btn.case.upper")], ["small_caps", t("look.btn.case.small_caps")]], b.case ?? "none");
    kase.addEventListener("change", () => {
      b.case = kase.value;
      schedule();
    });
    const motion = select("btn_motion", BTN_MOTIONS.map((m) => [m, t(`look.btn.motion.${m}`)]), b.motion ?? "none");
    motion.addEventListener("change", () => {
      b.motion = motion.value;
      schedule();
    });
    const px = (v) => `${Math.round(v)} px`;
    body.push(
      h("div", { class: "look-fields look-fields-2" }, field(t("look.btn.shape"), mask), field(t("look.btn.shadow"), shadow), field(t("look.btn.case"), kase), field(t("look.btn.motion"), motion)),
      range(t("look.btn.border"), b.border?.width ?? 0, 0, 4, 1, px, (v) => {
        if (v > 0)
          b.border = { color: b.border?.color ?? "text", alpha: b.border?.alpha ?? 0.9, width: v };
        else
          delete b.border;
      }, "btn-border"),
      b.border ? colorField(t("look.btn.borderColor"), b.border.color, (v) => (b.border.color = v), "btn_border_color") : null,
      range(t("look.btn.glow"), b.glow?.size ?? 0, 0, 24, 1, px, (v) => {
        if (v > 0)
          b.glow = { color: "accent", alpha: 0.45, size: v };
        else
          delete b.glow;
      }, "btn-glow"),
      range(t("look.btn.hoverGlow"), b.hover?.glow?.size ?? 0, 0, 24, 1, px, (v) => {
        if (v > 0)
          b.hover = { ...(b.hover ?? {}), glow: { color: "accent", alpha: 0.6, size: v } };
        else if (b.hover) {
          delete b.hover.glow;
          if (!Object.keys(b.hover).length)
            delete b.hover;
        }
      }, "btn-hover-glow"),
      range(t("look.btn.tracking"), b.tracking ?? 0, 0, 0.2, 0.01, (v) => `${Math.round(v * 100)}%`, (v) => (b.tracking = v), "btn-tracking"),
      range(t("look.btn.height"), b.min_height ?? (btnKind === "link" ? 32 : 36), 32, 64, 2, px, (v) => (b.min_height = v), "btn-height"),
      range(t("look.btn.padding"), b.padding ?? (btnKind === "link" ? 14 : 20), 8, 40, 1, px, (v) => (b.padding = v), "btn-padding"));
    return body;
  }

  function defaultInsets(key) {
    const a = doc.assets?.[key];
    const e = Math.max(1, Math.floor(Math.min(a?.w ?? 3, a?.h ?? 3) / 3));
    return [e, e, e, e];
  }

  /** Nine-slice frames for surfaces (hero, section, panel, tile, masthead, footer). */
  function framePanel() {
    const target = () => {
      if (frameSurface === "tile" && doc.tiles?.default?.surface)
        return doc.tiles.default.surface;
      doc.surfaces ??= {};
      return (doc.surfaces[frameSurface] ??= {});
    };
    const peek = frameSurface === "tile" && doc.tiles?.default?.surface ? doc.tiles.default.surface : doc.surfaces?.[frameSurface];
    const sl = sliceOf(peek?.fills);
    const sel = select("frame_surface", SLICE_SURFACES.map((n) => [n, t(`look.frame.on.${n}`)]), frameSurface);
    sel.addEventListener("change", () => {
      frameSurface = sel.value;
      paintTools();
    });
    const onBox = checkBox("frame-on", t("look.frame.use"), !!sl, t("look.frame.tip"));
    const on = /** @type {HTMLInputElement} */ (onBox.querySelector("input"));
    on.addEventListener("change", () => {
      const s = target();
      if (on.checked) {
        const first = frameImages()[0]?.[0];
        if (first) {
          s.fills = [...(s.fills ?? []).filter((f) => !f.slice).slice(0, 3), { slice: first, insets: defaultInsets(first), scale: 1, center: "none" }];
          s.radius = "none";
        }
      }
      else {
        s.fills = (s.fills ?? []).filter((f) => !f.slice);
        if (!s.fills.length)
          delete s.fills;
      }
      paintTools();
      schedule();
    });
    const body = [h("div", { class: "look-fields" }, field(t("look.frame.surface"), sel)),
      onBox];
    if (sl || on.checked)
      body.push(sliceEditor(sl, (key) => {
        const s = target();
        const keep = sliceOf(s.fills);
        const f = { ...(keep ?? { scale: 1, center: "none" }), slice: key, insets: keep && keep.slice === key ? keep.insets : defaultInsets(key) };
        s.fills = [...(s.fills ?? []).filter((x) => !x.slice).slice(0, 3), f];
      }, `surface-${frameSurface}`));
    else if (!frameImages().length)
      body.push(sliceEditor(null, (key) => {
        const s = target();
        s.fills = [...(s.fills ?? []).filter((x) => !x.slice).slice(0, 3), { slice: key, insets: defaultInsets(key), scale: 1, center: "none" }];
        s.radius = "none";
      }, `surface-${frameSurface}`));
    return body;
  }

  function paintTools() {
    clear(tools);
    const fontSel = (role) => {
      const cur = (doc.type?.[role]?.font ?? "lib:inter").replace(/^lib:/, "");
      const el = select(`font_${role}`, FONTS.map((f) => [f, t(`look.font.${f}`)]), FONTS.includes(cur) ? cur : "inter");
      el.addEventListener("change", () => {
        doc.type ??= {};
        doc.type[role] = { ...(doc.type[role] ?? {}), font: `lib:${el.value}` };
        schedule();
      });
      return h("label", { class: "field" }, h("span", { class: "field-label" }, t(`look.role.${role}`)), el);
    };
    const tileSel = select("tile", TILES.map((v) => [v, t(`look.tile.${v}`)]), doc.tiles?.default?.variant ?? "row");
    tileSel.addEventListener("change", () => {
      doc.tiles ??= {};
      doc.tiles.default = { ...(doc.tiles.default ?? {}), variant: tileSel.value, aspect: tileSel.value === "capsule" ? "16:9" : doc.tiles.default?.aspect ?? "4:3" };
      schedule();
    });
    const density = select("density", [["compact", t("look.density.compact")], ["regular", t("look.density.regular")], ["airy", t("look.density.airy")]], doc.density ?? "regular");
    density.addEventListener("change", () => {
      doc.density = density.value;
      schedule();
    });
    const motion = select("motion_level", [["full", t("look.motion.full")], ["reduced", t("look.motion.reduced")], ["off", t("look.motion.off")]], doc.motion_level ?? "full");
    motion.addEventListener("change", () => {
      doc.motion_level = motion.value;
      schedule();
    });
    const fxSel = (surface) => {
      const el = select(`fx_${surface}`, EFFECTS.map((f) => [f, t(`look.fx.${f}`)]), getEffect(doc, surface));
      el.addEventListener("change", () => {
        setEffect(doc, surface, el.value);
        paintTools();
        schedule();
      });
      const layer = fxLayer(doc, surface);
      const extra = [];
      if (layer) {
        layer.params ??= {};
        for (const k of FX_PARAMS[layer.fx] ?? ["alpha"]) {
          const [lo, hi, d] = PARAM_RANGE[k] ?? [0, 1, 0.5];
          const cap = k === "alpha" && layer.z === "front" ? FRONT_ALPHA : hi;
          const val = Math.min(cap, layer.params[k] ?? d);
          const out = h("span", { class: "text-muted text-s look-range-val" }, fmtParam(k, val));
          const r = h("input", { type: "range", class: "look-range", value: String(val), attrs: { min: String(lo), max: String(cap), step: k === "angle" ? "5" : "0.05", "aria-label": t(`look.p.${k}`), "data-param": `${surface}.${k}` } });
          r.addEventListener("input", () => {
            layer.params[k] = Number(r.value);
            out.textContent = fmtParam(k, Number(r.value));
            schedule();
          });
          extra.push(h("label", { class: "look-range-row" }, h("span", { class: "text-s" }, t(`look.p.${k}`)), r, out));
        }
        if (FRONT_OK.includes(layer.fx)) {
          const box = h("input", { type: "checkbox", checked: layer.z === "front", attrs: { "data-action": `fx-front-${surface}` } });
          box.addEventListener("change", () => {
            layer.z = box.checked ? "front" : "back";
            if (box.checked && (layer.params.alpha ?? 1) > FRONT_ALPHA)
              layer.params.alpha = FRONT_ALPHA;
            paintTools();
            schedule();
          });
          extra.push(h("label", { class: "check look-front" }, box, h("span", { class: "text-s" }, t("look.front")), tip(t("look.frontTip"))));
        }
      }
      return h("div", { class: "look-fx" }, h("label", { class: "field" }, h("span", { class: "field-label" }, t(`look.fxOn.${surface}`)), el), ...extra);
    };
    const accent = swatchPicker({ label: t("look.accent"), value: getRole(doc, "accent"), auto: "#4a525e", onChange: (v) => {
      if (v) {
        setRole(doc, "accent", v);
        paintTools();
        schedule();
      }
    } });
    tools.append(
      group(t("look.templates"), t("look.templatesHint"), templateGallery()),
      group(t("look.colours"), "", accent),
      group(t("look.type"), "", h("div", { class: "look-fields" }, fontSel("display"), fontSel("heading"), fontSel("text"))),
      group(t("look.surfaces"), "", h("div", { class: "look-fields" },
        h("label", { class: "field" }, h("span", { class: "field-label" }, t("look.tiles")), tileSel),
        h("label", { class: "field" }, h("span", { class: "field-label" }, t("look.density")), density)), ...framePanel()),
      group(t("look.btn.title"), t("look.btn.hint"), ...buttonsPanel()),
      group(t("look.motion"), t("look.motionHint"), h("div", { class: "look-fields" },
        h("label", { class: "field" }, h("span", { class: "field-label" }, t("look.motionLevel")), motion), ...FX_SURFACES.map(fxSel))),
      group(t("look.media"), t("look.mediaHint"), mediaList(), dropZone(t("look.media.drop"), t("look.media.dropHint"), addMedia, "look-media")),
      group(t("look.schedule"), t("look.scheduleHint"), ...schedulePanel()),
      group(t("look.file"), t("look.fileHint"), fileEditor()));
  }

  /** The whole look file (look@1 JSON): everything the format allows, checked live. */
  function fileEditor() {
    const area = h("textarea", { class: "input look-json", attrs: { spellcheck: "false", rows: "18", "aria-label": t("look.file"), "data-field": "look-json" } });
    area.value = JSON.stringify(doc, null, 2);
    const err = h("p", { class: "text-s look-json-err", attrs: { role: "status" } });
    const apply = button(t("look.fileApply"), "look-json-apply", () => {
      try {
        const v = JSON.parse(area.value);
        if (!v || typeof v !== "object" || Array.isArray(v))
          throw new Error(t("look.fileNotObject"));
        doc = v;
        err.textContent = "";
        paintTools();
        schedule();
      }
      catch (e) {
        err.textContent = t("look.fileBad", { error: String(e.message ?? e) });
      }
    }, "sm");
    const reset = button(t("look.fileReset"), "look-json-reset", () => {
      area.value = JSON.stringify(doc, null, 2);
      err.textContent = "";
    }, "sm quiet");
    return h("div", { class: "look-file" }, area, err, h("div", { class: "look-inline" }, apply, reset));
  }

  function seg(name, list, cur, onPick) {
    return h("div", { class: "segmented segmented-s", role: "radiogroup", ariaLabel: t(`look.pv.${name}`) }, ...list.map(([v, key]) =>
      h("button", { class: "segment", role: "radio", attrs: { "aria-checked": String(v === cur), "data-action": `pv-${name}-${v}` }, onClick: () => {
        onPick(v);
        paintSwitches();
        paintPreview();
      } }, t(key))));
  }

  function paintSwitches() {
    clear(switches);
    const dateInput = h("input", { class: "input input-date", type: "date", ariaLabel: t("look.pv.date"), title: t("look.pv.dateTip") });
    if (opts.at)
      dateInput.value = new Date(opts.at * 1000).toISOString().slice(0, 10);
    dateInput.addEventListener("change", () => {
      opts.at = dateInput.value ? Math.floor(Date.parse(`${dateInput.value}T12:00:00Z`) / 1000) : null;
      check();
    });
    switches.append(
      seg("page", [["store", "look.pv.store"], ["product", "look.pv.product"]], opts.page, (v) => (opts.page = v)),
      seg("scheme", [["light", "look.pv.light"], ["dark", "look.pv.dark"]], opts.scheme, (v) => (opts.scheme = v)),
      seg("width", [[900, "look.pv.w900"], [1280, "look.pv.w1280"], [1920, "look.pv.w1920"]], opts.width, (v) => (opts.width = v)),
      seg("motion", [["full", "look.pv.mFull"], ["reduced", "look.pv.mReduced"], ["off", "look.pv.mOff"]], opts.motion, (v) => (opts.motion = v)),
      h("label", { class: "switch switch-s", title: t("look.pv.offTip") }, h("input", { type: "checkbox", checked: opts.off, onChange: (e) => {
        opts.off = e.target.checked;
        paintPreview();
      } }), h("span", { class: "switch-track", attrs: { "aria-hidden": "true" } }), h("span", { class: "switch-label" }, t("look.pv.off"))),
      dateInput);
  }

  function paintPreview() {
    if (!last)
      return;
    rt?.destroy();
    clear(stageBox);
    stageBox.style.setProperty("--pv-w", `${opts.width}px`);
    const view = opts.off ? { state: "off" } : { ...last.view, motion: opts.motion };
    const stage = h("div", { class: "stage" });
    stageBox.appendChild(stage);
    rt = stageLook(stage, view, {
      scheme: opts.scheme,
      asset: (key) => Promise.resolve(last.assets[key] ?? null),
      reducedMotion: opts.motion !== "full",
      scroller: frame,
    });
    if (rt) {
      rt.page(stage);
      stage.dataset.lkMotion = rt.level;
    }
    const content = h("div", { class: "stage-content" });
    stage.appendChild(content);
    const inert = (c, lib, size) => {
      const a = actionButton({ size, progressLabel: t("preview.install") });
      // Not disabled: the preview shows the idle face; the button does nothing.
      a.set({ label: t("preview.install"), filled: size !== "s", onClick: null });
      return a;
    };
    const name = app.project?.name ?? "";
    if (opts.page === "store") {
      const v = previewView(items, name);
      const blocks = storeTab(v.tabs[0], { rt, libs: new Map(), open: () => undefined, action: inert, color: getRole(doc, "accent"), name }, true);
      content.append(...blocks);
    }
    else if (product) {
      const a = inert(product.card, null, "l");
      content.append(...productView(product, { rt, action: a.el }));
    }
    else
      content.append(h("p", { class: "text-muted" }, t("look.pv.noItems")));
    paintButtons();
    // Width of the preview: drawn at the chosen width, scaled into the frame.
    requestAnimationFrame(() => {
      const scale = Math.min(1, frame.clientWidth / opts.width);
      stageBox.style.setProperty("--pv-scale", String(scale));
    });
  }

  /** Buttons of the look in every state, on a guard plate as in the client. */
  function paintButtons() {
    btnRt?.destroy();
    btnRt = null;
    clear(btnStrip);
    if (!last || opts.off || !doc?.buttons)
      return;
    const stage = h("div", { class: "stage look-btn-stage" });
    btnStrip.appendChild(stage);
    btnRt = stageLook(stage, { ...last.view, motion: opts.motion }, {
      scheme: opts.scheme,
      asset: (key) => Promise.resolve(last.assets[key] ?? null),
      reducedMotion: opts.motion !== "full",
    });
    if (!btnRt)
      return;
    btnRt.page(stage);
    const host = h("div", { class: "look-btn-rows" });
    stage.appendChild(host);
    btnRt.paint(host, btnRt.surface("product_header"));
    for (const kind of BTN_KINDS) {
      if (!doc.buttons[kind])
        continue;
      const row = h("div", { class: "look-btn-row", attrs: { "data-kind": kind } }, h("span", { class: "look-btn-kind text-xs" }, t(`look.btn.kind.${kind}`)));
      for (const st of BTN_STATES) {
        let el;
        if (kind === "link") {
          el = h("button", { class: "lk-btn-link", type: "button", disabled: st === "disabled" || st === "busy" }, h("span", null, t("look.btn.sampleLink")));
          if (st === "busy")
            el.classList.add("lk-busy");
        }
        else {
          const a = actionButton({ progressLabel: t("preview.install") });
          a.set(st === "busy"
            ? { mode: "progress", percent: 45, label: "45%", quiet: kind === "secondary" }
            : { label: kind === "primary" ? t("preview.install") : t("look.btn.sampleMore"), filled: kind === "primary", quiet: kind === "secondary", disabled: st === "disabled" });
          el = a.el;
        }
        const btn = el.matches("button") ? el : el.querySelector("button");
        if (st === "hover")
          btn?.classList.add("lk-hover");
        if (st === "press")
          btn?.classList.add("lk-press");
        row.appendChild(h("div", { class: "look-btn-cell" }, h("span", { class: "guard guard-pill" }, el), h("span", { class: "look-btn-state text-xs" }, t(`look.btn.state.${st}`))));
      }
      host.appendChild(row);
    }
  }

  function paintBar() {
    clear(bar);
    if (!last)
      return;
    const b = last.budgets;
    const errors = last.messages.filter((m) => m.severity === "error");
    const fixes = last.messages.filter((m) => m.code === "look.contrast_fixed");
    const notes = last.messages.filter((m) => m.severity !== "error" && m.code !== "look.contrast_fixed");
    const meter = (label, used, max) => h("span", { class: "look-budget", title: label }, h("span", { class: "look-budget-label" }, label), h("span", { class: "look-budget-value" }, used), max ? h("span", { class: "text-muted" }, ` / ${max}`) : null);
    bar.append(
      h("div", { class: "look-budgets" },
        meter(t("look.bar.files"), `${(b.bytes / 1e6).toFixed(1)} MB`, "16 MB"),
        meter(t("look.bar.layers"), String(b.layers), null),
        meter(t("look.bar.effects"), String(b.effects), null),
        meter(t("look.bar.motions"), String(b.motions), String(b.motions_max)),
        h("span", { class: `look-state look-state-${errors.length ? "danger" : fixes.length ? "info" : "ok"}` },
          svgIcon(errors.length ? "warning" : "check"),
          errors.length ? tn("look.bar.errors", errors.length) : fixes.length ? tn("look.bar.fixes", fixes.length) : t("look.bar.ok"))),
      ...(errors.length || fixes.length || notes.length ? [h("details", { class: "look-messages", attrs: { open: errors.length ? true : null } }, h("summary", null, t("look.bar.details")),
          h("ul", null, ...[...errors, ...fixes, ...notes].slice(0, 40).map((m) => h("li", { class: `look-msg look-msg-${m.severity}` }, svgIcon(m.severity === "error" ? "warning" : "info"), h("span", null, m.text), m.path ? h("code", { class: "text-xs text-muted" }, m.path) : null))))] : []));
    saveBtn.disabled = last.rejected || (!changed() && !!state?.doc);
  }

  load().catch(fail);
}
