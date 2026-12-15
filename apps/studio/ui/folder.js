// Folder fields: a path input with “Choose folder…” (native dialog of the system),
// a question before a missing folder is created, and “Show in Finder” for the
// project folder. Paths with ~ and relative paths are understood by the core.
import { api, errorCode } from "./api.js";
import { h, svgIcon } from "./shared/dom.js";
import { t } from "./shared/i18n/index.js";
import { button, input } from "./form.js";
import { dialog, fail } from "./ui.js";

const IS_MAC = /Mac/.test(navigator.platform);
const IS_WIN = /Win/.test(navigator.platform);

/** Label of the button that shows a folder in the file manager of this system. */
export function revealLabel() {
  return IS_MAC ? t("folder.revealMac") : IS_WIN ? t("folder.revealWin") : t("folder.reveal");
}

/** Example path of a USB stick on this system. */
export function usbPlaceholder() {
  return IS_MAC ? t("folder.usbMac") : IS_WIN ? t("folder.usbWin") : t("folder.usb");
}

/** Path input with a “Choose folder…” button next to it. */
export function folderInput(name, value = "", attrs = {}) {
  const el = input(name, value, attrs);
  const pick = button(t("folder.choose"), `${name}-choose`, async () => {
    try {
      const p = await api.pickFolder(el.value);
      if (p) {
        el.value = p;
        el.removeAttribute("aria-invalid");
        el.dispatchEvent(new Event("input", { bubbles: true }));
      }
    }
    catch (e) {
      fail(e);
    }
  }, "", "folder");
  return h("span", { class: "folder-input" }, el, pick);
}

/**
 * Runs `fn(create)` for a target folder. If the folder is missing and can be
 * created, asks first and runs again with `create = true`.
 * @returns {Promise<unknown>} result of `fn`, or `null` when the user declined
 */
export async function withFolder(fn) {
  try {
    return await fn(false);
  }
  catch (e) {
    const params = e && typeof e === "object" && e.params ? e.params : {};
    if (errorCode(e) !== "folder_not_found" || params.can_create !== "true")
      throw e;
    const body = [h("p", { class: "mono text-s" }, params.path ?? "")];
    if (params.suggestion)
      body.push(h("div", { class: "note note-warn" }, svgIcon("warning"), h("span", null, t("err.folder_not_found.suggest", params))));
    body.push(h("p", { class: "text-muted text-s" }, t("folder.createText")));
    const ok = await dialog(t("folder.createTitle"), body, [{ label: t("folder.create"), value: "yes", kind: "primary", action: "folder-create" }]);
    if (ok !== "yes")
      return null;
    return fn(true);
  }
}

/** Project folder with “Show in Finder”. */
export function projectFolder(dir) {
  return h("span", { class: "folder-line" },
    h("span", { class: "mono text-s ellipsis", title: dir }, dir),
    button(revealLabel(), "project-reveal", () => api.projectReveal().catch(fail), "quiet sm", "folder"));
}
