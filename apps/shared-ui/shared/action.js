// The one main action of an item: a single button that changes its form instead of
// being replaced by a row of buttons. Install → progress (fill and percent, click
// pauses, click again resumes) → Launch or Open; Update when an update is there.
// `size: "s"` is the compact form on tiles: a pill, during a download a ring with a
// pause or resume glyph. A hidden progressbar carries the value for screen readers.
import { h, svgEl, svgIcon } from "./dom.js";

const RING = 2 * Math.PI * 11;

/**
 * @typedef {{ mode?: "idle" | "progress" | "waiting", label: string, aria?: string,
 *   icon?: string | null, percent?: number | null, paused?: boolean, quiet?: boolean,
 *   filled?: boolean, disabled?: boolean, onClick?: (() => unknown) | null, action?: string }} ActState
 */

/**
 * @param {{ size?: "l" | "s", progressLabel: string }} o
 * @returns {{ el: HTMLElement, button: HTMLButtonElement, set: (s: ActState) => void }}
 */
export function actionButton(o) {
  const small = o.size === "s";
  const label = h("span", { class: "act-label" });
  const fillLabel = h("span", { class: "act-fill-label" });
  const fill = h("span", { class: "act-fill", attrs: { "aria-hidden": "true" } }, fillLabel);
  const ringFill = svgEl("circle", { class: "ring-fill", cx: 14, cy: 14, r: 11, "stroke-dasharray": RING.toFixed(2), "stroke-dashoffset": RING.toFixed(2) });
  const pauseGlyph = svgEl("g", { class: "ring-glyph" }, svgEl("rect", { x: 10.5, y: 9.5, width: 2.5, height: 9, rx: 0.8 }), svgEl("rect", { x: 15, y: 9.5, width: 2.5, height: 9, rx: 0.8 }));
  const playGlyph = svgEl("path", { class: "ring-glyph", d: "M11.5 9.2v9.6l7.6-4.8z" });
  const ring = small ? svgEl("svg", { class: "act-ring", viewBox: "0 0 28 28", "aria-hidden": "true", focusable: "false" }, svgEl("circle", { class: "ring-track", cx: 14, cy: 14, r: 11 }), ringFill, pauseGlyph, playGlyph) : null;
  /** @type {ActState} */
  let state = { label: "" };
  const button = /** @type {HTMLButtonElement} */ (h("button", { class: `act${small ? " act-sm" : ""}`, onClick: (e) => {
    e.stopPropagation();
    state.onClick?.();
  } }, label, fill, ring));
  const bar = h("span", { class: "sr-only", role: "progressbar", ariaLabel: o.progressLabel, attrs: { "aria-valuemin": "0", "aria-valuemax": "100", hidden: true } });
  const el = h("span", { class: "act-wrap" }, button, bar);
  const set = (s) => {
    state = s;
    const mode = s.mode ?? "idle";
    const content = () => [s.icon ? svgIcon(s.icon) : null, h("span", null, s.label)].filter(Boolean);
    label.replaceChildren(...content());
    fillLabel.replaceChildren(...content());
    button.classList.toggle("is-progress", mode === "progress" || mode === "waiting");
    button.classList.toggle("is-waiting", mode === "waiting");
    button.classList.toggle("is-quiet", !!s.quiet);
    button.classList.toggle("is-filled", !!s.filled && !small);
    button.disabled = !!s.disabled;
    button.setAttribute("aria-label", s.aria ?? s.label);
    button.title = small ? s.aria ?? s.label : "";
    if (s.action)
      button.dataset.action = s.action;
    const p = mode === "progress" && typeof s.percent === "number" ? Math.max(0, Math.min(100, s.percent)) : null;
    button.style.setProperty("--p", `${p ?? 0}%`);
    ringFill.setAttribute("stroke-dashoffset", (RING * (1 - (p ?? 0) / 100)).toFixed(2));
    pauseGlyph.style.display = s.paused ? "none" : "";
    playGlyph.style.display = s.paused ? "" : "none";
    bar.hidden = mode === "idle";
    if (p === null)
      bar.removeAttribute("aria-valuenow");
    else
      bar.setAttribute("aria-valuenow", String(Math.floor(p)));
  };
  return { el, button, set };
}
