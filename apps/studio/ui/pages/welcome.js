// Start without an open project: create a new store or open an existing one
// (also projects made with `fsip init`).
import { api, errorCode } from "../api.js";
import { h, svgIcon } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { busy, button, check, field, input, read } from "../form.js";
import { folderInput } from "../folder.js";
import { fail } from "../ui.js";

/** Parameter of a core error, or "". */
function param(e, k) {
  return e && typeof e === "object" && e.params && k in e.params ? String(e.params[k]) : "";
}

/// Opens a store and goes to the overview; returns false when it stays locked.
async function openStore(app, dir, pass, remember) {
  app.project = await api.projectOpen(dir, pass, remember);
  app.openHint = null;
  location.hash = "";
  window.dispatchEvent(new Event("studio-project"));
  go({ page: "overview" });
}

/** Note when this computer has no system keychain. */
function keychainNote(s) {
  if (s.keyring)
    return null;
  return h("p", { class: "note note-info", attrs: { "data-note": "no-keychain" } }, svgIcon("info"), h("span", null, t(s.keyring_backend ? "welcome.keychainUnavailable" : "welcome.keychainMissing")));
}

export function welcomePage(root, app) {
  const s = app.state ?? { recent: [], recent_stores: [], keyring: false };
  const hint = h("div", { class: "open-hint" });
  const showHint = (key) => {
    hint.replaceChildren(key ? h("p", { class: "note note-warn", attrs: { role: "status" } }, svgIcon("warning"), h("span", null, t(key))) : "");
  };
  const open = h("form", { class: "card-panel", onSubmit: (e) => e.preventDefault() },
    h("h2", null, t("welcome.open")),
    h("p", { class: "text-muted" }, t("welcome.openText")),
    hint,
    field(t("welcome.folder"), folderInput("open-dir", app.openHint?.dir ?? s.recent?.[0] ?? "", { placeholder: t("welcome.folderPlaceholder") })),
    field(t("welcome.passphrase"), input("open-pass", "", { type: "password", autocomplete: "current-password" })),
    s.keyring ? check("open-remember", t("welcome.remember"), true, t("welcome.rememberHint")) : null,
    keychainNote(s));
  if (app.openHint?.wrong)
    showHint("welcome.savedWrong");
  const openBtn = button(t("welcome.openAction"), "open-project", async () => {
    const v = read(open);
    await busy(openBtn, async () => {
      try {
        await openStore(app, v["open-dir"], v["open-pass"] || null, !!v["open-remember"]);
      }
      catch (e) {
        if (errorCode(e) === "locked") {
          showHint(param(e, "stored") === "wrong" ? "welcome.savedWrong" : "");
          open.querySelector("[name=open-pass]")?.focus();
        }
        fail(e, open);
      }
    });
  }, "primary", "folder");
  open.appendChild(h("div", { class: "form-actions" }, openBtn));
  const fill = (dir, key) => {
    const el = open.querySelector("[name=open-dir]");
    if (el instanceof HTMLInputElement)
      el.value = dir;
    showHint(key);
    open.querySelector("[name=open-pass]")?.focus();
  };
  const stores = s.recent_stores ?? (s.recent ?? []).map((dir) => ({ dir, name: "", saved: false, exists: true }));
  const recent = stores.length
    ? h("div", { class: "recent" }, h("h3", null, t("welcome.recent")),
      h("ul", { class: "recent-list" }, ...stores.map((r) => {
        const btn = h("button", { class: "recent-item", type: "button", disabled: !r.exists, attrs: { "data-action": "open-recent" }, title: r.dir, onClick: async () => {
          if (!r.saved) {
            fill(r.dir, "");
            return;
          }
          await busy(btn, async () => {
            try {
              await openStore(app, r.dir, null, false);
            }
            catch (e) {
              if (errorCode(e) === "locked")
                fill(r.dir, param(e, "stored") === "wrong" ? "welcome.savedWrong" : "");
              else
                fail(e);
            }
          });
        } },
        svgIcon(r.saved ? "key" : "folder"),
        h("span", { class: "recent-text" },
          h("span", { class: "recent-name" }, r.name || r.dir.split(/[\\/]/).pop() || r.dir),
          h("span", { class: "recent-dir mono text-xs" }, r.dir)),
        h("span", { class: "text-xs text-muted" }, !r.exists ? t("welcome.recentMissing") : r.saved ? t("welcome.recentSaved") : t("welcome.recentAsk")));
        return h("li", null, btn);
      })))
    : null;
  root.append(
    h("div", { class: "welcome" },
      h("div", { class: "welcome-head" },
        h("span", { class: "brand-mark brand-mark-studio brand-mark-l", attrs: { "aria-hidden": "true" } }),
        h("div", null, h("h1", null, t("welcome.title")), h("p", { class: "page-sub" }, t("welcome.sub")))),
      h("div", { class: "welcome-grid" },
        h("div", { class: "card-panel card-panel-accent" },
          h("h2", null, t("welcome.create")),
          h("p", { class: "text-muted" }, t("welcome.createText")),
          h("ul", { class: "steps-list" },
            h("li", null, svgIcon("store"), t("welcome.step1")),
            h("li", null, svgIcon("seal"), t("welcome.step2")),
            h("li", null, svgIcon("key"), t("welcome.step3")),
            h("li", null, svgIcon("servers"), t("welcome.step4"))),
          h("div", { class: "form-actions" }, button(t("welcome.createAction"), "create-store", () => go({ page: "create", step: 0 }), "primary", "plus"))),
        open),
      recent,
      null));
}
