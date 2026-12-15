// Feedback shared by the FSIP apps: toasts, modal dialogs (focus trapped, Esc
// cancels), copying to the clipboard.
import { h, svgIcon } from "./dom.js";
import { t } from "./i18n/index.js";

const ICONS = { error: "warning", ok: "check", info: "info" };
let toastHost = null;

/// Short message at the bottom right. `hint` is an optional second line (what to do).
export function toast(text, kind = "info", hint = "") {
  if (!toastHost) {
    toastHost = h("div", { class: "toasts", role: "status", attrs: { "aria-live": "polite" } });
    document.body.appendChild(toastHost);
  }
  const el = h("div", { class: `toast toast-${kind}` }, svgIcon(ICONS[kind] ?? "info"),
    h("div", { class: "toast-text" }, h("span", null, text), hint ? h("span", { class: "toast-hint" }, hint) : null));
  toastHost.appendChild(el);
  setTimeout(() => el.remove(), kind === "error" ? 8000 : 4000);
}

const FOCUSABLE = "button:not([disabled]), input:not([disabled]), select:not([disabled]), [tabindex='0']";

/// Modal dialog with buttons; resolves with the value of the chosen button (or
/// `null`). Focus stays inside (Tab), Esc cancels, focus returns to the opener.
/// `opts.tone`: "danger" marks the dialog edge.
export function dialog(title, body, buttons, opts = {}) {
  const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  return new Promise((resolve) => {
    const close = (v) => {
      overlay.remove();
      if (before && document.contains(before))
        before.focus();
      resolve(v);
    };
    const titleId = `dlg-${Math.random().toString(36).slice(2)}`;
    const box = h("div", { class: `dialog${opts.tone ? " dialog-" + opts.tone : ""}${opts.cls ? " " + opts.cls : ""}`, role: opts.tone === "danger" ? "alertdialog" : "dialog", attrs: { "aria-modal": "true", "aria-labelledby": titleId } },
      h("div", { class: "dialog-head" },
        h("h2", { attrs: { id: titleId } }, title),
        h("button", { class: "btn btn-quiet btn-icon btn-sm", ariaLabel: t("common.close"), title: t("common.closeEsc"), onClick: () => close(null) }, svgIcon("close"))),
      h("div", { class: "dialog-body" }, ...body),
      h("div", { class: "dialog-actions" },
        opts.noCancel ? null : h("button", { class: "btn btn-cancel", onClick: () => close(null) }, opts.cancelLabel ?? t("common.cancel")),
        ...buttons.map((b) => h("button", { class: `btn${b.kind ? " btn-" + b.kind : ""}`, attrs: { "data-action": b.action ?? null }, onClick: () => close(b.value) }, b.label))));
    const overlay = h("div", {
      class: "overlay",
      onKeydown: (e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          close(null);
        }
        if (e.key === "Tab") {
          const f = [...box.querySelectorAll(FOCUSABLE)];
          if (!f.length)
            return;
          const first = f[0];
          const last = f[f.length - 1];
          if (e.shiftKey && document.activeElement === first) {
            e.preventDefault();
            last.focus();
          }
          else if (!e.shiftKey && document.activeElement === last) {
            e.preventDefault();
            first.focus();
          }
        }
      },
    }, box);
    document.body.appendChild(overlay);
    const first = (opts.focusCancel ? box.querySelector(".btn-cancel") : null) ?? box.querySelector(".dialog-body button, .dialog-body input") ?? box.querySelector(".dialog-actions .btn-primary, .dialog-actions .btn-danger") ?? box.querySelector(".dialog-actions .btn");
    first?.focus();
    opts.onOpen?.(close);
  });
}

/// Copies text; without the Clipboard API through a selection in the document.
export async function copyText(text) {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      toast(t("copy.done"), "ok");
      return;
    }
  }
  catch {
    // fallback below
  }
  const area = h("textarea", { class: "copy-buffer", attrs: { "aria-hidden": "true", tabindex: "-1" } });
  area.value = text;
  document.body.appendChild(area);
  area.select();
  const ok = document.execCommand("copy");
  area.remove();
  if (ok)
    toast(t("copy.done"), "ok");
  else
    toast(t("copy.failed"), "error", t("copy.failed.fix"));
}
