// Look translator (look@1, draft 7.1 stage 2): takes only the resolved look from the
// core and turns it into custom properties `--lk-*` on the stage, data attributes
// from fixed lists and nodes this module creates. Shared by the client and the
// FSIP Studio preview, so both draw the same.
import { h, svgIcon } from "../dom.js";
import { t } from "../i18n/index.js";
import { Director } from "./motion.js";
import { edgePolygon, namedMask, pathMask } from "./shapes.js";
import { blend, dataUrl, fmt, gradient, isHex, num, rgba, setColorVar, setEnum, setLenVar, setLkVar, setNumVar, setProp, shadow } from "./setters.js";

const SVG_NS = "http://www.w3.org/2000/svg";

/** Library fonts this client ships (`fonts@1`, crates/fsip-look fonts.rs BUNDLED);
 * the families are custom properties of look.css (`--lk-family-<name>`). */
export const FONTS = ["inter", "atkinson_mono", "fraunces", "space_grotesk", "bebas_neue", "nunito", "pixelify"];

const ROLES = ["display", "heading", "text"];
const CASES = ["none", "upper", "lower", "small_caps"];
const DENSITY = ["compact", "regular", "airy"];
const WIDTHS = ["normal", "wide", "full"];
const VARIANTS = ["row", "card", "cover", "capsule", "banner", "icon_grid", "list", "ticket", "polaroid", "frame"];
const ASPECTS = { "1:1": 1, "4:3": 3 / 4, "3:2": 2 / 3, "16:9": 9 / 16, "21:9": 9 / 21, "2:3": 3 / 2, "3:4": 4 / 3 };
const HOVERS = ["none", "tint", "lift", "zoom_art", "tilt", "glow", "reveal", "sheen"];
const NAMES = ["below", "overlay", "hover"];
const LAYER_KINDS = ["image", "pattern", "vector", "anim", "video", "fill", "fx", "text_deco"];
const REPEATS = ["stretch", "repeat", "round", "space"];
/** Button kinds (2027-01-K2) and their short codes in variable names. */
const BUTTON_KINDS = { primary: "p", secondary: "s", link: "l" };
const BUTTON_STATES = { idle: "i", hover: "h", press: "p", disabled: "d", busy: "b" };
const BUTTON_MASKS = ["rect", "round", "pill", "squircle", "hex", "octagon", "slant_l", "slant_r", "notch", "ticket"];
const CLIP_MASKS = ["hex", "octagon", "slant_l", "slant_r", "notch", "ticket"];

/** Four edge numbers (top, right, bottom, left) → CSS text; `null` if invalid. */
function edges(list, lo, hi, unit = "") {
  if (!Array.isArray(list) || list.length !== 4)
    return null;
  const v = list.map((x) => num(x, lo, hi));
  return v.some((x) => x === null) ? null : v.map((x) => `${fmt(x)}${unit}`).join(" ");
}

/** Nine-slice parts of a resolved `slice` fill: `{ slice, width, repeat }` or `null`. */
function sliceParts(f) {
  const sl = edges(f?.slice, 0, 256);
  const w = edges(f?.width, 0, 96, "px");
  if (!sl || !w)
    return null;
  return { slice: f.fill ? `${sl} fill` : sl, width: w, repeat: REPEATS.includes(f.repeat) ? f.repeat : "stretch" };
}

/** Scheme of the stage: the look's only scheme, or the client's. */
export function stageScheme(resolved, client) {
  const s = Array.isArray(resolved?.schemes) ? resolved.schemes : [];
  if (s.length === 1 && (s[0] === "light" || s[0] === "dark"))
    return s[0];
  return client === "dark" ? "dark" : "light";
}

const ORDER = ["off", "reduced", "full"];

/** Effective motion level: the lowest of look, user, state and system (draft 4.4). */
export function motionLevel(view, resolved, systemReduced) {
  const levels = [resolved?.motion_level, view?.motion, view?.state === "static" ? "off" : "full", systemReduced ? "reduced" : "full"];
  let i = 2;
  for (const l of levels) {
    const j = ORDER.indexOf(l);
    if (j >= 0)
      i = Math.min(i, j);
  }
  return ORDER[i];
}

/** Sets the guard variables of a surface on an element (draft 5.2). */
export function setGuard(el, g) {
  if (!g)
    return;
  setColorVar(el, "--guard-bg", g.plate, num(g.alpha, 0, 1) ?? 1);
  setColorVar(el, "--guard-fg", g.text);
  setColorVar(el, "--guard-fg-2", g.text_2);
  setColorVar(el, "--guard-line", g.line);
  setColorVar(el, "--guard-accent", g.accent);
  setColorVar(el, "--guard-on-accent", g.on_accent);
  setEnum(el, "guard", (num(g.alpha, 0, 1) ?? 0) > 0 ? "plate" : "clear", ["plate", "clear"]);
  setEnum(el, "guardTone", g.dark ? "dark" : "light", ["dark", "light"]);
}

function setRole(stage, role, r, fonts) {
  if (!r)
    return;
  const key = fonts && FONTS.includes(r.font) ? r.font : "inter";
  stage.style.setProperty(`--lk-${role}-font`, `var(--lk-family-${key.replace("_", "-")})`);
  setNumVar(stage, `--lk-${role}-weight`, r.weight, 100, 900);
  stage.style.setProperty(`--lk-${role}-tracking`, `${fmt(num(r.tracking, -0.06, 0.25) ?? 0)}em`);
  setNumVar(stage, `--lk-${role}-leading`, r.leading, 0.9, 2);
  setLenVar(stage, `--lk-${role}-size`, r.size, 12, 160);
  setEnum(stage, `${role}Case`, CASES.includes(r.case) ? r.case : "none", CASES);
  setEnum(stage, `${role}Style`, r.style === "italic" ? "italic" : "normal", ["italic", "normal"]);
}

/** Applies a mask (named or path) to an element. */
function applyMask(el, mask, defs) {
  if (!mask)
    return;
  if (typeof mask.named === "string") {
    const m = namedMask(mask.named);
    if (m.radius)
      setProp(el, "border-radius", m.radius);
    if (m.clip)
      setProp(el, "clip-path", m.clip);
  }
  else if (Array.isArray(mask.path)) {
    const v = pathMask(defs, mask.path);
    if (v)
      setProp(el, "clip-path", v);
  }
}

/**
 * Prepares a stage. `view`: LookView of the core (or of the Studio preview).
 * `o`: `{ scheme, asset(key) → Promise<{url, still}>, reducedMotion, scroller,
 * onRunning(running, paused), fonts, video }`. Returns the runtime, or `null` if
 * the stage shows the client's standard.
 */
export function stageLook(stage, view, o) {
  stage.classList.add("stage");
  const resolved = view?.resolved;
  const state = view?.state;
  if (!resolved || (state !== "full" && state !== "static"))
    return null;
  const scheme = stageScheme(resolved, o.scheme);
  const sv = resolved[scheme];
  if (!sv || typeof sv !== "object")
    return null;
  stage.classList.add("lk-on");
  setEnum(stage, "scheme", scheme, ["light", "dark"]);
  setEnum(stage, "density", resolved.density, DENSITY);
  for (const [k, v] of Object.entries(resolved.radius ?? {}))
    if (["s", "m", "l", "xl"].includes(k))
      setLenVar(stage, `--lk-r-${k}`, v, 0, 40);
  const c = sv.colors ?? {};
  for (const role of ["bg", "surface", "surface_2", "text", "text_muted", "line", "accent", "accent_2", "c1", "c2", "c3", "c4", "c5", "c6", "c7", "c8"])
    if (isHex(c[role]))
      setColorVar(stage, `--lk-${role.replace("_", "-")}`, c[role]);
  setColorVar(stage, "--lk-on-accent", sv.on_accent);
  setColorVar(stage, "--lk-accent-mark", sv.accent_mark);
  const fonts = view.fonts !== false && o.fonts !== false;
  for (const r of ROLES)
    setRole(stage, r, resolved.type?.[r], fonts);
  const defs = document.createElementNS(SVG_NS, "svg");
  defs.setAttribute("class", "lk-defs");
  defs.setAttribute("aria-hidden", "true");
  defs.setAttribute("width", "0");
  defs.setAttribute("height", "0");
  stage.appendChild(defs);
  const level = motionLevel(view, resolved, o.reducedMotion);
  setEnum(stage, "motion", level, ["full", "reduced", "off"]);
  const director = new Director({
    root: stage,
    level,
    paused: !!view.paused,
    motions: resolved.motions ?? {},
    accent: c.accent,
    scroller: o.scroller ?? null,
    onRunning: o.onRunning,
  });
  const assets = resolved.assets ?? {};
  const cache = new Map();
  const load = (key) => {
    if (!cache.has(key))
      cache.set(key, o.asset(key).catch(() => null));
    return cache.get(key);
  };
  let glass = 0;
  // Narrow stages hide layers marked `narrow: hide`.
  new ResizeObserver(() => {
    stage.toggleAttribute("data-lk-narrow", stage.clientWidth < 900);
  }).observe(stage);

  const fillNode = (f) => {
    const el = h("div", { class: "lk-fill", attrs: { "aria-hidden": "true" } });
    switch (f?.kind) {
      case "color": {
        const v = rgba(f.color, f.alpha);
        if (!v)
          return null;
        setProp(el, "background-color", v);
        return el;
      }
      case "linear":
      case "radial":
      case "conic": {
        const g = gradient(f);
        if (!g)
          return null;
        setProp(el, "background-image", g);
        return el;
      }
      case "slice": {
        const parts = sliceParts(f);
        if (!assets[f.asset] || !parts)
          return null;
        el.classList.add("lk-slice");
        setProp(el, "opacity", fmt(num(f.alpha, 0, 1) ?? 1));
        setProp(el, "border-style", "solid");
        setProp(el, "border-color", "transparent");
        setProp(el, "border-width", parts.width);
        setProp(el, "border-image-slice", parts.slice);
        setProp(el, "border-image-width", parts.width);
        setProp(el, "border-image-repeat", parts.repeat);
        if (f.pixelated)
          setProp(el, "image-rendering", "pixelated");
        load(f.asset).then((x) => {
          const u = dataUrl(x?.url);
          if (u)
            setProp(el, "border-image-source", `url("${u}")`);
        });
        return el;
      }
      case "image":
      case "pattern": {
        if (!assets[f.asset])
          return null;
        const a = num(f.alpha, 0, 1) ?? 1;
        setProp(el, "opacity", fmt(a));
        if (f.kind === "image") {
          setProp(el, "background-size", f.fit === "contain" ? "contain" : f.fit === "stretch" ? "100% 100%" : "cover");
          const p = Array.isArray(f.position) ? f.position.map((x) => num(x, 0, 1) ?? 0.5) : [0.5, 0.5];
          setProp(el, "background-position", `${fmt(p[0] * 100)}% ${fmt(p[1] * 100)}%`);
          setProp(el, "background-repeat", "no-repeat");
        }
        else {
          const s = num(f.size, 16, 1024) ?? 256;
          setProp(el, "background-size", `${fmt(s)}px ${fmt(s)}px`);
          setProp(el, "background-repeat", "repeat");
          setProp(el, "mix-blend-mode", blend(f.blend));
        }
        load(f.asset).then((x) => {
          const u = dataUrl(x?.url);
          if (u)
            setProp(el, "background-image", `url("${u}")`);
        });
        return el;
      }
      default:
        return null;
    }
  };

  const vectorNode = (vec) => {
    if (!vec || !Array.isArray(vec.view) || !Array.isArray(vec.paths))
      return null;
    const w = num(vec.view[0], 1, 4096);
    const hh = num(vec.view[1], 1, 4096);
    if (w === null || hh === null)
      return null;
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("viewBox", `0 0 ${fmt(w)} ${fmt(hh)}`);
    svg.setAttribute("class", "lk-vector");
    for (const p of vec.paths.slice(0, 256)) {
      const parts = [];
      for (const cmd of Array.isArray(p.d) ? p.d : []) {
        const need = { M: 2, L: 2, Q: 4, C: 6, Z: 0 }[cmd.op];
        const ns = Array.isArray(cmd.pts) ? cmd.pts.map((x) => num(x, -4096, 8192)) : [];
        if (need === undefined || ns.length !== need || ns.some((x) => x === null))
          return null;
        parts.push(cmd.op + (ns.length ? " " + ns.map(fmt).join(" ") : ""));
      }
      const path = document.createElementNS(SVG_NS, "path");
      path.setAttribute("d", parts.join(" "));
      const color = (r) => (isHex(r) ? r : isHex(c[r]) ? c[r] : null);
      const fill = color(p.fill);
      path.setAttribute("fill", fill ? rgba(fill, num(p.alpha, 0, 1) ?? 1) : "none");
      path.setAttribute("fill-rule", p.rule === "evenodd" ? "evenodd" : "nonzero");
      const st = p.stroke;
      const sc = st ? color(st.color) : null;
      if (sc) {
        path.setAttribute("stroke", rgba(sc, num(st.alpha, 0, 1) ?? 1));
        path.setAttribute("stroke-width", fmt(num(st.width, 0.25, 64) ?? 1));
        path.setAttribute("stroke-linecap", ["butt", "round", "square"].includes(st.cap) ? st.cap : "butt");
        path.setAttribute("stroke-linejoin", ["miter", "round", "bevel"].includes(st.join) ? st.join : "miter");
      }
      svg.appendChild(path);
    }
    return svg;
  };

  const layerNode = (l, host) => {
    if (!LAYER_KINDS.includes(l?.kind))
      return null;
    const el = h("div", { class: "lk-layer", attrs: { "aria-hidden": "true", "data-kind": l.kind, "data-narrow": ["keep", "scale", "hide"].includes(l.narrow) ? l.narrow : "keep" } });
    const sized = l.size && (num(l.size.w, 1, 2000) !== null || num(l.size.h, 1, 2000) !== null || num(l.size.pct, 1, 200) !== null);
    if (!sized || l.kind === "video") {
      setProp(el, "inset", "0");
    }
    else {
      const ax = num(l.anchor?.[0], 0, 1) ?? 0.5;
      const ay = num(l.anchor?.[1], 0, 1) ?? 0.5;
      const ox = num(l.offset?.[0], -400, 400) ?? 0;
      const oy = num(l.offset?.[1], -400, 400) ?? 0;
      setProp(el, "left", `calc(${fmt(ax * 100)}% + ${fmt(ox)}px)`);
      setProp(el, "top", `calc(${fmt(ay * 100)}% + ${fmt(oy)}px)`);
      const pct = num(l.size.pct, 1, 200);
      const w = num(l.size.w, 1, 2000);
      const hh = num(l.size.h, 1, 2000);
      if (pct !== null)
        setProp(el, "width", `${fmt(pct)}%`);
      else if (w !== null)
        setProp(el, "width", `${fmt(w)}px`);
      if (hh !== null)
        setProp(el, "height", `${fmt(hh)}px`);
      const rot = num(l.rotate, -180, 180) ?? 0;
      const fx = l.flip === "x" ? -1 : 1;
      const fy = l.flip === "y" ? -1 : 1;
      setProp(el, "translate", `${fmt(-ax * 100)}% ${fmt(-ay * 100)}%`);
      setProp(el, "transform", `rotate(${fmt(rot)}deg) scale(${fx}, ${fy})`);
    }
    const op = num(l.opacity, 0, 1) ?? 1;
    setProp(el, "opacity", fmt(l.kind === "text_deco" ? Math.min(op, 0.35) : op));
    setProp(el, "mix-blend-mode", blend(l.blend));
    const bl = num(l.blur, 0, 16) ?? 0;
    if (bl > 0)
      setProp(el, "filter", `blur(${fmt(bl)}px)`);
    applyMask(el, l.mask, defs);
    switch (l.kind) {
      case "fill": {
        const f = fillNode(l.fill);
        if (!f)
          return null;
        el.appendChild(f);
        break;
      }
      case "fx": {
        const cv = h("canvas", { class: "lk-fx" });
        el.appendChild(cv);
        // Effects in front never cover guard elements (z-order, look.css) and are capped at 0.4.
        const params = { ...(l.params ?? {}) };
        if (l.z === "front")
          params.alpha = Math.min(0.4, num(params.alpha, 0, 1) ?? 0.4);
        queueMicrotask(() => {
          if (!director.addFx(cv, { fx: l.fx, params, colors: l.colors, seed: l.seed, animate: l.animate }))
            el.remove();
        });
        break;
      }
      case "image":
      case "pattern": {
        const a = assets[l.asset];
        if (!a)
          return null;
        const img = h("img", { class: "lk-img" });
        img.alt = "";
        img.decoding = "async";
        load(l.asset).then((x) => {
          const u = dataUrl(x?.url);
          if (u)
            img.src = u;
        });
        el.appendChild(img);
        break;
      }
      case "anim": {
        const a = assets[l.asset];
        if (!a)
          return null;
        const img = h("img", { class: "lk-img" });
        img.alt = "";
        el.appendChild(img);
        load(l.asset).then((x) => {
          const moving = a.still_only ? null : dataUrl(x?.url);
          const still = dataUrl(x?.still) ?? moving;
          if (still)
            img.src = still;
          if (moving)
            director.addMedia(img, (on) => {
              const want = on ? moving : still;
              if (want && img.src !== want)
                img.src = want;
            });
        });
        break;
      }
      case "vector": {
        const node = vectorNode(assets[l.asset]?.vector);
        if (!node)
          return null;
        el.appendChild(node);
        break;
      }
      case "text_deco": {
        if (typeof l.text !== "string")
          return null;
        el.classList.add("lk-display");
        el.appendChild(document.createTextNode(l.text.slice(0, 24)));
        const size = num(l.size?.h, 12, 400);
        if (size !== null)
          setProp(el, "font-size", `${fmt(size)}px`);
        break;
      }
      case "video": {
        const a = assets[l.asset];
        if (!a || !a.poster || o.video === false || view.video === false) {
          // Without video: the poster as a still.
          const p = a?.poster;
          if (!p || !assets[p])
            return null;
          const img = h("img", { class: "lk-img lk-cover" });
          img.alt = "";
          load(p).then((x) => {
            const u = dataUrl(x?.url);
            if (u)
              img.src = u;
          });
          el.appendChild(img);
          break;
        }
        videoLayer(el, host, a, l.asset);
        break;
      }
      default:
        return null;
    }
    director.attach(el, l.motion, "deco");
    return el;
  };

  /** Hero video (draft 3.3): muted, no controls, poster until checked, pause button. */
  const videoLayer = (el, host, a, key) => {
    const poster = h("img", { class: "lk-img lk-cover" });
    poster.alt = "";
    el.appendChild(poster);
    load(a.poster).then((x) => {
      const u = dataUrl(x?.url);
      if (u)
        poster.src = u;
    });
    const btn = h("button", { class: "lk-video-pause guard guard-pill", ariaLabel: t("look.pauseVideo"), title: t("look.pauseVideo"), attrs: { "data-action": "video-pause" } }, svgIcon("pause"));
    host.appendChild(btn);
    if (level !== "full") {
      btn.remove();
      return;
    }
    let video = null;
    let userPaused = false;
    let plays = 0;
    let since = 0;
    const set = (on) => {
      if (!video)
        return;
      const run = on && !userPaused && plays < 3 && (Date.now() - since < 60000 || !since);
      if (run && video.paused) {
        if (!since)
          since = Date.now();
        video.play().catch(() => undefined);
      }
      else if (!run && !video.paused)
        video.pause();
      poster.hidden = !!(run || video.currentTime > 0);
      btn.replaceChildren(svgIcon(run ? "pause" : "play"));
      btn.setAttribute("aria-label", run ? t("look.pauseVideo") : t("look.playVideo"));
      btn.title = btn.getAttribute("aria-label") ?? "";
    };
    btn.addEventListener("click", () => {
      userPaused = !userPaused;
      if (!userPaused) {
        plays = 0;
        since = Date.now();
      }
      set(director.live(el));
    });
    load(key).then(async (x) => {
      const u = dataUrl(x?.url);
      if (!u || !/^data:video\//.test(u))
        return;
      const src = await blobUrl(u);
      if (!src)
        return;
      video = h("video", { class: "lk-video" });
      video.muted = true;
      video.defaultMuted = true;
      video.playsInline = true;
      video.loop = false;
      video.controls = false;
      video.disablePictureInPicture = true;
      video.disableRemotePlayback = true;
      video.preload = "auto";
      video.addEventListener("contextmenu", (e) => e.preventDefault());
      video.addEventListener("ended", () => {
        plays++;
        if (plays < 3) {
          video.currentTime = 0;
          set(director.live(el));
        }
        else
          set(false);
      });
      video.src = src;
      // Flash check before the first visible frame (draft 3.3).
      const flashing = await (o.videoFlashes ? o.videoFlashes(video) : Promise.resolve(false));
      if (flashing) {
        video = null;
        btn.remove();
        return;
      }
      el.insertBefore(video, poster);
      director.addMedia(el, set);
    });
  };

  /**
   * Button styles (2027-01-K2): only variables and data attributes on the stage;
   * look.css maps them to the client's own buttons (main action, "…", layout links).
   * Label, price, progress and states stay the client's.
   */
  const buttons = () => {
    for (const [kind, k] of Object.entries(BUTTON_KINDS)) {
      const b = sv.buttons?.[kind];
      if (!b || typeof b !== "object")
        continue;
      const mask = BUTTON_MASKS.includes(b.mask) ? b.mask : "pill";
      const clip = CLIP_MASKS.includes(mask);
      setEnum(stage, `b${k}`, "on", ["on"]);
      setEnum(stage, `b${k}Mask`, mask, BUTTON_MASKS);
      setEnum(stage, `b${k}Case`, b.case, ["upper", "small_caps"]);
      setEnum(stage, `b${k}Motion`, b.motion, ["sink", "squish", "pop"]);
      setEnum(stage, `b${k}Hover`, Array.isArray(b.states) && b.states.includes("hover") ? "own" : "auto", ["own", "auto"]);
      setEnum(stage, `b${k}Press`, Array.isArray(b.states) && b.states.includes("press") ? "own" : "auto", ["own", "auto"]);
      if (b.radius !== null && b.radius !== undefined)
        setLenVar(stage, `--lk-b${k}-r`, b.radius, 0, 999);
      setLkVar(stage, `--lk-b${k}-tr`, `${fmt(num(b.tracking, -0.02, 0.2) ?? 0)}em`);
      setLenVar(stage, `--lk-b${k}-pad`, b.padding, 8, 40);
      setLenVar(stage, `--lk-b${k}-h`, b.min_height, 32, 64);
      setColorVar(stage, `--lk-b${k}-prog`, b.progress);
      setColorVar(stage, `--lk-b${k}-onprog`, b.on_progress);
      let pixel = false;
      for (const [state, st] of Object.entries(BUTTON_STATES)) {
        const f = b[state];
        if (!f || typeof f !== "object")
          continue;
        const v = (name, value) => setLkVar(stage, `--lk-b${k}${st}-${name}`, value);
        const fills = Array.isArray(f.fills) ? f.fills.slice(0, 4) : [];
        const layers = [];
        for (const x of fills) {
          if (x?.kind === "color") {
            const c = rgba(x.color, x.alpha);
            if (c)
              layers.unshift(`linear-gradient(${c}, ${c})`);
          }
          else if (["linear", "radial", "conic"].includes(x?.kind)) {
            const g = gradient(x);
            if (g)
              layers.unshift(g);
          }
        }
        v("bg", layers.length ? layers.join(", ") : "none");
        const sl = fills.find((x) => x?.kind === "slice" && assets[x.asset]);
        const parts = sl ? sliceParts(sl) : null;
        if (parts) {
          v("sl", parts.slice);
          v("sw", parts.width);
          v("rep", parts.repeat);
          v("sa", fmt(num(sl.alpha, 0, 1) ?? 1));
          pixel ||= !!sl.pixelated;
          load(sl.asset).then((x) => {
            const u = dataUrl(x?.url);
            if (u)
              v("src", `url("${u}")`);
          });
        }
        else {
          v("src", "none");
          v("sw", "0px");
          v("sa", "0");
        }
        // Shadows, glow, border (as an inner line) and the safety ring.
        const outer = [];
        const sh = shadow(f.shadow);
        if (sh)
          outer.push(sh);
        const g = f.glow;
        if (g && isHex(g.color)) {
          const c = rgba(g.color, num(g.alpha, 0, 0.8) ?? 0);
          const blur = num(g.blur, 0, 24);
          if (c && blur)
            outer.push(`0 0 ${fmt(blur)}px 0 ${c}`);
        }
        const inner = [];
        const bd = f.border;
        if (Array.isArray(bd) && isHex(bd[0]) && (num(bd[1], 0, 4) ?? 0) > 0)
          inner.push(`inset 0 0 0 ${fmt(num(bd[1], 0, 4))}px ${rgba(bd[0], num(bd[2], 0, 1) ?? 1)}`);
        if (f.ring)
          outer.push("0 0 0 2px var(--guard-fg, currentColor)");
        if (clip) {
          // Shapes with corners clip box shadows: drop shadows on the button instead.
          const drops = [];
          for (const s of Array.isArray(f.shadow) ? f.shadow.slice(0, 2) : []) {
            const c = rgba(s.color, num(s.alpha, 0, 0.6) ?? 0);
            if (c)
              drops.push(`drop-shadow(${fmt(num(s.x, -24, 24) ?? 0)}px ${fmt(num(s.y, -24, 24) ?? 0)}px ${fmt(num(s.blur, 0, 48) ?? 0)}px ${c})`);
          }
          if (g && isHex(g.color) && num(g.blur, 0, 24))
            drops.push(`drop-shadow(0 0 ${fmt(num(g.blur, 0, 24))}px ${rgba(g.color, num(g.alpha, 0, 0.8) ?? 0)})`);
          v("sh", inner.length ? inner.join(", ") : "none");
          v("fsh", drops.length ? drops.join(" ") : "opacity(1)");
        }
        else {
          const all = [...outer, ...inner];
          v("sh", all.length ? all.join(", ") : "none");
          v("fsh", "opacity(1)");
        }
        setColorVar(stage, `--lk-b${k}${st}-fg`, f.text);
        if (f.plate && isHex(f.plate.color))
          setColorVar(stage, `--lk-b${k}${st}-pl`, f.plate.color, num(f.plate.alpha, 0, 0.55) ?? 0.55);
        else
          v("pl", "transparent");
      }
      setEnum(stage, `b${k}Pixel`, pixel ? "on" : "", ["on"]);
    }
  };
  buttons();

  const glassOk = () => glass++ < 2;

  /** Paints a surface (resolved `SurfaceView`) onto an element. */
  const paint = (el, s, opts = {}) => {
    if (!s || typeof s !== "object")
      return;
    el.classList.add("lk-surface");
    const bg = h("div", { class: "lk-bg", attrs: { "aria-hidden": "true" } });
    for (const f of Array.isArray(s.fills) ? s.fills.slice(0, 4) : []) {
      const n = fillNode(f);
      if (n)
        bg.appendChild(n);
    }
    if (s.gloss && ["soft", "edge", "sheen", "inner"].includes(s.gloss.kind)) {
      const g = h("div", { class: "lk-gloss", attrs: { "aria-hidden": "true" } });
      setEnum(g, "gloss", s.gloss.kind, ["soft", "edge", "sheen", "inner"]);
      setNumVar(g, "--lk-gloss", s.gloss.strength, 0, 1);
      bg.appendChild(g);
    }
    // The veil lies above fills and layers, below the content (draft 2.9 step 3).
    let veil = null;
    if (s.text?.veil && isHex(s.text.veil.color)) {
      veil = h("div", { class: "lk-veil", attrs: { "aria-hidden": "true" } });
      setProp(veil, "background-color", rgba(s.text.veil.color, num(s.text.veil.alpha, 0, 0.55) ?? 0.55));
    }
    const border = s.border;
    if (Array.isArray(border) && isHex(border[0]) && (num(border[1], 0, 4) ?? 0) > 0) {
      setProp(bg, "border-width", `${fmt(num(border[1], 0, 4))}px`);
      setProp(bg, "border-style", "solid");
      setProp(bg, "border-color", rgba(border[0], num(border[2], 0, 1) ?? 1));
    }
    const gl = num(s.glass, 0, 20) ?? 0;
    if (gl > 0 && glassOk()) {
      setProp(bg, "backdrop-filter", `blur(${fmt(gl)}px)`);
      setProp(bg, "-webkit-backdrop-filter", `blur(${fmt(gl)}px)`);
    }
    if (s.radius !== null && s.radius !== undefined)
      setLenVar(el, "--lk-radius", s.radius, 0, 999);
    const sh = shadow(s.shadow);
    if (sh)
      setProp(el, "box-shadow", sh);
    if (s.padding !== null && s.padding !== undefined)
      setLenVar(el, "--lk-pad", s.padding, 0, 64);
    if ((num(s.min_height, 0, 720) ?? 0) > 0)
      setLenVar(el, "--lk-min-h", s.min_height, 0, 720);
    for (const [k, top] of [["edge_bottom", false], ["edge_top", true]]) {
      const e = s[k];
      if (e && typeof e.shape === "string") {
        const p = edgePolygon(e.shape, e.height, top);
        if (p) {
          setProp(bg, "clip-path", p);
          setLenVar(el, top ? "--lk-edge-top" : "--lk-edge-bottom", e.height, 8, 96);
        }
      }
    }
    setColorVar(el, "--lk-fg", s.text?.color);
    setColorVar(el, "--lk-fg-2", s.text?.muted);
    setGuard(el, s.guard);
    el.toggleAttribute("data-lk-busy", !!s.busy);
    el.prepend(bg);
    if (veil)
      bg.after(veil);
    if (opts.viewport)
      bg.classList.add("lk-page-bg");
    if (opts.layers !== false && Array.isArray(s.layers) && s.layers.length) {
      const vp = opts.viewport ? " lk-viewport" : "";
      const back = h("div", { class: `lk-layers${vp}`, attrs: { "aria-hidden": "true" } });
      const front = h("div", { class: `lk-layers lk-front${vp}`, attrs: { "aria-hidden": "true" } });
      let bleed = 0;
      for (const l of s.layers.slice(0, 6)) {
        const n = layerNode(l, el);
        if (!n)
          continue;
        bleed = Math.max(bleed, num(l.bleed, 0, 120) ?? 0);
        (l.z === "front" && l.kind === "fx" ? front : back).appendChild(n);
      }
      if (bleed)
        setLenVar(back, "--lk-bleed", bleed, 0, 120);
      if (back.childNodes.length) {
        bg.after(back);
        if (veil)
          back.after(veil);
      }
      if (front.childNodes.length) {
        // The stage keeps its front effects at the start (sticky to the viewport).
        if (opts.viewport)
          (back.isConnected ? back : bg).after(front);
        else
          el.appendChild(front);
      }
    }
  };

  /** Applies a tile style to a card element. */
  const tileStyle = (el, name) => {
    const ts = sv.tiles?.[name] ?? sv.tiles?.default;
    if (!ts)
      return null;
    setEnum(el, "tile", VARIANTS.includes(ts.variant) ? ts.variant : "card", VARIANTS);
    setEnum(el, "hover", HOVERS.includes(ts.hover) ? ts.hover : (resolved.motions?.[ts.hover] ? "custom" : "none"), [...HOVERS, "custom"]);
    setEnum(el, "name", NAMES.includes(ts.name) ? ts.name : "below", NAMES);
    setNumVar(el, "--lk-aspect", ASPECTS[ts.aspect] ?? 0.75, 0.3, 2);
    if (ts.radius !== null && ts.radius !== undefined)
      setLenVar(el, "--lk-tile-r", ts.radius, 0, 999);
    paint(el, ts.surface, { layers: false });
    if (level === "full" && resolved.motions?.[ts.hover] && !HOVERS.includes(ts.hover))
      director.attach(el, [{ on: "hover", use: ts.hover }], "control");
    return ts;
  };

  return {
    scheme,
    sv,
    resolved,
    level,
    director,
    defs,
    paint,
    tileStyle,
    /** Mask for tile art (shape.tile_mask or the tile style's mask). */
    tileMask(el, ts) {
      applyMask(el, ts?.mask ?? resolved.tile_mask, defs);
    },
    /** Surface view by name. */
    surface(name) {
      return sv.surfaces?.[name] ?? null;
    },
    /** Did the look design this surface (fills or layers)? */
    designed(name) {
      const s = sv.surfaces?.[name];
      return !!s && ((s.fills?.length ?? 0) > 0 || (s.layers?.length ?? 0) > 0 || (num(s.min_height, 0, 720) ?? 0) > 0);
    },
    /** Block style (`styles.<name>`). */
    style(name) {
      return typeof name === "string" ? sv.styles?.[name] ?? null : null;
    },
    /** Applies the page surface and its width to the stage. */
    page(el) {
      const p = sv.surfaces?.page;
      setEnum(el, "width", WIDTHS.includes(p?.width) ? p.width : "normal", WIDTHS);
      setEnum(el, "attach", p?.attach === "fixed" ? "fixed" : "scroll", ["fixed", "scroll"]);
      paint(el, p, { viewport: true });
    },
    /** Content motion of a block (enter, in_view). */
    motion(el, triggers, kind = "content") {
      director.attach(el, triggers, kind);
    },
    destroy() {
      director.destroy();
    },
  };
}

/** `data:` URL → `blob:` URL (video needs `media-src blob:`, nothing else). */
async function blobUrl(u) {
  const m = /^data:(video\/(?:webm|mp4));base64,([A-Za-z0-9+/]+={0,2})$/.exec(u);
  if (!m)
    return null;
  const bin = atob(m[2]);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++)
    bytes[i] = bin.charCodeAt(i);
  return URL.createObjectURL(new Blob([bytes], { type: m[1] }));
}

/**
 * Samples a video for the flash check (draft 3.3): seeks through it 10 times a
 * second, reduces each frame to a 4 × 4 grid and returns samples for the core.
 */
export async function sampleVideo(video) {
  await new Promise((res) => {
    if (video.readyState >= 1)
      res(null);
    else {
      video.addEventListener("loadedmetadata", () => res(null), { once: true });
      video.addEventListener("error", () => res(null), { once: true });
    }
  });
  const dur = num(video.duration, 0, 20) ?? 0;
  const cv = document.createElement("canvas");
  cv.width = 16;
  cv.height = 16;
  const ctx = cv.getContext("2d", { willReadFrequently: true });
  const out = [];
  if (!ctx || !dur)
    return out;
  const lin = (v) => {
    const c = v / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  for (let tt = 0; tt <= dur && out.length < 220; tt += 0.1) {
    await new Promise((res) => {
      video.addEventListener("seeked", () => res(null), { once: true });
      video.currentTime = tt;
      setTimeout(() => res(null), 400);
    });
    ctx.drawImage(video, 0, 0, 16, 16);
    const d = ctx.getImageData(0, 0, 16, 16).data;
    const luma = [];
    const red = [];
    for (let cy = 0; cy < 4; cy++)
      for (let cx = 0; cx < 4; cx++) {
        let l = 0;
        let r = 0;
        let g = 0;
        let b = 0;
        for (let y = cy * 4; y < cy * 4 + 4; y++)
          for (let x = cx * 4; x < cx * 4 + 4; x++) {
            const i = (y * 16 + x) * 4;
            const R = lin(d[i]);
            const G = lin(d[i + 1]);
            const B = lin(d[i + 2]);
            l += 0.2126 * R + 0.7152 * G + 0.0722 * B;
            r += R;
            g += G;
            b += B;
          }
        luma.push(l / 16);
        red.push(r + g + b > 0.8 && r >= 0.8 * (r + g + b));
      }
    out.push({ t: tt * 1000, luma, red });
  }
  video.currentTime = 0;
  return out;
}
