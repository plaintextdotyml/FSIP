// Motion of look@1 (draft 4): keyframes of the resolved look become Web Animations
// built from checked numbers; triggers, motion levels, pause, budgets and the
// 60-second rule live here. Store strings never reach `animate()`.
import { createFx, STATIC_OK } from "./fx.js";
import { fmt, num, rgba } from "./setters.js";

const LIGHT = ["x", "y", "x_pct", "y_pct", "scale", "scale_x", "scale_y", "rotate", "skew_x", "skew_y", "tilt_x", "tilt_y", "opacity", "shift"];
const REST = { scale: 1, scale_x: 1, scale_y: 1, opacity: 1, brightness: 1, saturate: 1, reveal: 1, draw: 1 };
const LIMITS = {
  x: [-400, 400], y: [-400, 400], x_pct: [-100, 100], y_pct: [-100, 100], scale: [0, 3], scale_x: [0, 3], scale_y: [0, 3],
  rotate: [-360, 360], skew_x: [-20, 20], skew_y: [-20, 20], tilt_x: [-12, 12], tilt_y: [-12, 12], opacity: [0, 1],
  blur: [0, 16], brightness: [0.5, 1.5], saturate: [0, 2], glow: [0, 1], reveal: [0, 1],
};
/** Limits for controls of the store (tiles, links), draft 4.3 No. 3. */
const CONTROL = { x: [-24, 24], y: [-24, 24], scale: [0.9, 1.06], scale_x: [0.9, 1.06], scale_y: [0.9, 1.06], tilt_x: [-6, 6], tilt_y: [-6, 6] };

function v(props, k, kind) {
  const lim = (kind === "control" && CONTROL[k]) || LIMITS[k];
  if (!lim)
    return null;
  return num(props[k], lim[0], lim[1]);
}

/** One keyframe object for `element.animate()`. */
function frame(props, kind, accent) {
  const out = {};
  const tr = [];
  const x = v(props, "x", kind);
  const y = v(props, "y", kind);
  if (x !== null || y !== null)
    tr.push(`translate(${fmt(x ?? 0)}px, ${fmt(y ?? 0)}px)`);
  const xp = v(props, "x_pct", kind);
  const yp = v(props, "y_pct", kind);
  if (xp !== null || yp !== null)
    tr.push(`translate(${fmt(xp ?? 0)}%, ${fmt(yp ?? 0)}%)`);
  const tx = v(props, "tilt_x", kind);
  const ty = v(props, "tilt_y", kind);
  if (tx !== null || ty !== null)
    tr.push(`perspective(800px) rotateX(${fmt(tx ?? 0)}deg) rotateY(${fmt(ty ?? 0)}deg)`);
  const r = v(props, "rotate", kind);
  if (r !== null)
    tr.push(`rotate(${fmt(r)}deg)`);
  const sx = v(props, "skew_x", kind);
  const sy = v(props, "skew_y", kind);
  if (sx !== null || sy !== null)
    tr.push(`skew(${fmt(sx ?? 0)}deg, ${fmt(sy ?? 0)}deg)`);
  const s = v(props, "scale", kind);
  const scx = v(props, "scale_x", kind);
  const scy = v(props, "scale_y", kind);
  if (s !== null || scx !== null || scy !== null)
    tr.push(`scale(${fmt((s ?? 1) * (scx ?? 1))}, ${fmt((s ?? 1) * (scy ?? 1))})`);
  if (tr.length)
    out.transform = tr.join(" ");
  const o = v(props, "opacity", kind);
  if (o !== null)
    out.opacity = o;
  const fl = [];
  const b = v(props, "blur", kind);
  if (b !== null)
    fl.push(`blur(${fmt(b)}px)`);
  const br = v(props, "brightness", kind);
  if (br !== null)
    fl.push(`brightness(${fmt(br)})`);
  const sa = v(props, "saturate", kind);
  if (sa !== null)
    fl.push(`saturate(${fmt(sa)})`);
  const g = v(props, "glow", kind);
  const gc = rgba(accent, 0.55 * (g ?? 0));
  if (g !== null && gc)
    fl.push(`drop-shadow(0 0 ${fmt(4 + 18 * g)}px ${gc})`);
  if (fl.length)
    out.filter = fl.join(" ");
  const rv = v(props, "reveal", kind);
  if (rv !== null)
    out.clipPath = `inset(0 ${fmt((1 - rv) * 100)}% 0 0)`;
  return out;
}

function easing(k) {
  if (Number.isInteger(k.steps) && k.steps >= 1 && k.steps <= 24)
    return `steps(${k.steps})`;
  const c = Array.isArray(k.cubic) ? k.cubic.map((x, i) => num(x, i % 2 ? -1 : 0, i % 2 ? 2 : 1)) : [];
  return c.length === 4 && c.every((x) => x !== null) ? `cubic-bezier(${c.map(fmt).join(", ")})` : "linear";
}

/**
 * Keyframes of a resolved motion. `kind`: `deco` (decoration), `content` (end state
 * is the natural state), `control` (tiles: tighter limits).
 */
export function keyframes(m, kind, accent, onlyFade = false) {
  if (!m || !Array.isArray(m.keys) || m.keys.length < 2 || m.keys.length > 400)
    return null;
  const keys = m.keys.map((k) => {
    const offset = num(k.offset, 0, 1);
    if (offset === null || !k.props || typeof k.props !== "object")
      return null;
    let props = k.props;
    if (onlyFade)
      props = "opacity" in props ? { opacity: props.opacity } : {};
    return { ...frame(props, kind, accent), offset, easing: easing(k) };
  });
  if (keys.some((k) => k === null))
    return null;
  if (kind !== "deco") {
    // Content and controls end in their natural state (draft 4.3 No. 2).
    const rest = Object.fromEntries(Object.keys(m.keys[0].props ?? {}).map((p) => [p, REST[p] ?? 0]));
    keys[keys.length - 1] = { ...frame(onlyFade ? { opacity: 1 } : rest, kind, accent), offset: 1 };
  }
  return keys;
}

function timing(m, loop) {
  const iters = loop ? Infinity : (num(m.iterations, 1, 10) ?? 1);
  return {
    duration: num(m.duration, 80, loop ? 120000 : 20000) ?? 480,
    delay: num(m.delay, 0, 2000) ?? 0,
    iterations: m.iterations === 0 ? Infinity : iters,
    direction: m.alternate ? "alternate" : "normal",
    fill: "both",
  };
}

function lightOnly(m) {
  return m.keys.every((k) => Object.keys(k.props ?? {}).every((p) => LIGHT.includes(p)));
}

/**
 * Runs everything that moves on one stage: motions, effects, animated images,
 * videos. `level`: `full`, `reduced`, `off`; `paused`: the user's pause.
 */
export class Director {
  constructor(o) {
    this.root = o.root ?? null;
    this.level = o.level;
    this.paused = !!o.paused;
    this.motions = o.motions ?? {};
    this.accent = o.accent;
    this.scroller = o.scroller ?? null;
    this.onRunning = o.onRunning ?? (() => undefined);
    this.loops = new Set();
    this.fxs = new Set();
    this.media = new Set();
    this.scrolls = new Set();
    this.visible = new WeakMap();
    this.idle = false;
    this.running = { light: 0, heavy: 0 };
    this.io = new IntersectionObserver((entries) => {
      for (const e of entries)
        this.visible.set(e.target, e.isIntersecting && e.intersectionRatio > 0);
      this.sync();
    }, { threshold: [0, 0.2, 0.5] });
    this.idleTimer = 0;
    this.last = 0;
    this.raf = 0;
    this.onInput = () => this.wake();
    this.onVis = () => this.sync();
    for (const ev of ["pointermove", "keydown", "wheel", "pointerdown"])
      window.addEventListener(ev, this.onInput, { passive: true });
    window.addEventListener("blur", this.onVis);
    window.addEventListener("focus", this.onVis);
    document.addEventListener("visibilitychange", this.onVis);
    this.onScroll = () => this.scrollTick();
    this.scroller?.addEventListener("scroll", this.onScroll, { passive: true });
    this.wake();
  }

  /** Something on the stage runs by itself (pause button shows). */
  hasAutoplay() {
    return this.level === "full" && (this.loops.size > 0 || [...this.fxs].some((f) => f.fx.moving) || this.media.size > 0);
  }

  /** May self-running things play now? */
  live(el = null) {
    return this.level === "full" && !this.paused && !this.idle && !document.hidden && document.hasFocus() && (!el || this.visible.get(el) !== false);
  }

  wake() {
    if (this.root && !this.root.isConnected && this.started) {
      this.destroy();
      return;
    }
    this.started = true;
    clearTimeout(this.idleTimer);
    const was = this.idle;
    this.idle = false;
    // Draft 7.3: what runs by itself stops after 60 s without input.
    this.idleTimer = setTimeout(() => {
      this.idle = true;
      this.sync();
    }, 60000);
    if (was)
      this.sync();
  }

  /** Starts or stops loops, effects and media to match the state. */
  sync() {
    if (this.root && !this.root.isConnected && this.started) {
      this.destroy();
      return;
    }
    for (const a of this.loops) {
      const on = this.live(a.el);
      if (on && a.anim.playState !== "running")
        a.anim.play();
      else if (!on && a.anim.playState === "running")
        a.anim.pause();
    }
    for (const m of this.media)
      m.set(this.live(m.el));
    if ([...this.fxs].some((f) => this.live(f.el) && f.fx.moving)) {
      if (!this.raf)
        this.raf = requestAnimationFrame((t) => this.tick(t));
    }
    this.onRunning(this.hasAutoplay(), this.paused);
  }

  tick(t) {
    this.raf = 0;
    this.started = true;
    if (this.root && !this.root.isConnected) {
      this.destroy();
      return;
    }
    const dt = this.last ? (t - this.last) / 1000 : 0;
    // At most 30 frames per second.
    if (dt >= 1 / 31 || !this.last) {
      this.last = t;
      for (const f of this.fxs)
        if (this.live(f.el) && f.fx.moving)
          f.fx.frame(dt);
    }
    if ([...this.fxs].some((f) => this.live(f.el) && f.fx.moving))
      this.raf = requestAnimationFrame((x) => this.tick(x));
    else
      this.last = 0;
  }

  setPaused(on) {
    this.paused = on;
    this.sync();
  }

  /** Effect layer on a canvas. */
  addFx(canvas, spec) {
    if (this.level === "off" && !STATIC_OK.includes(spec.fx))
      return false;
    const fx = createFx(canvas, spec);
    if (!fx)
      return false;
    const entry = { el: canvas, fx };
    this.fxs.add(entry);
    this.io.observe(canvas);
    requestAnimationFrame(() => fx.still());
    new ResizeObserver(() => fx.resize()).observe(canvas);
    this.sync();
    return true;
  }

  /** Animated image or video: `set(on)` switches between moving and still. */
  addMedia(el, set) {
    const m = { el, set };
    this.media.add(m);
    this.io.observe(el);
    set(false);
    this.sync();
  }

  /** Attaches triggers to an element (`kind`: deco, content, control). */
  attach(el, triggers, kind) {
    if (!Array.isArray(triggers) || this.level === "off")
      return;
    const seen = new Set();
    for (const t of triggers.slice(0, 8)) {
      if (!t || seen.has(t.on))
        continue;
      seen.add(t.on);
      const m = this.motions[t.use];
      if (!m)
        continue;
      if (kind !== "deco" && !["enter", "in_view", "hover", "press"].includes(t.on))
        continue;
      const fade = this.level === "reduced";
      if (fade && !["enter", "in_view"].includes(t.on))
        continue;
      if (t.on === "enter" || t.on === "in_view")
        this.once(el, m, kind, t, fade);
      else if (t.on === "loop" && kind === "deco")
        this.loop(el, m);
      else if (t.on === "hover")
        this.hover(el, m, kind);
      else if (t.on === "scroll" && kind === "deco" && lightOnly(m))
        this.scroll(el, m);
    }
  }

  budget(m) {
    const heavy = !!m.expensive;
    if (this.running.light >= 16 || (heavy && this.running.heavy >= 3))
      return false;
    this.running.light++;
    if (heavy)
      this.running.heavy++;
    return true;
  }

  release(m) {
    this.running.light = Math.max(0, this.running.light - 1);
    if (m.expensive)
      this.running.heavy = Math.max(0, this.running.heavy - 1);
  }

  once(el, m, kind, t, fade) {
    const kf = keyframes(m, kind, this.accent, fade);
    if (!kf || !this.budget(m))
      return;
    const run = () => {
      const tm = timing(m, false);
      if (fade)
        tm.duration = Math.min(200, tm.duration);
      // Content is invisible at most 1.2 s, decoration 3 s (draft 4.2).
      const cap = kind === "deco" ? 3000 : 1200;
      const stagger = num(t.stagger, 0, 120) ?? 0;
      const index = Math.min(11, Number(el.dataset.lkIndex ?? 0) || 0);
      tm.delay = Math.min(tm.delay + stagger * index, cap - Math.min(cap, tm.duration));
      tm.iterations = 1;
      tm.duration = Math.min(tm.duration, cap);
      // While a control enters it takes no clicks (T6).
      if (kind === "control")
        el.classList.add("lk-entering");
      const a = el.animate(kf, { ...tm, fill: kind === "deco" ? "both" : "backwards" });
      a.finished.then(() => {
        el.classList.remove("lk-entering");
        this.release(m);
      }, () => this.release(m));
    };
    if (t.on === "enter") {
      run();
      return;
    }
    const io = new IntersectionObserver((es) => {
      if (es.some((e) => e.intersectionRatio >= 0.2)) {
        io.disconnect();
        run();
      }
    }, { threshold: [0.2] });
    io.observe(el);
  }

  loop(el, m) {
    const kf = keyframes(m, "deco", this.accent);
    if (!kf || !this.budget(m))
      return;
    const anim = el.animate(kf, timing(m, true));
    anim.pause();
    this.loops.add({ el, anim });
    this.io.observe(el);
    this.sync();
  }

  hover(el, m, kind) {
    const kf = keyframes(m, kind === "control" ? "control" : "deco", this.accent);
    if (!kf)
      return;
    // Hover ends where it started: the forward keyframes, played back on leave.
    const fwd = kf.slice(0, -1).concat([{ ...kf[kf.length - 1] }]);
    let a = null;
    const go = (dir) => {
      if (!a) {
        a = el.animate(fwd, { duration: Math.min(400, num(m.duration, 80, 400) ?? 240), fill: "both", easing: "ease-out" });
        a.pause();
      }
      a.playbackRate = dir;
      a.play();
    };
    const on = () => go(1);
    const off = () => go(-1);
    el.addEventListener("pointerenter", on);
    el.addEventListener("pointerleave", off);
    el.addEventListener("focusin", on);
    el.addEventListener("focusout", off);
  }

  scroll(el, m) {
    const kf = keyframes(m, "deco", this.accent);
    if (!kf)
      return;
    // Parallax: at most 120 px.
    for (const k of kf)
      if (k.transform)
        k.transform = k.transform.replace(/translate\((-?[0-9.]+)px, (-?[0-9.]+)px\)/, (_s, a, b) => `translate(${fmt(Math.max(-120, Math.min(120, Number(a))))}px, ${fmt(Math.max(-120, Math.min(120, Number(b))))}px)`);
    const anim = el.animate(kf, { duration: 1000, fill: "both" });
    anim.pause();
    this.scrolls.add({ el, anim });
    this.scrollTick();
  }

  scrollTick() {
    if (!this.scrolls.size)
      return;
    const vh = window.innerHeight || 800;
    for (const s of this.scrolls) {
      const r = s.el.getBoundingClientRect();
      const p = Math.min(1, Math.max(0, (vh - r.top) / (vh + r.height)));
      s.anim.currentTime = p * 1000;
    }
  }

  destroy() {
    clearTimeout(this.idleTimer);
    cancelAnimationFrame(this.raf);
    this.io.disconnect();
    for (const ev of ["pointermove", "keydown", "wheel", "pointerdown"])
      window.removeEventListener(ev, this.onInput);
    window.removeEventListener("blur", this.onVis);
    window.removeEventListener("focus", this.onVis);
    document.removeEventListener("visibilitychange", this.onVis);
    this.scroller?.removeEventListener("scroll", this.onScroll);
    for (const a of this.loops)
      a.anim.cancel();
    for (const m of this.media)
      m.set(false);
  }
}
