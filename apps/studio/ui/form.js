// Form building blocks: labelled fields, inputs, lists, switches, segmented
// choices and drop zones that accept files from the desktop (Tauri drag and drop)
// or a typed path.
import { api } from "./api.js";
import { h, svgIcon } from "./shared/dom.js";
import { t } from "./shared/i18n/index.js";
import { tip } from "./shared/tip.js";

/**
 * Labelled field. A `hint` becomes an (i) next to the label (tooltip and accessible
 * name); only a required format (`format: true`) stays visible below the control.
 */
export function field(label, control, hint = "", wide = false, format = false) {
  return h("label", { class: `field${wide ? " field-wide" : ""}` },
    h("span", { class: "field-label" }, label, hint && !format ? tip(hint) : null), control,
    hint && format ? h("span", { class: "field-hint" }, hint) : null);
}

/**
 * One line that needs attention: symbol, a short sentence, one action. The longer
 * explanation, if any, is the tooltip of the (i).
 * @param {"ok" | "info" | "warn" | "danger"} tone
 */
export function attention(tone, icon, text, action = null, more = "", attrs = {}) {
  return h("li", { class: `attn attn-${tone}`, attrs },
    svgIcon(icon),
    h("span", { class: "attn-text" }, text, more ? tip(more) : null),
    action);
}

export function input(name, value = "", attrs = {}) {
  return h("input", { class: "input", name, value: value ?? "", ...attrs });
}

export function textarea(name, value = "", rows = 6, attrs = {}) {
  const el = h("textarea", { class: "input textarea", name, ...attrs });
  el.rows = rows;
  el.value = value ?? "";
  return el;
}

/** Select from `[value, label]` pairs. */
export function select(name, options, value) {
  const el = h("select", { class: "input select", name }, ...options.map(([v, l]) => h("option", { value: v }, l)));
  el.value = value ?? options[0]?.[0] ?? "";
  return el;
}

/** Checkbox with label; an optional hint becomes an (i) after the label. */
export function check(name, label, checked, hint = "") {
  return h("label", { class: "check" },
    h("input", { type: "checkbox", name, checked: !!checked }),
    h("span", { class: "check-box", attrs: { "aria-hidden": "true" } }, svgIcon("check")),
    h("span", { class: "check-label" }, label, hint ? " " : null, hint ? tip(hint) : null));
}

/** Comma-separated list as text. */
export function listInput(name, values, attrs = {}) {
  return input(name, (values ?? []).join(", "), attrs);
}

export function listValue(s) {
  return String(s ?? "").split(",").map((x) => x.trim()).filter(Boolean);
}

/** Values of all named controls below `root`. */
export function read(root) {
  const out = {};
  root.querySelectorAll("[name]").forEach((el) => {
    if (el instanceof HTMLInputElement && el.type === "checkbox")
      out[el.name] = el.checked;
    else if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement)
      out[el.name] = el.value;
  });
  return out;
}

/** Button with an action name (used by keyboard users and the demo driver). Primary
 *  buttons carry no icon: the label is the action. */
export function button(label, action, onClick, kind = "", icon = "") {
  const cls = kind.split(" ").filter(Boolean).map((k) => ` btn-${k}`).join("");
  return h("button", { class: `btn${cls}`, type: "button", onClick, attrs: { "data-action": action } }, icon && !kind.includes("primary") ? svgIcon(icon) : null, label);
}

/** Runs `fn` with the button busy (disabled, spinning icon). */
export async function busy(btn, fn) {
  btn.disabled = true;
  btn.classList.add("is-busy");
  try {
    return await fn();
  }
  finally {
    btn.disabled = false;
    btn.classList.remove("is-busy");
  }
}

const zones = new Set();
let wired = false;

function zoneAt(pos) {
  const dpr = window.devicePixelRatio || 1;
  const el = pos ? document.elementFromPoint(pos.x / dpr, pos.y / dpr) : null;
  const live = [];
  for (const z of zones) {
    if (!document.contains(z.el)) {
      zones.delete(z);
      continue;
    }
    live.push(z);
  }
  // The innermost zone under the pointer wins (a row inside the release matrix).
  const hits = el ? live.filter((z) => z.el.contains(el)) : [];
  const inner = hits.find((z) => !hits.some((o) => o !== z && z.el.contains(o.el)));
  if (inner)
    return inner;
  const outer = live.filter((z) => !live.some((o) => o !== z && o.el.contains(z.el)));
  return outer.length === 1 ? outer[0] : null;
}

/** Demo driver only: drops `paths` on the innermost drop target containing `el`. */
export function demoDrop(el, paths) {
  const hits = [...zones].filter((z) => document.contains(z.el) && z.el.contains(el));
  const inner = hits.find((z) => !hits.some((o) => o !== z && z.el.contains(o.el)));
  inner?.onPaths(paths);
}

/** Registers any element as a target for files dropped from Finder or Explorer. */
export function dropTarget(el, onPaths) {
  wire();
  zones.add({ el, onPaths });
  return el;
}

function wire() {
  if (wired)
    return;
  wired = true;
  const webview = window.__TAURI__?.webview?.getCurrentWebview?.();
  webview?.onDragDropEvent((ev) => {
    const p = ev.payload;
    zones.forEach((z) => z.el.classList.remove("is-over"));
    document.querySelectorAll(".is-over").forEach((el) => el.classList.remove("is-over"));
    if (p.type === "over" || p.type === "enter")
      zoneAt(p.position)?.el.classList.add("is-over");
    if (p.type === "drop" && p.paths?.length)
      zoneAt(p.position)?.onPaths(p.paths);
  });
}

/// Drop zone: drag files or folders from Finder or Explorer, or pick them with the
/// system dialog. Typing a path is only offered under “Advanced”.
export function dropZone(title, hint, onPaths, action, opts = {}) {
  const files = opts.files ?? true;
  const folders = opts.folders ?? false;
  const pick = (folder) => async () => {
    try {
      const paths = await api.pickPaths(folder);
      if (paths.length)
        onPaths(files && !opts.multiple ? paths.slice(0, 1) : paths);
    }
    catch {
      // dialog closed
    }
  };
  const path = h("input", { class: "input", name: `${action}-path`, placeholder: t("drop.pathPlaceholder"), ariaLabel: t("drop.pathLabel") });
  path.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && path.value.trim()) {
      e.preventDefault();
      onPaths([path.value.trim()]);
    }
  });
  const el = h("div", { class: "drop-zone" },
    svgIcon("drop", "ico ico-l"),
    h("div", { class: "drop-text" }, h("strong", null, title), h("span", { class: "text-muted text-s" }, hint)),
    h("div", { class: "drop-buttons" },
      files ? button(t("drop.chooseFile"), `${action}-file`, pick(false), "sm", "box") : null,
      folders ? button(t("drop.chooseFolder"), `${action}-folder`, pick(true), "sm", "folder") : null),
    h("details", { class: "drop-advanced" }, h("summary", { class: "text-xs text-muted" }, t("drop.advanced")),
      h("div", { class: "drop-path" }, path, button(t("drop.use"), action, () => path.value.trim() && onPaths([path.value.trim()]), "sm"))));
  return dropTarget(el, onPaths);
}

/** Heading of a tab panel with its explanation behind an (i). */
export function tabIntro(title, text) {
  return h("h2", { class: "section-title tab-intro" }, title, tip(text));
}

/** Section with a heading and a rule. */
export function section(title, ...children) {
  return h("section", { class: "section" }, h("h2", { class: "section-title" }, title), ...children);
}

/** Page header: title, an optional state line, actions on the right. */
export function pageHead(title, sub, ...actions) {
  return h("header", { class: "page-head" },
    h("div", { class: "page-title" }, h("h1", null, title), sub ? h("p", { class: "page-sub" }, sub) : null),
    actions.length ? h("div", { class: "page-actions" }, ...actions) : null);
}

/** Tabs (underline); `current` is the active id. */
export function tabs(list, current, onPick) {
  return h("div", { class: "tabs", role: "tablist" }, ...list.map(([id, label]) =>
    h("button", { class: `tab${id === current ? " active" : ""}`, role: "tab", attrs: { "aria-selected": String(id === current), "data-action": `tab-${id}` }, onClick: () => onPick(id) }, label)));
}
