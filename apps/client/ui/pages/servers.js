// Servers: add (first contact leaves the Server ID unverified), status, account,
// background checks and colour per server.
import { accountCard, backgroundCard } from "./account.js";
import { api, errorCode, errorDetail } from "../api.js";
import { tile } from "../shared/art.js";
import { clear, h, setAccent, svgIcon } from "../shared/dom.js";
import { date, relative } from "../shared/format.js";
import { t } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { justClosedBy, openMenu } from "../shared/menu.js";
import { copyText, dialog, fail, toast } from "../ui.js";
import { empty, errorState, iconButton, identity, serverLabel, shortId, spinner } from "../widgets.js";

/** Connection as a dot with text; tooltip with the last successful connection. */
function statusBadge(s) {
  const [key, kind] = s.connection === "alarm" ? ["srv.status.alarm", "danger"]
    : s.transport ? ["srv.status.transport", "warn"]
      : s.key_check ? ["srv.status.keyCheck", "danger"]
      : s.connection === "unreachable" ? ["srv.status.unreachable", "warn"]
        : s.connection === "unknown" ? ["srv.status.unknown", "muted"]
          : s.status === "maintenance" ? ["srv.status.maintenance", "warn"]
            : s.status === "degraded" ? ["srv.status.degraded", "warn"]
              : ["srv.status.connected", "ok"];
  return h("span", { class: `status status-${kind}`, title: s.last_connected ? t("conn.last", { when: relative(s.last_connected) }) : t("conn.never") }, h("span", { class: "status-dot", attrs: { "aria-hidden": "true" } }), t(key));
}

/** Full Server ID in groups of four (for comparing by eye). */
function fingerprint(id) {
  const hex = id.replace(/^sha256:/, "");
  return (hex.match(/.{1,4}/g) ?? []).join(" ");
}

/** Server ID: short form large, the full ID below (selectable and copyable). */
function idBlock(label, id, kind) {
  return h("div", { class: `id-block id-${kind}` },
    h("div", { class: "id-head" }, h("span", { class: "id-label" }, label), iconButton("copy", t("common.copy"), () => copyText(id), "btn btn-quiet btn-sm")),
    h("div", { class: "id-short" }, shortId(id)),
    h("code", { class: "id-full", attrs: { tabindex: "0" }, title: t("id.fullLabel") }, id));
}

/**
 * Question after `identity_changed`: a server with another ID was added under this
 * address before. Not an alarm – the user compares the new ID with the operator.
 * @returns {Promise<boolean>} “Add as new server” chosen
 */
async function identityChanged(d) {
  let host = d.origin;
  try {
    host = new URL(d.origin).host;
  }
  catch {
    // keep the address as delivered
  }
  const ok = await dialog(t("idc.title"), [
    h("p", { class: "ext-host" }, svgIcon("servers"), h("span", null, host)),
    h("p", null, t("idc.text")),
    h("div", { class: "id-compare" }, idBlock(t("idc.before"), d.previous, "old"), idBlock(t("idc.now"), d.presented, "new")),
    h("p", { class: "text-muted text-s" }, t("idc.note")),
  ], [{ label: t("idc.add"), value: "yes", kind: "primary" }], { focusCancel: true });
  return ok === "yes";
}

/** Remove with “Forget Server ID” (off by default). */
async function removeFlow(s, refresh) {
  const forget = h("input", { type: "checkbox", attrs: { id: `forget-${s.id.slice(7, 19)}` } });
  const ok = await dialog(t("rm.title", { host: s.host }), [
    h("p", null, t("rm.text")),
    h("label", { class: "check" }, forget, h("span", { class: "check-box", attrs: { "aria-hidden": "true" } }, svgIcon("check")),
      h("span", null,
        h("span", { class: "check-label" }, t("rm.forget")),
        h("span", { class: "check-hint" }, t("rm.forgetHint")))),
  ], [{ label: t("rm.confirm"), value: "yes", kind: "danger" }], { focusCancel: true });
  if (!ok)
    return;
  const f = forget.checked;
  await api.serverRemove(s.id, f).then(() => {
    toast(f ? t("rm.doneForget", { host: s.host }) : t("rm.done", { host: s.host }), "ok");
    refresh();
    document.dispatchEvent(new Event("fsip-servers"));
  }, fail);
}

export async function confirmId(s, refresh) {
  const ok = await dialog(t("vid.title"), [
    h("p", null, t("vid.text")),
    h("code", { class: "fingerprint" }, fingerprint(s.id)),
    h("p", { class: "text-muted text-s" }, s.origin),
  ], [{ label: t("vid.confirm"), value: "yes", kind: "primary" }]);
  if (ok) {
    await api.serverConfirm(s.id).then(() => toast(t("vid.done", { host: s.host }), "ok"), fail);
    refresh();
    document.dispatchEvent(new Event("fsip-servers"));
  }
}

function notesFor(s) {
  const notes = [];
  const note = (kind, ico, text) => notes.push(h("div", { class: `note note-${kind}` }, svgIcon(ico), h("span", null, text)));
  if (s.alarm)
    note("danger", "warning", t("srv.note.alarm"));
  if (s.transport)
    note("warn", "warning", s.transport === "http" ? t("srv.note.transport") : t("srv.note.host"));
  else if (s.key_check)
    note("danger", "key", t("srv.note.keyCheck"));
  if (s.maintenance)
    note("info", "clock", s.maintenance[1] ? t("srv.note.maintenanceUntil", { from: date(s.maintenance[0]), to: date(s.maintenance[1]) }) : t("srv.note.maintenance", { from: date(s.maintenance[0]) }));
  if (s.motd)
    note("info", "info", s.motd);
  if (s.clock_warning)
    note("warn", "clock", t("srv.note.clock"));
  if (s.legal_missing)
    note("warn", "warning", t("srv.note.legal"));
  return notes;
}

function row(s, refresh) {
  const title = serverLabel(s);
  const sync = async () => {
    try {
      const r = await api.serverSync(s.id);
      toast(r.method === "unchanged" ? t("src.unchanged") : t("src.updated", { version: r.snapshot_version }), "ok");
    }
    catch (e) {
      fail(e);
    }
    refresh();
  };
  const open = h("button", { class: "btn btn-sm", attrs: { "data-action": "open-store" }, onClick: () => go({ page: "store", id: s.id }) }, t("srv.open"));
  open.disabled = !!s.alarm;
  const more = h("button", { class: "btn btn-quiet btn-icon btn-sm", title: t("act.more"), ariaLabel: t("act.menuFor", { name: title }), attrs: { "aria-haspopup": "menu", "aria-expanded": "false" } }, svgIcon("more"));
  more.addEventListener("click", () => {
    if (justClosedBy(more))
      return;
    openMenu({ label: t("act.menuFor", { name: title }), anchor: more, items: [
      { label: t("srv.refresh"), icon: "refresh", onSelect: sync },
      ...(s.badge === "unconfirmed" ? [{ label: t("srv.verifyDots"), icon: "shield", onSelect: () => confirmId(s, refresh) }] : []),
      { label: t("srv.copyId"), icon: "copy", onSelect: () => copyText(s.id) },
      "separator",
      { label: t("srv.removeDots"), icon: "trash", danger: true, onSelect: () => removeFlow(s, refresh) },
    ] });
  });
  const named = s.badge === "unconfirmed" || s.badge === "alarm";
  const el = h("section", { class: "server", ariaLabel: title, attrs: { "data-sid": s.id } },
    h("div", { class: "server-head" },
      tile({ name: title, color: s.accent.color, size: "s", exact: true }),
      h("div", { class: "server-names" },
        h("div", { class: "server-title-line" }, h("h2", { class: "ellipsis", title: named ? t("srv.calledItself", { name: s.name }) : title }, title), statusBadge(s)),
        identity(s)),
      h("div", { class: "actions server-actions" }, open, more)),
    ...notesFor(s),
    s.last_error && s.connection !== "connected" ? h("p", { class: "text-muted text-s server-error", title: s.last_error }, t("srv.lastError", { error: s.last_error })) : null,
    h("div", { class: "server-cards" }, accountCard(s, refresh), backgroundCard(s, refresh)));
  setAccent(el, s.accent);
  return el;
}

export function serversPage(root, prefill = "") {
  const list = h("div", { class: "server-list" }, spinner());
  const input = h("input", { type: "text", placeholder: t("srv.add.placeholder"), class: "input", ariaLabel: t("srv.add.label"), attrs: { spellcheck: "false", autocomplete: "off" } });
  const refresh = () => api.servers().then((all) => {
    clear(list);
    if (all.length === 0)
      list.appendChild(empty(t("srv.empty.title"), t("srv.empty.text"), null, "servers"));
    all.forEach((s) => list.appendChild(row(s, refresh)));
  }, (e) => {
    clear(list);
    list.appendChild(errorState(e, refresh, t("srv.loadFailed")));
  });
  const add = async () => {
    const v = input.value.trim();
    if (!v) {
      input.focus();
      return;
    }
    addBtn.disabled = true;
    addBtn.lastChild.textContent = t("srv.add.checking");
    const added = (s) => {
      input.value = "";
      toast(s.badge === "unconfirmed" ? t("srv.add.doneUnverified", { host: s.host }) : t("srv.add.done", { name: s.name }), "ok", s.badge === "unconfirmed" ? t("srv.add.doneUnverified.hint") : "");
    };
    try {
      added(await api.serverAdd(v));
    }
    catch (e) {
      const d = errorDetail(e);
      if (errorCode(e) === "identity_changed" && d && d.kind === "identity_changed") {
        if (await identityChanged(d))
          await api.serverAdd(v, true).then(added, fail);
      }
      else
        fail(e);
    }
    finally {
      addBtn.disabled = false;
      addBtn.lastChild.textContent = t("servers.add");
      refresh();
      document.dispatchEvent(new Event("fsip-servers"));
    }
  };
  const addBtn = iconButton("plus", t("servers.add"), add, "btn btn-primary");
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter")
      add();
  });
  root.append(
    h("header", { class: "page-head" }, h("div", { class: "page-title" }, h("h1", null, t("nav.servers"))),
      h("div", { class: "add-server" }, input, addBtn)),
    list);
  input.id = "add-server-input";
  if (prefill) {
    input.value = prefill;
    input.focus();
  }
  refresh();
}
