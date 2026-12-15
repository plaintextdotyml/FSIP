// Entry: sidebar (collapsible), router, colour scheme, events of the core.
import "./i18n/setup.js";
import { legalPage, purchasesPage } from "./pages/legal.js";
import { listen } from "./shared/tauri.js";
import { api } from "./api.js";
import { tile } from "./shared/art.js";
import { clear, h, setAccent, svgIcon } from "./shared/dom.js";
import { relative } from "./shared/format.js";
import { language, t } from "./shared/i18n/index.js";
import { closeMenu } from "./shared/menu.js";
import { direction, go, onRoute, route } from "./shared/nav.js";
import { downloadsPage, renderDownloads } from "./pages/downloads.js";
import { setJobs } from "./jobs.js";
import { libraryPage } from "./pages/library.js";
import { productPage } from "./pages/product.js";
import { serversPage } from "./pages/servers.js";
import { settingsPage } from "./pages/settings.js";
import { storePage } from "./pages/store.js";
import { managePage } from "./pages/manage.js";
import { showLinks } from "./links.js";
import { newsPage, postPage } from "./pages/news.js";
import { bell } from "./bell.js";
import { applyTheme } from "./shared/theme.js";
import { confirmExternal, dialog, fail, toast } from "./ui.js";
import { setHost } from "./shared/host.js";
import { serverLabel } from "./widgets.js";

document.documentElement.lang = language();
document.title = t("app.name");

const app = document.getElementById("app");
const main = h("main", { class: "main", attrs: { id: "content", tabindex: "-1" } });
const serverNav = h("div", { class: "nav-servers", role: "list" });
let downloadList = null;
let collapsed = false;

const NAV = [
  ["library", "nav.library", "library"],
  ["servers", "nav.servers", "servers"],
  ["downloads", "nav.downloads", "downloads"],
  ["settings", "nav.settings", "settings"],
];
const IS_MAC = /Mac/.test(navigator.platform);
const SHORTCUT = IS_MAC ? t("nav.shortcutMac") : t("nav.shortcut");

/// Sidebar entry. The tooltip (`data-tip`) only shows when collapsed or when it
/// says more than the visible label.
function navButton(label, iconEl, onClick, extra = {}) {
  const b = h("button", { class: `nav-item ${extra.class ?? ""}`, ariaLabel: extra.ariaLabel ?? label, onClick, attrs: { ...extra.attrs, "data-tip": extra.title ?? label, "data-tip-always": extra.title && extra.title !== label ? "1" : null } },
    iconEl, h("span", { class: "nav-text" }, label));
  syncTip(b);
  return b;
}

function syncTip(b) {
  if (collapsed || b.dataset.tipAlways)
    b.title = b.dataset.tip ?? "";
  else
    b.removeAttribute("title");
}

const navButtons = NAV.map(([page, key, ico]) => navButton(t(key), svgIcon(ico), () => go({ page }), { attrs: { "data-page": page } }));
const toggleBtn = h("button", { class: "nav-item nav-collapse", onClick: () => setCollapsed(!collapsed) });
const sidebar = h("aside", { class: "sidebar", ariaLabel: t("nav.sidebar") },
  h("div", { class: "brand" }, h("span", { class: "brand-mark", attrs: { "aria-hidden": "true" } }), h("span", { class: "brand-name nav-text" }, t("app.name")), bell()),
  h("nav", { class: "nav", ariaLabel: t("nav.sections") }, ...navButtons),
  h("div", { class: "nav-label", attrs: { id: "stores-label" } }, h("span", { class: "nav-text" }, t("nav.stores"))),
  serverNav,
  h("div", { class: "nav-spacer" }),
  toggleBtn);
serverNav.setAttribute("aria-labelledby", "stores-label");

function paintToggle() {
  clear(toggleBtn);
  const label = collapsed ? t("nav.expand") : t("nav.collapse");
  toggleBtn.append(svgIcon(collapsed ? "sidebar-open" : "sidebar"));
  toggleBtn.title = t("nav.toggleTip", { label, key: SHORTCUT });
  toggleBtn.setAttribute("aria-label", label);
  toggleBtn.setAttribute("aria-expanded", String(!collapsed));
}

function applyCollapsed() {
  document.body.classList.toggle("sidebar-collapsed", collapsed);
  sidebar.querySelectorAll(".nav-item[data-tip]").forEach(syncTip);
  paintToggle();
}

/// Collapses or expands the sidebar; the state is stored in the core.
export function setCollapsed(on) {
  collapsed = on;
  applyCollapsed();
  api.uiPrefs().then((p) => api.setUiPrefs({ ...p, sidebar_collapsed: on })).catch(fail);
  document.dispatchEvent(new CustomEvent("fsip-prefs", { detail: { sidebar_collapsed: on } }));
}

/// Chooses the colour scheme and stores it in the core.
export function setTheme(theme) {
  applyTheme(theme);
  api.uiPrefs().then((p) => api.setUiPrefs({ ...p, theme })).catch(fail);
}

/// State mark of a store (connection model, change 2027-01-J1): only the open store
/// is connected, connecting or not reachable; the others are idle (no mark) unless
/// they are locked or their last background check failed. Shape, never colour alone:
/// filled dot, spinning ring, empty ring, square. The tooltip says the rest.
function serverState(s) {
  const parts = [];
  let kind = "none";
  if (s.connection === "alarm") {
    kind = "danger";
    parts.push(t("conn.state.alarm"));
  }
  else if (s.transport) {
    kind = "off";
    parts.push(t("id.transport"));
  }
  else if (s.connection === "connected") {
    kind = s.key_check ? "danger" : "ok";
    parts.push(t("conn.state.connected"));
  }
  else if (s.connection === "connecting") {
    kind = "busy";
    parts.push(t("conn.state.connecting"));
  }
  else if (s.connection === "unreachable") {
    kind = "off";
    parts.push(s.last_connected ? t("conn.state.unreachableSince", { when: relative(s.last_connected) }) : t("conn.state.unreachable"));
  }
  else
    parts.push(s.background_updates && s.background.installed ? t("conn.state.idle") : t("conn.state.idleQuiet"));
  if (s.key_check && !s.transport && s.connection !== "alarm")
    parts.push(t("id.keyCheck"));
  if (s.badge === "unconfirmed")
    parts.push(t("id.unverified"));
  if (s.session === "expired")
    parts.push(t("conn.state.signInExpired"));
  return [parts.join(" "), kind];
}

function refreshServerNav() {
  api.servers().then((all) => {
    clear(serverNav);
    const r = route();
    if (!all.length) {
      serverNav.appendChild(navButton(t("servers.add"), svgIcon("plus"), () => go({ page: "servers" }), { class: "nav-add" }));
      return;
    }
    for (const s of all) {
      const label = serverLabel(s);
      const [state, kind] = serverState(s);
      const mark = tile({ name: label, color: s.accent.color, size: "xs", exact: true });
      const b = navButton(label, mark, () => go({ page: "store", id: s.id }), {
        class: s.badge === "unconfirmed" ? "nav-server nav-server-unverified" : "nav-server",
        title: t("nav.serverTip", { name: label, host: s.host, state }),
        ariaLabel: t("nav.serverAria", { name: label, state }),
        attrs: { role: "listitem", "aria-current": STORE_PAGES.includes(r.page) && r.id === s.id ? "page" : null },
      });
      if (kind !== "none")
        b.appendChild(h("span", { class: `tile-dot tile-dot-${kind}`, attrs: { "aria-hidden": "true" } }));
      if (s.session === "expired")
        b.classList.add("nav-server-expired");
      setAccent(b, s.accent);
      serverNav.appendChild(b);
    }
  }, () => undefined);
}

/** Pages that belong to an open store (the frame bar is shown). */
const STORE_PAGES = ["store", "product", "legal", "purchases", "news", "post"];

// Page transitions (client frame, not the store's look): pages in the sidebar
// cross-fade, deeper pages slide in from the side they come from, and the icon of
// an opened item moves into the product header (View Transitions where the WebView
// has them, a short CSS entrance otherwise). Off with reduced motion in the system.
const TOP = ["library", "servers", "downloads", "settings"];
const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
let prevRoute = route();
let clicked = null;
document.addEventListener("click", (e) => {
  const t = e.target instanceof Element ? e.target.closest("[data-item]") : null;
  clicked = t ? { el: t, at: Date.now() } : null;
}, true);

function kindOf(from, to) {
  if (TOP.includes(to.page) && from.page !== to.page)
    return "fade";
  return direction() === "back" ? "back" : "forward";
}

/** Waits (at most `ms`) until the new page shows `sel`. */
function settle(sel, ms) {
  return new Promise((done) => {
    const end = Date.now() + ms;
    const tick = () => (main.querySelector(sel) || Date.now() > end ? done(undefined) : setTimeout(tick, 16));
    tick();
  });
}

function transition(r) {
  const from = prevRoute;
  prevRoute = r;
  const kind = kindOf(from, r);
  if (reduced.matches || from === r) {
    render(r);
    return;
  }
  document.documentElement.dataset.nav = kind;
  if (typeof document.startViewTransition !== "function") {
    render(r);
    main.firstElementChild?.classList.add("page-enter", `page-enter-${kind}`);
    return;
  }
  // The clicked item's icon becomes the product header's icon.
  const fresh = clicked && Date.now() - clicked.at < 1500 ? clicked.el : null;
  clicked = null;
  const icon = r.page === "product" && fresh ? fresh.querySelector(".tile") : null;
  if (icon)
    icon.style.viewTransitionName = "item-icon";
  const vt = document.startViewTransition(async () => {
    if (icon)
      icon.style.viewTransitionName = "";
    render(r);
    if (r.page === "product") {
      await settle(".product-head .tile", 350);
      const head = main.querySelector(".product-head .tile");
      if (icon && head instanceof HTMLElement)
        head.style.viewTransitionName = "item-icon";
    }
    else
      await settle(".page > :not(.spinner)", 150);
  });
  vt.finished.finally(() => {
    main.querySelectorAll(".product-head .tile").forEach((e) => {
      if (e instanceof HTMLElement)
        e.style.viewTransitionName = "";
    });
  });
}

function render(r) {
  closeMenu(false);
  // Leaving the stores: the last one becomes idle, its live connection ends.
  if (!STORE_PAGES.includes(r.page))
    api.storeLeave().catch(() => undefined);
  clear(main);
  setAccent(main, null);
  downloadList = null;
  navButtons.forEach((b) => {
    const on = b.dataset.page === r.page;
    b.classList.toggle("active", on);
    if (on)
      b.setAttribute("aria-current", "page");
    else
      b.removeAttribute("aria-current");
  });
  const page = h("div", { class: `page page-${r.page}` });
  main.appendChild(page);
  main.scrollTop = 0;
  switch (r.page) {
    case "library":
      libraryPage(page);
      break;
    case "servers":
      serversPage(page, r.add ?? "");
      break;
    case "store":
      storePage(page, r.id, !!r.all);
      break;
    case "manage":
      managePage(page, r.id, r.item, r.tab ?? "components");
      break;
    case "product":
      productPage(page, r.id, r.item, r.from ?? "store");
      break;
    case "downloads":
      downloadList = downloadsPage(page);
      break;
    case "settings":
      settingsPage(page, setTheme, r.section ?? null);
      break;
    case "legal":
      legalPage(page, r.id);
      break;
    case "purchases":
      purchasesPage(page, r.id);
      break;
    case "news":
      newsPage(page, r.id, r.feed, r.item ?? null);
      break;
    case "post":
      postPage(page, r.id, r.feed, r.post);
      break;
  }
  refreshServerNav();
}

app.append(sidebar, main);
applyCollapsed();
api.uiPrefs().then((p) => {
  collapsed = !!p.sidebar_collapsed;
  applyCollapsed();
  applyTheme(p.theme ?? "system");
}, () => applyTheme("system"));
setHost({ asset: api.asset, openLink: confirmExternal });
applyTheme("system");
onRoute((r) => transition(r));
render(route());
// Started by FSIP Studio with `--add-server`: show the address on the Servers page.
api.pendingAddServer().then((url) => {
  if (url)
    go({ page: "servers", add: url });
}, () => undefined);

document.addEventListener("keydown", (e) => {
  if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey)
    return;
  const k = e.key.toLowerCase();
  if (k === "b") {
    e.preventDefault();
    setCollapsed(!collapsed);
  }
  // Cmd/Ctrl+K: the search field of the page (store or library).
  else if (k === "k") {
    const field = document.querySelector("input[type=search]");
    if (field) {
      e.preventDefault();
      field.focus();
      field.select();
    }
  }
  // Cmd/Ctrl+, : Settings.
  else if (k === ",") {
    e.preventDefault();
    go({ page: "settings" });
  }
  // Cmd/Ctrl+1 … 9: the stores in the order of the sidebar.
  else if (/^[1-9]$/.test(k) && !document.querySelector(".overlay")) {
    api.servers().then((list) => {
      const s = list[Number(k) - 1];
      if (s)
        go({ page: "store", id: s.id });
    }, () => undefined);
    e.preventDefault();
  }
});
document.addEventListener("fsip-servers", refreshServerNav);
document.addEventListener("fsip-set-collapsed", (e) => setCollapsed(!!e.detail));

// FSIP links from the system (change 2027-01-J): the core has queued them already.
listen("core:link", () => showLinks());
listen("core:link-refused", (e) => fail(e.payload));
showLinks();

listen("core:live", (e) => {
  // Background checks and syncs change the connection state in the sidebar.
  if (e.payload.kind === "polling" || e.payload.kind === "catalog_changed")
    refreshServerNav();
  if (e.payload.kind === "catalog_changed" && (route().page === "library" || route().page === "store"))
    render(route());
  if (e.payload.kind === "session_revoked")
    toast(t("acc.revoked"), "info", t("acc.revoked.fix"));
});
/// Count on “Downloads” (active and waiting jobs); “!” on failure or expired
/// sign-in (a shape of its own, not only colour).
const dlButton = navButtons.find((b) => b.dataset.page === "downloads");
const dlCount = h("span", { class: "nav-count", attrs: { hidden: true, "aria-hidden": "true" } });
dlButton?.appendChild(dlCount);
function paintDownloadBadge(v) {
  dlCount.hidden = !v.badge_count && !v.attention;
  dlCount.textContent = v.badge_count ? String(v.badge_count) : "!";
  dlCount.classList.toggle("nav-count-alert", !!v.attention);
}
api.downloads().then((v) => {
  setJobs(v);
  paintDownloadBadge(v);
}, () => undefined);
listen("core:downloads", (e) => {
  setJobs(e.payload);
  paintDownloadBadge(e.payload);
  if (downloadList && document.contains(downloadList))
    renderDownloads(downloadList, e.payload);
});
listen("core:background", (e) => {
  if (e.payload.kind === "login_expired")
    toast(t("bg.loginExpired", { server: e.payload.server_name }), "info", t("bg.loginExpired.fix"));
  refreshServerNav();
});
listen("core:process", async (e) => {
  const p = e.payload;
  if (p.update_applied)
    toast(t("proc.updated", { item: p.item_id }), "ok");
  if (p.offer_rollback) {
    const ok = await dialog(t("proc.failed.title"), [h("p", null, t("proc.failed.text", { item: p.item_id }))], [{ label: t("proc.rollback"), value: "yes", kind: "primary" }]);
    if (ok)
      await api.rollback(p.server_id, p.item_id).then(() => toast(t("lib.rolledBack"), "ok"), fail);
  }
  if (route().page === "library")
    render(route());
});
