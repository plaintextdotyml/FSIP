// Access states of library entries (D.2): ended entitlements, removal requests,
// paused updates, required updates. Launching is never blocked.
import { api } from "../api.js";
import { h, svgIcon } from "../shared/dom.js";
import { go } from "../shared/nav.js";
import { date } from "../shared/format.js";
import { has, t, tn } from "../shared/i18n/index.js";
import { dialog, fail, toast } from "../ui.js";
import { badge, iconButton } from "../widgets.js";

/// Reason text for an ended entitlement.
export function reasonText(l) {
  const r = l.access.reason;
  const key = r && has(`reason.${r}`) ? `reason.${r}` : r ? "reason.revoked" : "reason.missing";
  return t(key, { server: l.server_name });
}

/// Filter keys for the library (D.2).
export const FILTERS = [
  ["all", "lib.filter.all", () => true],
  ["updates", "lib.filter.updates", (l) => !!l.update || l.state === "update_required"],
  ["ended", "lib.filter.ended", (l) => l.access.state === "ended"],
  ["paused", "lib.filter.paused", (l) => l.access.state === "paused"],
];

/// Chip for the access state, or `null` if nothing is special.
export function accessChip(l) {
  const a = l.access;
  if (l.state === "update_required")
    return badge(t("lib.updateRequired"), "warn");
  switch (a.state) {
    case "ending":
      return badge(t("lib.access.ending", { date: date(a.valid_until) }), "warn");
    case "ended":
      return a.removal === "scheduled" ? badge(t("lib.access.removing"), "danger") : badge(t("lib.access.ended"), "danger");
    case "paused":
      return badge(a.pause_reason === "server_removed" || a.pause_reason === "background_off" ? t("lib.access.noUpdates") : t("lib.access.paused"), "muted");
    default:
      return null;
  }
}

/// Explanatory lines and actions below an entry.
export function accessNotes(l, refresh) {
  const a = l.access;
  const out = [];
  const note = (kind, text, ...actions) => out.push(h("div", { class: `note note-${kind}` }, svgIcon(kind === "warn" || kind === "danger" ? "warning" : "info"), h("span", null, text), actions.length ? h("span", { class: "note-actions" }, ...actions) : null));
  if (a.state === "ending")
    note("warn", t("lib.access.endingText", { date: date(a.valid_until) }));
  if (a.state === "ended") {
    if (a.removal === "scheduled")
      note("danger", t("lib.access.removingText"));
    else if (a.removal === "offered")
      note("danger", t("lib.access.removeBand", { provider: l.server_name }), iconButton("trash", t("lib.uninstall"), () => document.dispatchEvent(new CustomEvent("fsip-uninstall", { detail: l })), "btn btn-sm"));
    else
      note("muted", t("lib.access.keepText", { reason: reasonText(l) }));
  }
  if (a.state === "paused") {
    switch (a.pause_reason) {
      case "logged_out":
      case "expired":
        note("muted", t("lib.access.signInText"), iconButton("user", t("lib.signIn"), () => go({ page: "servers" }), "btn btn-sm"));
        if (a.advisory)
          note("warn", t("lib.access.advisory", { server: l.server_name }));
        break;
      case "other_account":
        note("muted", t("lib.access.otherAccount"));
        break;
      case "server_removed":
        note("muted", t("lib.access.serverRemoved"));
        break;
      case "background_off":
        note("muted", t("lib.access.backgroundOff", { server: l.server_name }), iconButton("refresh", t("lib.checkNow"), () => api.checkNow(l.server_id).then((n) => toast(n ? tn("bg.checked", n) : t("bg.upToDate"), "ok"), fail).then(refresh), "btn btn-sm"));
        break;
      default:
        break;
    }
  }
  return out;
}

/// One-time dialog for `on_revoke: "remove"` (focus on “Later”, no preselected
/// deletion of saves). Returns `true` if the user chose to uninstall.
export async function revokeDialog(l) {
  const choice = await dialog(t("lib.revoke.title", { name: l.name }), [
    h("p", null, t("lib.revoke.reason", { reason: reasonText(l) })),
    h("p", null, t("lib.revoke.text", { provider: l.server_name })),
  ], [{ label: t("lib.uninstall"), value: "uninstall", kind: "primary" }], { cancelLabel: t("lib.later"), focusCancel: true });
  await api.revokeNoticeShown(l.server_id, l.item_id).catch(() => undefined);
  return choice === "uninstall";
}

/// “Update and launch”: user job with launch afterwards.
export function updateAndLaunch(l, refresh) {
  return api.update(l.server_id, l.item_id, true)
    .then(() => toast(t("lib.queued", { name: l.name }), "info", t("lib.queued.hint")), fail)
    .then(refresh);
}

/// Menu entry “Launch without update…” with confirmation (unless hidden by policy).
export async function startOutdated(l, refresh) {
  const n = l.update_required;
  const ok = await dialog(t(n.security ? "upd.title.security" : "upd.title.required"), [
    h("p", null, t(n.security ? "upd.text.security" : "upd.text.required", { name: l.name, version: n.version })),
    n.security ? h("div", { class: "note note-warn" }, svgIcon("warning"), h("span", null, t("upd.warn"))) : null,
  ].filter(Boolean), [{ label: t("upd.outdated"), value: "yes", kind: "danger" }], { focusCancel: true, tone: n.security ? "danger" : undefined });
  if (ok)
    await api.launch(l.server_id, l.item_id, true, true).then(() => toast(t("upd.launchedOutdated", { name: l.name }), "info"), fail);
  refresh();
}
