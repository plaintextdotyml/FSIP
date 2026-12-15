// Shared building blocks: badges, item tiles, empty/error/loading
// states, icon buttons, catalog source line, server identity plate, the
// not-connected and locked pages.
import { api, errorDetail } from "./api.js";
import { h, setAccent, svgIcon } from "./shared/dom.js";
import { explain } from "./errors.js";
import { relative } from "./shared/format.js";
import { t } from "./shared/i18n/index.js";
import { fail, toast } from "./ui.js";

/// Status label. `kind`: ok, warn, danger, info, muted, plain.
export { badge, itemTile } from "./shared/tiles.js";

/// Empty state: icon, heading, one line, optional action.
export function empty(title, text, action = null, icon = "box") {
  return h("div", { class: "state state-empty" },
    h("span", { class: "state-icon" }, svgIcon(icon)),
    h("h2", { class: "state-title" }, title),
    text ? h("p", { class: "state-text" }, text) : null,
    action ? h("div", { class: "state-actions" }, action) : null);
}

export function spinner(label = t("common.loading")) {
  return h("div", { class: "loading", role: "status" }, h("span", { class: "spinner", attrs: { "aria-hidden": "true" } }), h("span", null, label));
}

/// Technical details as a disclosure (English message of the core).
export function details(text) {
  return text ? h("details", { class: "details" }, h("summary", null, t("common.details")), h("code", { class: "code-line" }, text)) : null;
}

/// Error state for a page part: what happened, what to do, Try again, details.
/// `e` is a core error or a text.
export function errorState(e, retry, context = "") {
  const x = typeof e === "string" ? { title: e, fix: "", detail: "" } : explain(e);
  return h("div", { class: "state state-error", role: "alert" },
    h("span", { class: "state-icon" }, svgIcon("warning")),
    h("h2", { class: "state-title" }, context || x.title),
    h("p", { class: "state-text" }, context ? x.title : x.fix),
    context && x.fix ? h("p", { class: "state-text" }, x.fix) : null,
    retry ? h("div", { class: "state-actions" }, h("button", { class: "btn", onClick: retry }, svgIcon("refresh"), t("common.tryAgain"))) : null,
    details(x.detail));
}

/// Button with icon. With `iconOnly` the label becomes tooltip and ARIA label.
export function iconButton(ico, label, onClick, cls = "btn", iconOnly = false) {
  return h("button", { class: `${cls}${iconOnly ? " btn-icon" : ""}`, title: iconOnly ? label : undefined, ariaLabel: iconOnly ? label : undefined, onClick }, svgIcon(ico), iconOnly ? null : h("span", null, label));
}

/// Settings group: heading on the left, controls on the right.
export function settingsGroup(title, id, ...body) {
  return h("section", { class: "settings-group", attrs: { id } }, h("h2", { class: "settings-group-title" }, title), h("div", { class: "settings-group-body" }, ...body));
}

/// Short Server ID for comparison: first and last groups of four.
export function shortId(id) {
  const g = String(id).replace(/^sha256:/, "").match(/.{1,4}/g) ?? [];
  return g.length > 6 ? `${g.slice(0, 2).join(" ")} … ${g.slice(-2).join(" ")}` : g.join(" ");
}

/// Name a server is shown by: the host while the ID is unverified or changed (B1).
export function serverLabel(s) {
  return s.badge === "unconfirmed" || s.badge === "alarm" ? s.host : s.name;
}

const ID_STATE = {
  managed: ["id.managed", "shield"],
  confirmed: ["id.verified", "check"],
  unconfirmed: ["id.unverified", "info"],
  alarm: ["id.changed", "warning"],
  key_check: ["id.keyCheck", "warning"],
  transport_not_allowed: ["id.transport", "warning"],
};

/**
 * Identity plate of a server: accent edge, host, short Server ID, verification.
 * Unverified IDs sit in a dashed frame, changed IDs in a danger frame.
 * @param {import("./shared/types").ServerSummary} s
 */
export function identity(s) {
  const state = s.alarm ? "alarm" : s.transport ? "transport_not_allowed" : s.key_check ? "key_check" : s.badge;
  const [key, ico] = ID_STATE[state] ?? ID_STATE.unconfirmed;
  const el = h("div", { class: `ident ident-${state}`, role: "group", ariaLabel: t("id.aria", { host: s.host, state: t(key) }) },
    h("span", { class: "ident-mark", attrs: { "aria-hidden": "true" } }),
    h("span", { class: "ident-host ellipsis", title: s.origin }, s.host),
    h("span", { class: "ident-id", title: t("id.full", { id: s.id }) }, shortId(s.id)),
    h("span", { class: "ident-state" }, svgIcon(ico), t(key)));
  setAccent(el, s.accent);
  return el;
}

/// Origin of shown data: a refresh button whose tooltip says when the signed catalog
/// was synced; offline adds a short state.
export function sourceHint(serverId, source, reload) {
  const when = source.synced_at ? relative(source.synced_at) : t("src.never");
  const text = source.offline ? t("src.offline", { when }) : t("src.synced", { when });
  const btn = iconButton("refresh", t("src.refreshTip", { state: text }), async () => {
    btn.disabled = true;
    btn.classList.add("is-busy");
    try {
      const r = await api.serverSync(serverId);
      toast(r.method === "unchanged" ? t("src.unchanged") : t("src.updated", { version: r.snapshot_version }), "ok");
    }
    catch (e) {
      fail(e);
    }
    reload();
  }, "btn btn-quiet btn-sm", true);
  btn.dataset.action = "refresh";
  return h("div", { class: `source${source.offline ? " source-offline" : ""}` },
    source.offline ? svgIcon("cloud-off") : null,
    source.offline ? h("span", { class: "source-text" }, t("src.offlineShort")) : null,
    btn);
}

/// Security state as a quiet symbol; the sentence is the tooltip.
export function trustMark(text, kind = "ok", onClick = null) {
  const icon = kind === "ok" ? "shield" : "warning";
  if (onClick)
    return h("button", { class: `trust trust-${kind}`, title: text, ariaLabel: text, onClick, attrs: { "data-action": "verify-server-id" } }, svgIcon(icon), h("span", null, t("id.unverified")));
  return h("span", { class: `trust trust-${kind}`, title: text, role: "img", ariaLabel: text }, svgIcon(icon));
}

/**
 * “Not connected”: the store is only shown while connected (client decision).
 * Shows the server, the reason, the last connection, Reconnect and the way to the
 * library. No cached store content.
 * @param {{ server: import("./shared/types").ServerSummary | null | undefined, error: unknown, onRetry: () => unknown, onLibrary: () => unknown }} o
 */
export function offlineState(o) {
  const d = errorDetail(o.error);
  const x = explain(o.error);
  const reason = d && d.kind === "not_connected" ? t(`conn.${d.reason}`) : x.title;
  // Refused by the transport rules: reconnecting does not help, the entry must change.
  const refused = d && d.kind === "not_connected" && (d.reason === "transport_not_allowed" || d.reason === "host_not_allowed");
  const s = o.server;
  const retry = iconButton("refresh", t("off.reconnect"), async () => {
    retry.disabled = true;
    retry.classList.add("is-busy");
    retry.lastChild.textContent = t("off.connecting");
    try {
      await o.onRetry();
    }
    finally {
      if (document.contains(retry)) {
        retry.disabled = false;
        retry.classList.remove("is-busy");
        retry.lastChild.textContent = t("off.reconnect");
      }
    }
  }, "btn btn-primary");
  return h("section", { class: "blocker", role: "alert", ariaLabel: t("off.title") },
    h("div", { class: "blocker-head" }, h("span", { class: "state-icon" }, svgIcon("cloud-off")), h("h1", null, t("off.title"))),
    s ? identity(s) : null,
    h("p", { class: "blocker-lead" }, reason),
    h("p", null, refused ? t("off.fixTransport") : t("off.fix")),
    h("p", { class: "text-muted text-s" }, s?.last_connected ? t("off.last", { when: relative(s.last_connected) }) : t("off.never")),
    h("div", { class: "actions" }, refused && o.onServers ? iconButton("servers", t("alarm.servers"), o.onServers, "btn btn-primary") : retry, iconButton("library", t("off.library"), o.onLibrary, "btn")),
    details(d && d.kind === "not_connected" ? d.detail : x.detail));
}

/**
 * Locked: Server ID or keys changed without a valid transition. Store and
 * downloads are blocked; the steps say what to do.
 * @param {{ server: import("./shared/types").ServerSummary | null | undefined, onServers: () => unknown }} o
 */
export function alarmState(o) {
  const s = o.server;
  return h("section", { class: "blocker blocker-danger", role: "alert", ariaLabel: t("alarm.title") },
    h("div", { class: "blocker-head" }, h("span", { class: "state-icon" }, svgIcon("warning")), h("h1", null, t("alarm.title"))),
    s ? identity(s) : null,
    h("p", { class: "blocker-lead" }, t("alarm.lead")),
    h("ol", { class: "steps" },
      h("li", null, t("alarm.step1")),
      h("li", null, t("alarm.step2")),
      h("li", null, t("alarm.step3"))),
    h("div", { class: "actions" }, iconButton("servers", t("alarm.servers"), o.onServers, "btn btn-primary")),
    h("p", { class: "text-muted text-s" }, t("alarm.library")),
    details(s?.alarm ?? ""));
}
