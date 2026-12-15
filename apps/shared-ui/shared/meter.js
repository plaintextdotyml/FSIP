// Progress bar of a download: a thin bar in the store colour; the part reused from
// files already on disk in a lighter tone. Without a known size it shows a moving
// segment. ARIA: progressbar.
import { h } from "./dom.js";

/**
 * @param {string} label accessible name
 * @returns {{ el: HTMLElement, set: (percent: number | null, reusedPercent?: number) => void }}
 */
export function meter(label) {
  const done = h("span", { class: "meter-done" });
  const reused = h("span", { class: "meter-reused" });
  const el = h("div", { class: "meter", role: "progressbar", ariaLabel: label, attrs: { "aria-valuemin": "0", "aria-valuemax": "100" } }, done, reused);
  const set = (p, kept = 0) => {
    el.classList.toggle("meter-busy", p === null);
    if (p === null) {
      el.removeAttribute("aria-valuenow");
      done.style.width = "";
      reused.style.width = "0";
      return;
    }
    el.setAttribute("aria-valuenow", String(Math.floor(p)));
    done.style.width = `${Math.max(0, Math.min(100, p))}%`;
    reused.style.width = `${Math.max(0, Math.min(p, kept))}%`;
  };
  return { el, set };
}
