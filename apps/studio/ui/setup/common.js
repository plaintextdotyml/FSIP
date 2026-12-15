// Small parts of the setup wizard: segmented choice, notes, issue list.
import { h, svgIcon } from "../shared/dom.js";
import { has, t } from "../shared/i18n/index.js";

/// Radio group as segmented control; the value is kept in a hidden input `name`.
export function segmented(name, options, value, onChange = () => undefined, label = "") {
  const hidden = h("input", { type: "hidden", name, value });
  const buttons = options.map(([v, text]) => h("button", {
    class: "segment",
    role: "radio",
    attrs: { "aria-checked": String(v === value), "data-action": `${name}-${v}` },
    onClick: () => pick(v),
  }, text));
  function pick(v) {
    hidden.value = v;
    buttons.forEach((b, i) => b.setAttribute("aria-checked", String(options[i][0] === v)));
    onChange(v);
  }
  return h("div", { class: "segmented", role: "radiogroup", ariaLabel: label }, ...buttons, hidden);
}

/** Note with icon: kind is ok, info, warn or danger. */
export function note(kind, text, ...extra) {
  const icon = kind === "ok" ? "check" : kind === "info" ? "info" : "warning";
  return h("div", { class: `note note-${kind}` }, svgIcon(icon), h("div", { class: "note-text" }, h("span", null, text), ...extra));
}

/** Findings of the survey: what is, what to do. */
export function issueList(issues) {
  if (!issues?.length)
    return null;
  return h("ul", { class: "issues" }, ...issues.map((i) => {
    const kind = i.severity === "blocker" ? "danger" : i.severity === "warning" ? "warn" : "info";
    const key = `setup.issue.${i.code}`;
    return h("li", { class: `issue issue-${kind}` },
      svgIcon(kind === "info" ? "info" : "warning"),
      h("div", null,
        h("strong", null, has(key) ? t(key, i.params) : i.code),
        has(`${key}.fix`) ? h("p", { class: "text-muted text-s" }, t(`${key}.fix`, i.params)) : null));
  }));
}

/** Labelled facts as a definition list. */
export function facts(rows) {
  return h("dl", { class: "kv" }, ...rows.filter(Boolean).flatMap(([k, v, cls]) => [h("dt", null, k), h("dd", { class: cls ?? "" }, v)]));
}
