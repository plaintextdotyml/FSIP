// Store page: the frame bar of the client (name, fingerprint, search, trust, pause,
// refresh, store menu) and below it the stage, which the store may design (look@1).
// The client draws everything on the stage itself; guard elements (main button,
// price, age plaque) stay the client's, on plates computed by the core.
import { api, errorCode } from "../api.js";
import { clear, h, setAccent, svgIcon } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { menuItems } from "./library.js";
import { jobFor } from "../jobs.js";
import { isMenuKey, openMenu } from "../shared/menu.js";
import { fail } from "../ui.js";
import { alarmState, empty, errorState, offlineState, spinner } from "../widgets.js";
import { itemAction } from "../action.js";
import { storeBlock, storeCard, storeTab } from "../shared/store-view.js";
import { sampleVideo, stageLook } from "../shared/look/look.js";
import { framebar, legalLine, setDesign } from "../frame.js";
import { productPage } from "./product.js";
import { connectionGrace } from "../grace.js";

/** Stops the connection watch of the previous page load. */
let stopGrace = null;

let onlyMine = true;

function openCard(c) {
  go({ page: "product", id: c.server_id, item: c.item_id });
}

/** Library entries of the shown store, by item ID (for the tile buttons). */
let libs = new Map();

/// Context menu of a store card (right click, Shift+F10, menu key): the library
/// menu for installed items, job actions while downloading, otherwise open/install.
async function cardMenu(c, el, point = null) {
  const lib = c.installed ? (await api.library().catch(() => [])).find((l) => l.server_id === c.server_id && l.item_id === c.item_id) : null;
  const j = jobFor(c.server_id, c.item_id);
  let items;
  if (lib)
    items = menuItems(lib, () => undefined);
  else if (j)
    items = [
      { label: j.state === "paused" ? t("job.resume") : t("dl.pause"), icon: j.state === "paused" ? "play" : "pause", onSelect: () => api.downloadAction(j.job_id, j.state === "paused" ? "resume" : "pause").catch(fail) },
      { label: t("job.toDownloads"), icon: "downloads", onSelect: () => go({ page: "downloads" }) },
      "separator",
      { label: t("dl.cancel"), icon: "close", danger: true, onSelect: () => api.downloadAction(j.job_id, "cancel").catch(fail) },
    ];
  else
    items = [{ label: t("act.product"), icon: "info", onSelect: () => openCard(c) }];
  openMenu({ items, label: t("act.menuFor", { name: c.name }), ...(point ? { point, opener: el } : { anchor: el }) });
}

function withMenu(el, c) {
  el.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    cardMenu(c, el, { x: e.clientX, y: e.clientY });
  });
  el.addEventListener("keydown", (e) => {
    if (isMenuKey(e)) {
      e.preventDefault();
      cardMenu(c, el);
    }
  });
  return el;
}

/** The one main action of a card or hero (Install, progress, Launch/Open, price).
 * `allowed = false`: never install from here (add-on without its base). */
export function cardAction(c, lib, size, allowed = true) {
  const free = c.access === "free" || !c.access;
  const offered = allowed && c.kind_supported && c.runs_here && free && !c.price;
  const act = itemAction({ card: c, lib, size, installable: offered, onView: () => openCard(c) });
  if (size === "s" && c.price && !c.installed)
    act.set({ label: c.price, aria: t("act.viewAria", { name: c.name }), onClick: () => openCard(c), action: "view" });
  return act;
}

/// Search field of the store (Enter searches).
function searchField(search) {
  const i = h("input", { class: "input", type: "search", placeholder: t("store.search"), ariaLabel: t("store.search") });
  i.addEventListener("keydown", (e) => {
    if (e.key === "Enter")
      search(i.value);
  });
  return h("div", { class: "input-icon store-search" }, svgIcon("search"), i);
}

/** Look of a store for the stage (core: `store_look`); `null` on any error. */
export function loadLook(id) {
  return api.storeLook(id, -new Date().getTimezoneOffset()).catch(() => null);
}

/** Stage runtime for a look; options shared by store and product page. */
export function prepareStage(stage, id, look, onRunning) {
  return stageLook(stage, look, {
    scheme: document.documentElement.dataset.theme,
    asset: (key) => api.lookAsset(id, key),
    reducedMotion: window.matchMedia("(prefers-reduced-motion: reduce)").matches,
    scroller: document.getElementById("content"),
    onRunning,
    videoFlashes: async (video) => api.lookVideoFlashes(await sampleVideo(video)).catch(() => true),
  });
}

/**
 * Without a connection or under alarm: a page of its own instead of the store
 * (no cached content). Returns `false` if the error is something else.
 */
export async function showDisconnected(root, id, e, retry) {
  const code = errorCode(e);
  if (code !== "not_connected" && code !== "alarm")
    return false;
  const server = (await api.servers().catch(() => [])).find((s) => s.id === id);
  if (server)
    setAccent(root, server.accent);
  document.dispatchEvent(new Event("fsip-servers"));
  clear(root);
  root.classList.remove("page-frame");
  root.appendChild(code === "alarm"
    ? alarmState({ server, onServers: () => go({ page: "servers" }) })
    : offlineState({ server, error: e, onRetry: retry, onLibrary: () => go({ page: "library" }), onServers: () => go({ page: "servers" }) }));
  root.querySelector(".blocker .btn-primary")?.focus({ preventScroll: true });
  return true;
}

/**
 * @param {boolean} all “All items”: the store front even if the store opens on one
 *   item (layout `start`, single-title store).
 */
export function storePage(root, id, all = false) {
  root.classList.add("page-frame");
  const body = h("div", { class: "store-body" }, spinner(t("store.loading")));
  const tabsBar = h("div", { class: "tabs store-tabs", role: "tablist", ariaLabel: t("store.tabs") });
  const head = h("div", { class: "store-head-wrap" });
  const content = h("div", { class: "stage-content" }, tabsBar, body);
  let stage = h("div", { class: "stage" }, content);
  const wrap = h("div", { class: "stage-wrap" }, stage);
  const legal = h("div");
  let view = null;
  let server = null;
  let look = null;
  let rt = null;
  let bar = null;
  let activeTab = "";
  /** Options for the shared store renderer. */
  const news = { open: (x) => go({ page: "post", id, feed: x.feed, post: x.id }), all: (feed) => go({ page: "news", id, feed }) };
  const opts = () => ({
    rt, libs, open: openCard, action: cardAction, withMenu, search, news, color: view?.accent.color ?? null, name: view?.server_name ?? "",
    // Designed blocks (2027-01-K1): images of the look, links to tabs and result lists.
    serverId: id,
    lookAsset: (key) => api.lookAsset(id, key),
    tab: (tabId) => {
      if (!view?.tabs.some((x) => x.id === tabId))
        return;
      activeTab = tabId;
      render();
      tabsBar.querySelector("[aria-selected='true']")?.focus();
    },
    results: (heading, cards) => showCards(heading, cards, null, ""),
  });
  /// Result list (search, filter tile or a link of the store).
  const showCards = (heading, cards, tile, query) => {
    clear(body);
    const o = opts();
    body.append(h("div", { class: "results-head" }, h("h2", { class: "ellipsis lk-heading", title: heading }, heading), h("button", { class: "btn btn-quiet guard guard-pill", onClick: () => render() }, svgIcon("back"), t("store.back"))),
      cards.length ? h("div", { class: "card-grid" }, ...cards.map((c) => storeCard(c, { ...o, rt: null }))) : empty(t("store.noResults.title"), tile ? t("store.noResults.filter", { name: tile.name }) : t("store.noResults.text", { query }), null, "search"));
  };
  /// Text search, or a filter from a category or facet tile (`tile.filter`, `tile.id`).
  const search = async (q, tile = null) => {
    const query = q.trim();
    if (!query && !tile)
      return;
    clear(body);
    body.appendChild(spinner(t("store.searching")));
    try {
      const cards = await api.search(id, query, onlyMine, tile?.filter ?? null, tile?.id ?? null);
      showCards(tile ? tile.name : t("store.results", { query }), cards, tile, query);
    }
    catch (e) {
      if (!(await showDisconnected(root, id, e, () => rebuild())))
        restore(errorState(e, () => search(query, tile), t("store.searchFailed")));
    }
  };
  /** Sections only this person sees: items for signed-in accounts and unlocked areas. */
  const unlockedSections = () => (view.unlocked ?? []).map((sec) => {
    const el = storeBlock({ kind: "row", title: sec.title, items: sec.items, style: null }, opts(), false);
    if (!el)
      return null;
    el.classList.add("block-own");
    el.dataset.own = sec.kind;
    const mark = h("span", { class: "badge badge-muted own-mark", title: sec.kind === "members" ? t("store.own.membersTip") : t("store.own.spaceTip") },
      svgIcon(sec.kind === "members" ? "user" : "lock"), sec.kind === "members" ? t("store.own.members") : t("store.own.space"));
    el.querySelector(".block-title")?.append(mark);
    return el;
  }).filter(Boolean);
  const signInButton = (cls = "btn btn-primary") => h("button", { class: cls, attrs: { "data-action": "store-sign-in" }, onClick: () => api.login(id, false).then(() => { document.dispatchEvent(new Event("fsip-servers")); load(); }, fail) }, t("store.signIn"));
  const render = () => {
    if (!view)
      return;
    clear(tabsBar);
    clear(body);
    const tab = view.tabs.find((x) => x.id === activeTab) ?? view.tabs[0];
    const own = unlockedSections();
    if ((!tab || view.catalog_items === 0) && view.sign_in_for === "store") {
      tabsBar.hidden = true;
      body.appendChild(empty(t("store.signInFor.title"), t("store.signInFor.text"), signInButton(), "lock"));
      return;
    }
    if (!tab || view.catalog_items === 0) {
      tabsBar.hidden = true;
      if (own.length)
        body.append(...own);
      else
        body.appendChild(empty(t("store.empty.title"), t("store.empty.text"), null, "store"));
      return;
    }
    activeTab = tab.id;
    tabsBar.hidden = view.tabs.length < 2;
    view.tabs.forEach((x, i) => {
      const b = h("button", {
        class: "tab",
        role: "tab",
        title: x.title,
        attrs: { "aria-selected": String(x.id === activeTab), tabindex: x.id === activeTab ? "0" : "-1" },
        onClick: () => {
          activeTab = x.id;
          render();
          tabsBar.querySelector("[aria-selected='true']")?.focus();
        },
        onKeydown: (e) => {
          const d = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
          if (d) {
            activeTab = view.tabs[(i + d + view.tabs.length) % view.tabs.length].id;
            render();
            tabsBar.querySelector("[aria-selected='true']")?.focus();
          }
        },
      }, h("span", { class: "ellipsis lk-heading" }, x.title));
      tabsBar.appendChild(b);
    });
    const blocks = storeTab(tab, opts(), tab === view.tabs[0]);
    if (blocks.length) {
      // The masthead of a look sits above the tabs.
      if (blocks[0].classList.contains("masthead"))
        content.insertBefore(blocks.shift(), tabsBar);
      // Own sections (signed-in accounts, unlocked areas) lead the first tab.
      if (tab === view.tabs[0])
        body.append(...own);
      body.append(...blocks);
      if (tab === view.tabs[0] && view.sign_in_for === "members")
        body.append(h("p", { class: "store-members-hint text-s text-muted" }, svgIcon("lock"), t("store.signInFor.members"), " ", signInButton("link-btn")));
    }
    else
      body.appendChild(empty(t("store.nothingHere.title"), t("store.nothingHere.text"), null, "search"));
  };
  /** Rebuilds the page (after “Not connected” the content was replaced). */
  const rebuild = () => {
    clear(root);
    clear(body);
    root.classList.add("page-frame");
    body.appendChild(spinner(t("store.connecting")));
    root.append(head, wrap, legal);
    return load();
  };
  const restore = (el) => {
    clear(body);
    body.appendChild(el);
  };
  const load = async () => {
    try {
      const v = await api.storeView(id, onlyMine);
      if (!all && v.start_item) {
        // Single-title store: the product page is the start view; the frame stays.
        document.dispatchEvent(new Event("fsip-servers"));
        rt?.destroy();
        clear(root);
        productPage(root, id, v.start_item, "start", { allItems: v.all_items });
        return;
      }
      const [servers, l, lib] = await Promise.all([api.servers().catch(() => []), loadLook(id), api.library().catch(() => [])]);
      libs = new Map(lib.filter((x) => x.server_id === id).map((x) => [x.item_id, x]));
      document.dispatchEvent(new Event("fsip-servers"));
      view = v;
      look = l;
      server = servers.find((x) => x.id === v.server_id) ?? null;
      setAccent(root, v.accent);
      // A fresh stage for each load: the look decides everything on it.
      rt?.destroy();
      content.querySelector(".masthead")?.remove();
      const fresh = h("div", { class: "stage" });
      stage.replaceWith(fresh);
      stage = fresh;
      rt = prepareStage(stage, id, look, (running, paused) => bar?.paintPause(running, paused));
      stopGrace?.();
      stopGrace = connectionGrace(root, id, () => load());
      if (rt) {
        rt.page(stage);
        stage.dataset.lkMotion = rt.level;
      }
      stage.appendChild(content);
      const hasSearch = v.tabs.some((x) => x.blocks.some((b) => b.kind === "search"));
      const toggle = h("label", { class: "switch switch-s", title: t("store.onlyMineTip") }, h("input", { type: "checkbox", checked: onlyMine, onChange: (e) => {
        onlyMine = e.target.checked;
        load().then(() => head.querySelector("input[type='checkbox']")?.focus());
      } }), h("span", { class: "switch-track", attrs: { "aria-hidden": "true" } }), h("span", { class: "switch-label" }, t("store.onlyMine")));
      bar = framebar({
        server,
        name: v.server_name,
        search: hasSearch ? searchField(search) : null,
        toggle,
        source: v.source,
        reload: load,
        look,
        onDesign: (on) => setDesign(id, on, load),
        onPause: (on) => {
          rt?.director.setPaused(on);
          api.setStoreLook(id, null, on).catch(fail);
        },
      });
      clear(head);
      head.append(bar.el);
      if (rt)
        bar.paintPause(rt.director.hasAutoplay(), !!look?.paused);
      clear(legal);
      const line = legalLine(server);
      if (line)
        legal.appendChild(line);
      render();
    }
    catch (e) {
      if (await showDisconnected(root, id, e, rebuild))
        return;
      clear(body);
      clear(head);
      head.append(h("header", { class: "framebar" }, h("div", { class: "framebar-id" }, h("span", { class: "framebar-name" }, t("store.title")))));
      body.appendChild(errorState(e, rebuild, t("store.loadFailed")));
    }
  };
  root.append(head, wrap, legal);
  body.replaceChildren(spinner(t("store.connecting")));
  load();
}
