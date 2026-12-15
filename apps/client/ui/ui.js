// Feedback and dialogs: toasts, modal dialogs, confirmation of external links.
import { api } from "./api.js";
import { h, svgIcon } from "./shared/dom.js";
import { explain } from "./errors.js";
import { t } from "./shared/i18n/index.js";
import { dialog, toast } from "./shared/feedback.js";

export { copyText, dialog, toast } from "./shared/feedback.js";

/// Shows a core error as toast: what happened, what to do.
export function fail(e) {
  const x = explain(e);
  toast(x.title, "error", x.fix);
}

/// Opens an external address only after confirmation (core → system browser, https only).
/// The host is shown large so that a misleading link text stands out.
export async function confirmExternal(url) {
  let host = "";
  try {
    host = new URL(url).host;
  }
  catch {
    toast(t("ext.invalid"), "error");
    return;
  }
  const ok = await dialog(t("ext.title"), [
    h("p", null, t("ext.lead")),
    h("p", { class: "ext-host" }, svgIcon("external"), h("span", null, host)),
    h("code", { class: "code-line" }, url),
    h("p", { class: "text-muted text-s" }, t("ext.note")),
  ], [{ label: t("ext.open"), value: "yes", kind: "primary" }]);
  if (ok)
    await api.openExternal(url).catch(fail);
}
