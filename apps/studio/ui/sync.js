// Project and server in step: In sync, Local changes not published, Server is ahead
// (another device published), Diverged. "Get from server" shows what changes, keeps
// a backup of the old project state and never touches keys or builds.
import { api } from "./api.js";
import { h, svgIcon } from "./shared/dom.js";
import { t, tn } from "./shared/i18n/index.js";
import { go } from "./shared/nav.js";
import { attention, busy, button } from "./form.js";
import { dialog, fail, toast } from "./ui.js";

const TONE = { in_sync: "ok", local_changes: "info", server_ahead: "warn", diverged: "danger" };
const ICON = { in_sync: "check", local_changes: "info", server_ahead: "warning", diverged: "warning" };

/** Dialog with the preview, then "Get from server". Resolves true when done. */
export async function pullFlow() {
  let pv;
  try {
    pv = await api.pullPreview();
  }
  catch (e) {
    fail(e);
    return false;
  }
  const rows = pv.items.map((i) => h("li", null, h("strong", null, i.name), " ", h("span", { class: "mono text-xs text-muted" }, i.id), " ", t(`sync.change.${i.change}`, { version: i.version ?? "" })));
  const body = [
    h("p", null, t("sync.pullText", { v: pv.server_snapshot })),
    rows.length || pv.store_changed || pv.new_roots
      ? h("ul", { class: "sync-changes" }, ...rows, pv.store_changed ? h("li", null, t("sync.storeChanged")) : null, pv.new_roots ? h("li", null, tn("sync.newRoots", pv.new_roots)) : null)
      : h("p", { class: "text-muted" }, t("sync.nothing")),
    pv.overwritten.length ? h("p", { class: "note note-warn" }, svgIcon("warning"), h("span", null, t("sync.overwritten", { list: pv.overwritten.join(", ") }))) : null,
    pv.kept_drafts.length ? h("p", { class: "text-s" }, t("sync.keptDrafts", { list: pv.kept_drafts.join(", ") })) : null,
    h("p", { class: "text-s text-muted" }, t("sync.backupNote")),
  ];
  const ok = await dialog(t("sync.pullTitle"), body, [{ label: t("sync.pull"), value: "yes", kind: "primary", action: "pull-confirm" }]);
  if (!ok)
    return false;
  try {
    const o = await api.pullFromServer();
    toast(t("sync.pulled"), "ok", o.remote_only_releases ? tn("sync.pulledRemote", o.remote_only_releases) : t("sync.pulledHint"));
    window.dispatchEvent(new Event("studio-project"));
    return true;
  }
  catch (e) {
    fail(e);
    return false;
  }
}

/// One attention line with the state (nothing while in sync); offers "Get from
/// server" when the server is ahead.
export function syncBanner(onChange = () => undefined, onPublishPage = false) {
  const box = h("ul", { class: "attn-list sync-banner", attrs: { "aria-live": "polite" } });
  const paint = async () => {
    let s;
    try {
      s = await api.syncStatus();
    }
    catch {
      box.replaceChildren();
      return;
    }
    if (s.state === "in_sync" || (s.state === "local_changes" && onPublishPage)) {
      box.replaceChildren();
      return;
    }
    let action = null;
    if (s.state === "server_ahead" || s.state === "diverged") {
      const b = button(t("sync.pull"), "pull-from-server", () => busy(b, async () => {
        if (await pullFlow()) {
          await paint();
          onChange();
        }
      }), "sm");
      action = b;
    }
    if (s.state === "local_changes")
      action = button(t("sync.review"), "go-publish", () => go({ page: "publish" }), "sm");
    box.replaceChildren(attention(TONE[s.state], ICON[s.state], t(`sync.${s.state}`), action,
      t(`sync.${s.state}.text`, { server: s.server_snapshot, local: s.local_snapshot, n: s.pending_items }), { "data-sync": s.state }));
  };
  paint();
  return box;
}
