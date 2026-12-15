// Colour picker as a radio group (arrow keys move, Space/Enter selects) plus an
// input for custom #rrggbb values. No system dialogs, only checked values.
import { h, svgIcon } from "./dom.js";
import { t } from "./i18n/index.js";

/** Colours to choose from (strong, readable with white or black text). Names are text keys. */
export const SWATCHES = [
  ["#1f6fd6", "color.sky"],
  ["#0b938f", "color.teal"],
  ["#22964a", "color.clover"],
  ["#8fbf1a", "color.lime"],
  ["#d99a00", "color.mustard"],
  ["#e05a1c", "color.tangerine"],
  ["#d12f6a", "color.raspberry"],
  ["#843ce6", "color.grape"],
  ["#4f5fe8", "color.indigo"],
  ["#5c6370", "color.slate"],
];

const HEX6 = /^#[0-9a-f]{6}$/i;

/**
 * @param {{ value: string | null, suggested: string | null, auto: string, label: string,
 *   onChange: (color: string | null) => void }} o  `value` null = no custom colour.
 */
export function swatchPicker(o) {
  const options = [];
  const group = h("div", { class: "swatches", role: "radiogroup", ariaLabel: o.label });
  const current = o.value?.toLowerCase() ?? null;
  const add = (color, name, value) => {
    const on = value === current;
    const b = h("button", {
      class: `swatch${on ? " swatch-on" : ""}${value === null ? " swatch-auto" : ""}`,
      role: "radio",
      title: name,
      ariaLabel: name,
      attrs: { "aria-checked": String(on), tabindex: on ? "0" : "-1" },
      onClick: () => o.onChange(value),
    }, on ? svgIcon("check") : null);
    if (HEX6.test(color))
      b.style.setProperty("--sw", color);
    options.push(b);
    group.appendChild(b);
  };
  add(o.suggested ?? o.auto, o.suggested ? t("color.server", { hex: o.suggested }) : t("color.auto"), null);
  for (const [c, n] of SWATCHES)
    add(c, t("color.named", { name: t(n), hex: c }), c);
  if (current && !SWATCHES.some(([c]) => c === current))
    add(current, t("color.custom", { hex: current }), current);
  if (!options.some((b) => b.getAttribute("tabindex") === "0"))
    options[0]?.setAttribute("tabindex", "0");
  group.addEventListener("keydown", (e) => {
    const i = options.indexOf(/** @type {HTMLButtonElement} */ (document.activeElement));
    const d = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    if (!d || i < 0)
      return;
    e.preventDefault();
    const next = options[(i + d + options.length) % options.length];
    next.focus();
  });
  const input = h("input", { class: "input input-hex", type: "text", placeholder: "#rrggbb", value: current ?? "", ariaLabel: t("color.input"), attrs: { maxlength: "7", spellcheck: "false" } });
  const apply = () => {
    const v = input.value.trim();
    if (!v) {
      o.onChange(null);
      return;
    }
    if (!HEX6.test(v)) {
      input.setAttribute("aria-invalid", "true");
      input.focus();
      return;
    }
    o.onChange(v.toLowerCase());
  };
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter")
      apply();
  });
  input.addEventListener("input", () => input.removeAttribute("aria-invalid"));
  return h("div", { class: "picker" }, group, h("div", { class: "picker-custom" }, input, h("button", { class: "btn btn-sm", onClick: apply }, t("color.apply"))));
}
