// Library: states from C3, Launch or Open, context menu (right click, “…”,
// Shift+F10/context menu key) with every action of an entry.
import { api, errorCode, errorParams } from "../api.js";
import { clear, h, setAccent, svgIcon } from "../shared/dom.js";
import { bytes, list as joinList } from "../shared/format.js";
import { t, tn, tOr } from "../shared/i18n/index.js";
import { isMenuKey, justClosedBy, openMenu } from "../shared/menu.js";
import { channelFlow, channelName } from "./channel.js";
import { go } from "../shared/nav.js";
import { dialog, fail, toast } from "../ui.js";
import { badge, empty, errorState, iconButton, itemTile, spinner } from "../widgets.js";
import { launchFlow } from "./product.js";
import { itemAction, startLabel } from "../action.js";
import { actionButton } from "../shared/action.js";
import { FILTERS, accessChip, accessNotes, revokeDialog, startOutdated } from "./access.js";

const STATE = {
  downloading: ["lib.state.downloading", "info"],
  installed: ["lib.state.installed", "ok"],
  update_available: ["lib.state.updateAvailable", "warn"],
  update_ready: ["lib.state.updateReady", "info"],
  running: ["lib.state.running", "ok"],
  update_required: ["lib.state.updateRequired", "warn"],
  damaged: ["lib.state.damaged", "danger"],
};

async function uninstallFlow(l, refresh) {
  const body = [h("p", null, t("uninst.text")), h("code", { class: "code-line" }, l.install_dir)];
  // A base takes its add-ons with it; extras stay (A7 `extends`).
  const addons = (await api.library().catch(() => [])).filter((x) => x.server_id === l.server_id && x.addon_of === l.item_id).length;
  if (addons)
    body.push(h("p", null, tn("uninst.addons", addons)));
  const buttons = l.has_saves
    ? [
      { label: t("uninst.keepSaves"), value: "keep" },
      { label: t("uninst.backup"), value: "backup", kind: "primary" },
      { label: t("uninst.deleteSaves"), value: "delete", kind: "danger" },
    ]
    : [{ label: t("uninst.confirm"), value: "keep", kind: "danger" }];
  if (l.has_saves)
    body.push(h("p", null, t("uninst.saves")));
  const choice = await dialog(t("uninst.title", { name: l.name }), body, buttons);
  if (!choice)
    return;
  try {
    const warnings = await api.uninstall(l.server_id, l.item_id, choice);
    if (warnings.length)
      toast(t("uninst.doneWarnings", { name: l.name }), "info", tn("uninst.warnings", warnings.length));
    else
      toast(t("uninst.done", { name: l.name }), "ok");
  }
  catch (e) {
    fail(e);
  }
  refresh();
}

/// Opens an item with the default app; without a clear main file the user picks one.
export async function openFlow(serverId, item, name) {
  try {
    const r = await api.openContent(serverId, item, null);
    if (r.kind === "opened") {
      toast(t("open.done", { path: r.path }), "ok");
      return;
    }
    let pick = null;
    const picked = await dialog(t("open.title", { name }), [
      h("p", null, t("open.choose")),
      h("div", { class: "file-list", role: "list" }, ...r.files.map((f) => h("button", {
        class: "file-item",
        title: f,
        attrs: { role: "listitem" },
        onClick: () => pick?.(f),
      }, svgIcon("open"), h("span", { class: "ellipsis" }, f)))),
    ], [], {
      onOpen: (close) => {
        pick = close;
      },
    });
    if (picked) {
      const again = await api.openContent(serverId, item, picked);
      if (again.kind === "opened")
        toast(t("open.done", { path: again.path }), "ok");
    }
  }
  catch (e) {
    if (errorCode(e) === "open_refused") {
      const p = errorParams(e);
      toast(t("err.open_refused", { reason: t(`open.${p.refusal ?? "not_a_file"}`, p) }), "error", t("err.open_refused.fix"));
    }
    else
      fail(e);
  }
}

async function reveal(l) {
  try {
    await api.revealInstallDir(l.server_id, l.item_id);
  }
  catch (e) {
    fail(e);
  }
}

/// Runs an action, shows errors, reloads afterwards.
function run(f, refresh) {
  return async () => {
    try {
      await f();
    }
    catch (e) {
      fail(e);
    }
    refresh();
  };
}

function primaryAction(l) {
  if (l.state === "running")
    return null;
  const blocked = l.state === "damaged" || l.state === "downloading";
  return l.launchable
    ? () => launchFlow(l.server_id, l.item_id, l.name)
    : blocked ? null : () => openFlow(l.server_id, l.item_id, l.name);
}

function updateAction(l, refresh) {
  return run(async () => {
    await api.update(l.server_id, l.item_id);
    toast(t("lib.queued", { name: l.name }), "info", t("lib.queued.hint"));
  }, refresh);
}

/// Entries of the context menu.
export function menuItems(l, refresh) {
  const startOrOpen = primaryAction(l);
  const items = [
    {
      label: l.launchable ? startLabel(l) : t("act.open"),
      icon: l.launchable ? "play" : "open",
      disabled: !startOrOpen || (l.launchable && l.state === "damaged"),
      hint: l.state === "running" ? t("lib.state.running") : undefined,
      onSelect: () => startOrOpen?.().then(refresh),
    },
    { label: t("act.reveal"), icon: "folder", onSelect: () => reveal(l) },
    { label: t("act.product"), icon: "info", disabled: l.unavailable, onSelect: () => go({ page: "product", id: l.server_id, item: l.item_id, from: "library" }) },
    { label: t("act.manage"), icon: "settings", onSelect: () => go({ page: "manage", id: l.server_id, item: l.item_id, tab: l.has_components ? "components" : "addons" }) },
    "separator",
    {
      label: t("act.checkUpdates"),
      icon: "refresh",
      onSelect: run(async () => {
        await api.serverSync(l.server_id);
        const now = (await api.library()).find((x) => x.server_id === l.server_id && x.item_id === l.item_id);
        if (now?.update)
          toast(t("lib.updateFound", { name: l.name, version: now.update.version }), "info");
        else
          toast(t("lib.upToDate", { name: l.name }), "ok");
      }, refresh),
    },
  ];
  if (l.state === "update_required" && l.update_required?.can_start_outdated)
    items.push({ label: t("lib.startOutdated"), icon: "play", onSelect: () => startOutdated(l, refresh) });
  if (l.update && l.access.state !== "ended")
    items.push({ label: l.state === "update_ready" ? t("act.applyUpdate", { version: l.update.version }) : t("act.installUpdate", { version: l.update.version }), icon: "update", disabled: l.state === "running", onSelect: updateAction(l, refresh) });
  items.push({
    label: t("act.repair"),
    icon: "shield",
    disabled: l.state === "running",
    onSelect: run(async () => {
      const n = await api.repair(l.server_id, l.item_id);
      toast(n ? tn("lib.repaired", n) : t("lib.repairOk"), "ok");
    }, refresh),
  });
  if (l.can_rollback)
    items.push({ label: t("act.rollback"), icon: "undo", disabled: l.state === "running", onSelect: run(() => api.rollback(l.server_id, l.item_id).then(() => toast(t("lib.rolledBack"), "ok")), refresh) });
  items.push(
    { label: t("act.channel", { channel: channelName(l.follow_channel || l.channel) }), icon: "update", disabled: l.access.state === "ended", onSelect: () => channelFlow(l, refresh) },
    { label: t("act.autoUpdate"), checked: l.auto_update, onSelect: run(() => api.setAutoUpdate(l.server_id, l.item_id, !l.auto_update), refresh) },
    "separator",
    { label: t("act.uninstallDots"), icon: "trash", danger: true, disabled: l.state === "running", onSelect: () => uninstallFlow(l, refresh) },
  );
  return items;
}

function policyText(p) {
  return { required: t("upd.policy.required"), security: t("upd.policy.security"), recommended: t("upd.policy.recommended") }[p] ?? p;
}

function transferText(x) {
  const parts = [t("lib.tx.fetched", { chunks: tn("unit.chunks", x.fetched_chunks), size: bytes(x.fetched_bytes) })];
  if (x.reused_chunks)
    parts.push(t("lib.tx.reused", { chunks: tn("unit.chunks", x.reused_chunks), size: bytes(x.reused_bytes) }));
  if (x.reused_files)
    parts.push(t("lib.tx.files", { files: tn("unit.files", x.reused_files) }));
  return t("lib.tx", { parts: joinList(parts) });
}

function installedPill(name) {
  const p = actionButton({ size: "s", progressLabel: name });
  p.set({ label: t("lib.state.installed"), quiet: true, disabled: true });
  return p.el;
}

/** Collapsed add-on lists (server + base item). */
const collapsed = new Set();

function entry(l, refresh, subs = 0, sub = false) {
  const [sKey, sKind] = STATE[l.state] ?? ["lib.state.unknown", "muted"];
  const sText = t(sKey);
  const more = h("button", {
    class: "btn btn-quiet btn-icon btn-more",
    title: t("act.more"),
    ariaLabel: t("act.moreFor", { name: l.name }),
    attrs: { "aria-haspopup": "menu", "aria-expanded": "false" },
    onClick: () => {
      if (!justClosedBy(more))
        openMenu({ items: menuItems(l, refresh), label: t("act.menuFor", { name: l.name }), anchor: more });
    },
  }, svgIcon("more"));
  const primary = primaryAction(l);
  const removeFirst = l.access.state === "ended" && l.access.removal === "offered";
  // An add-on without a start entry has nothing to launch or open: only its state.
  const quietAddon = l.addon_of && !l.launchable && l.state === "installed";
  const main = removeFirst
    ? iconButton("trash", t("act.uninstall"), () => uninstallFlow(l, refresh), "btn btn-danger btn-sm")
    : quietAddon ? installedPill(l.name)
      : itemAction({ card: { server_id: l.server_id, item_id: l.item_id, name: l.name, installed: true }, lib: l, size: "s", installable: false, onChanged: refresh }).el;
  const notes = [
    l.reason ? h("div", { class: "note note-danger" }, svgIcon("warning"), h("span", null, l.reason)) : null,
    ...accessNotes(l, refresh),
    l.update && l.update.update_policy !== "optional" ? h("div", { class: "note note-warn" }, svgIcon("update"), h("span", null, l.update.deadline ? t("lib.updateDeadline", { version: l.update.version, policy: policyText(l.update.update_policy), date: l.update.deadline }) : t("lib.updatePolicy", { version: l.update.version, policy: policyText(l.update.update_policy) }))) : null,
  ].filter(Boolean);
  const transfer = l.last_transfer && l.last_transfer.fetched_chunks + l.last_transfer.reused_chunks > 0 ? transferText(l.last_transfer) : "";
  const quietState = ["installed", "update_required", "update_available", "update_ready", "running"].includes(l.state);
  const key = `${l.server_id}/${l.item_id}`;
  const toggle = subs ? h("button", {
    class: "lib-toggle",
    title: tn("lib.addons", subs),
    ariaLabel: tn("lib.addons", subs),
    attrs: { "aria-expanded": String(!collapsed.has(key)), "data-action": "toggle-addons" },
    onClick: (e) => {
      e.stopPropagation();
      if (collapsed.has(key))
        collapsed.delete(key);
      else
        collapsed.add(key);
      const open = !collapsed.has(key);
      toggle?.setAttribute("aria-expanded", String(open));
      const group = el.nextElementSibling;
      if (group?.classList.contains("lib-subs"))
        group.hidden = !open;
    },
  }, svgIcon("chevron-right")) : null;
  const el = h("article", {
    class: `lib-row state-${l.state}${sub ? " lib-row-sub" : ""}`,
    ariaLabel: t("lib.rowAria", { name: l.name, state: sText }),
    attrs: { tabindex: "0", role: "listitem" },
    on: {
      contextmenu: (e) => {
        e.preventDefault();
        openMenu({ items: menuItems(l, refresh), label: t("act.menuFor", { name: l.name }), point: { x: e.clientX, y: e.clientY }, opener: more });
      },
      keydown: (e) => {
        if (e.target !== el)
          return;
        if (isMenuKey(e)) {
          e.preventDefault();
          openMenu({ items: menuItems(l, refresh), label: t("act.menuFor", { name: l.name }), anchor: more });
        }
        else if (e.key === "Enter" && primary && !(l.launchable && l.state === "damaged")) {
          e.preventDefault();
          primary().then(refresh);
        }
      },
    },
  },
  toggle,
  itemTile({ serverId: l.server_id, hash: l.icon, name: l.name, color: l.accent?.color, size: "s" }),
  h("div", { class: "lib-name" },
    h("div", { class: "lib-title-line" },
      h("h3", { class: "lib-title ellipsis", title: l.install_dir }, l.name),
      quietState ? null : badge(sText, sKind),
      accessChip(l),
      l.unavailable ? badge(t("lib.unavailable"), "muted") : null),
    h("span", { class: "lib-store ellipsis" }, l.server_name)),
  h("div", { class: "lib-version", title: transfer },
    h("span", { class: "num" }, l.version),
    l.channel !== "stable" ? h("span", { class: "lib-channel" }, channelName(l.channel)) : null,
    l.update ? h("span", { class: "lib-update" }, t("lib.toVersion", { version: l.update.version })) : null),
  h("div", { class: "lib-actions" }, main, more),
  notes.length ? h("div", { class: "lib-sub" }, ...notes) : null);
  el.addEventListener("dblclick", (e) => {
    if (e.target instanceof Element && e.target.closest("button"))
      return;
    if (primary && !(l.launchable && l.state === "damaged"))
      primary().then(refresh);
  });
  setAccent(el, l.accent);
  return el;
}

/// State under the heading, only when there is something to say:
/// “1 update available”; the store count only with several stores.
function summary(all) {
  const updates = all.filter((l) => l.update || l.state === "update_required").length;
  const running = all.filter((l) => l.state === "running").length;
  const servers = new Set(all.map((l) => l.server_id)).size;
  const parts = servers > 1 ? [t("lib.sum.items", { items: tn("unit.items", all.length), servers: tn("unit.servers", servers) })] : [];
  if (updates)
    parts.push(tn("lib.sum.updates", updates));
  if (running)
    parts.push(tn("lib.sum.running", running));
  return parts.join(t("lib.sum.sep"));
}

let filter = "all";
/** Search, type, store and sort of the library (kept while the app runs). */
const view = { q: "", kind: "", server: "", sort: "name" };

const SORTS = {
  name: (a, b) => a.name.localeCompare(b.name),
  launched: (a, b) => (b.last_launched ?? 0) - (a.last_launched ?? 0) || a.name.localeCompare(b.name),
  size: (a, b) => (b.size ?? 0) - (a.size ?? 0) || a.name.localeCompare(b.name),
};

/// Toolbar: search, type, store, sort. Calls `apply` on change.
function toolbar(all, apply) {
  const opt = (v, label) => h("option", { value: v }, label);
  const q = h("input", { class: "input", type: "search", value: view.q, placeholder: t("lib.search"), ariaLabel: t("lib.search") });
  q.addEventListener("input", () => {
    view.q = q.value;
    apply();
  });
  const kinds = [...new Set(all.map((l) => l.kind).filter(Boolean))].sort();
  const kind = h("select", { class: "input select", ariaLabel: t("lib.type") }, opt("", t("lib.typeAll")), ...kinds.map((k) => opt(k, tOr(`kind.${k}`, k))));
  kind.value = view.kind;
  const stores = [...new Map(all.map((l) => [l.server_id, l.server_name])).entries()].sort((a, b) => a[1].localeCompare(b[1]));
  const store = h("select", { class: "input select", ariaLabel: t("lib.store") }, opt("", t("lib.storeAll")), ...stores.map(([id, name]) => opt(id, name)));
  store.value = view.server;
  const sort = h("select", { class: "input select", ariaLabel: t("lib.sort") }, opt("name", t("lib.sort.name")), opt("launched", t("lib.sort.launched")), opt("size", t("lib.sort.size")));
  sort.value = view.sort;
  for (const [el, key] of [[kind, "kind"], [store, "server"], [sort, "sort"]])
    el.addEventListener("change", () => {
      view[key] = el.value;
      apply();
    });
  return h("div", { class: "lib-tools" },
    h("div", { class: "input-icon lib-search" }, svgIcon("search"), q),
    kinds.length > 1 ? kind : null,
    stores.length > 1 ? store : null,
    sort);
}

function matches(l) {
  const q = view.q.trim().toLowerCase();
  return (!q || l.name.toLowerCase().includes(q) || l.item_id.includes(q) || l.server_name.toLowerCase().includes(q))
    && (!view.kind || l.kind === view.kind)
    && (!view.server || l.server_id === view.server);
}

export function libraryPage(root) {
  const sub = h("p", { class: "page-sub", attrs: { "aria-live": "polite" } });
  const filters = h("div", { class: "tabs", role: "radiogroup", ariaLabel: t("lib.filter.label") });
  const tools = h("div");
  let notified = false;
  const list = h("div", { class: "lib-list", role: "list", ariaLabel: t("nav.library") }, spinner());
  const head = h("div", { class: "lib-head", attrs: { "aria-hidden": "true", hidden: true } },
    h("span", null), h("span", null, t("lib.col.name")), h("span", null, t("lib.col.version")), h("span", null));
  const refresh = () => api.library().then((all) => {
    clear(list);
    sub.textContent = all.length ? summary(all) : "";
    head.hidden = !all.length;
    if (!all.length)
      api.servers().catch(() => []).then((servers) => {
        if (list.childElementCount || all.length)
          return;
        list.appendChild(servers.length
          ? empty(t("lib.empty.title"), t("lib.empty.textStore"), h("button", { class: "btn btn-primary", onClick: () => go({ page: "store", id: servers[0].id }) }, svgIcon("store"), t("srv.openStore")), "library")
          : empty(t("lib.empty.title"), t("lib.empty.text"), h("button", { class: "btn btn-primary", onClick: () => go({ page: "servers" }) }, svgIcon("plus"), t("servers.add")), "library"));
      });
    clear(filters);
    filters.hidden = !all.length;
    for (const [key, label, pred] of FILTERS) {
      const n = all.filter(pred).length;
      if (key !== "all" && !n && filter !== key)
        continue;
      filters.appendChild(h("button", { class: "tab", role: "radio", attrs: { "aria-checked": String(filter === key) }, onClick: () => {
        filter = key;
        refresh();
      } }, t(label), key === "all" || key === "updates" && !n ? null : h("span", { class: "tab-count" }, String(n))));
    }
    filters.hidden = filters.children.length < 2;
    const pred = (FILTERS.find(([k]) => k === filter) ?? FILTERS[0])[2];
    const paintList = () => {
      clear(list);
      const shown = all.filter(pred).filter(matches).sort(SORTS[view.sort] ?? SORTS.name);
      // Add-ons sit in a collapsible list under their base (when the base is shown).
      const keyOf = (l) => `${l.server_id}/${l.item_id}`;
      const bases = new Set(shown.map(keyOf));
      const under = new Map();
      for (const l of shown)
        if (l.addon_of && bases.has(`${l.server_id}/${l.addon_of}`))
          under.set(`${l.server_id}/${l.addon_of}`, [...under.get(`${l.server_id}/${l.addon_of}`) ?? [], l]);
      for (const l of shown) {
        if (l.addon_of && bases.has(`${l.server_id}/${l.addon_of}`))
          continue;
        const subs = under.get(keyOf(l)) ?? [];
        list.appendChild(entry(l, refresh, subs.length));
        if (subs.length)
          list.appendChild(h("div", { class: "lib-subs", role: "group", ariaLabel: tn("lib.addons", subs.length), attrs: { hidden: collapsed.has(keyOf(l)) } }, ...subs.map((x) => entry(x, refresh, 0, true))));
      }
      if (all.length && !shown.length)
        list.appendChild(empty(t("lib.noMatch.title"), t("lib.noMatch.text"), h("button", { class: "btn", onClick: () => {
          Object.assign(view, { q: "", kind: "", server: "" });
          filter = "all";
          refresh();
        } }, t("lib.noMatch.reset")), "search"));
    };
    clear(tools);
    if (all.length)
      tools.appendChild(toolbar(all, paintList));
    paintList();
    const pending = all.find((l) => l.access.notice_pending);
    if (pending && !notified) {
      notified = true;
      revokeDialog(pending).then((yes) => (yes ? uninstallFlow(pending, refresh) : refresh()));
    }
  }, (e) => {
    clear(list);
    list.appendChild(errorState(e, refresh, t("lib.loadFailed")));
  });
  root.append(h("header", { class: "page-head" }, h("div", { class: "page-title" }, h("h1", null, t("nav.library")), sub), tools), filters, head, list);
  const onUninstall = (e) => {
    if (!document.contains(root)) {
      document.removeEventListener("fsip-uninstall", onUninstall);
      return;
    }
    uninstallFlow(e.detail, refresh);
  };
  document.addEventListener("fsip-uninstall", onUninstall);
  refresh();
}
