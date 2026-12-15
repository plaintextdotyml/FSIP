// Feedback for the Studio: toasts and dialogs (shared) plus core errors.
import { explain } from "./errors.js";
import { toast } from "./shared/feedback.js";

export { copyText, dialog, toast } from "./shared/feedback.js";

/// Shows a core error (what happened, what to do) and marks the field it names.
export function fail(e, form = null) {
  const x = explain(e);
  toast(x.title, "error", x.fix);
  if (form && x.field) {
    const el = form.querySelector(`[name="${CSS.escape(x.field)}"]`);
    if (el) {
      el.setAttribute("aria-invalid", "true");
      el.focus();
      el.addEventListener("input", () => el.removeAttribute("aria-invalid"), { once: true });
    }
  }
}
