// (i) next to a label: the explanation on demand, as tooltip and accessible name.
// Explanations do not sit as sentences under every control (docs/ui-design.md).
import { h, svgIcon } from "./dom.js";

/** @param {string} text */
export function tip(text) {
  return h("button", { class: "tip", title: text, ariaLabel: text, onClick: (e) => e.preventDefault() }, svgIcon("info"));
}
