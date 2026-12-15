// Product page: one main button (Install, progress, Launch/Open, Update) with a
// “…” menu for everything else; age plaque in the metadata strip (B4).
import { jobFor, onJobs } from "../jobs.js";
import { api, errorCode, errorDetail } from "../api.js";
import { clear, h, setAccent, svgIcon } from "../shared/dom.js";
import { bytes, date, relative } from "../shared/format.js";
import { t } from "../shared/i18n/index.js";
import { back as goBack, canGoBack, go } from "../shared/nav.js";
import { confirmExternal, dialog, fail, toast } from "../ui.js";
import { errorState, iconButton, itemTile, serverLabel, spinner, trustMark } from "../widgets.js";
import { changelogSection, factList, productView } from "../shared/product-view.js";
import { ratingSection } from "../shared/rating-view.js";
import { reviewsSection } from "../community.js";
import { menuItems, openFlow } from "./library.js";
import { justClosedBy, openMenu } from "../shared/menu.js";
import { cardAction, loadLook, prepareStage, showDisconnected } from "./store.js";
import { storeCard } from "../shared/store-view.js";
import { framebar, legalLine, setDesign } from "../frame.js";
import { itemAction } from "../action.js";
import { actionButton } from "../shared/action.js";
import { buyFlow } from "./legal.js";
import { tip } from "../shared/tip.js";
import { connectionGrace } from "../grace.js";

/** Stops the connection watch of the previous page load. */
let stopGrace = null;

/// Required or security update before launch: main button “Update and launch”,
/// “Launch without update” only after a warning and if the policy shows it.
async function needsUpdateFlow(id, item, name, d) {
  const buttons = [{ label: t("upd.now"), value: "update", kind: "primary" }];
  if (d.can_start_outdated)
    buttons.unshift({ label: t("upd.outdated"), value: "outdated" });
  const choice = await dialog(t(d.security ? "upd.title.security" : "upd.title.required"), [
    h("p", null, t(d.security ? "upd.text.security" : "upd.text.required", { name, version: d.version })),
    d.security ? h("div", { class: "note note-warn" }, svgIcon("warning"), h("span", null, t("upd.warn"))) : null,
    h("p", { class: "text-muted text-s" }, t("upd.hint")),
  ].filter(Boolean), buttons);
  if (choice === "update") {
    await api.update(id, item, true).then(() => toast(t("upd.queued", { name, version: d.version }), "info"), fail);
  }
  else if (choice === "outdated") {
    await api.launch(id, item, true, true).then(() => toast(t("upd.launchedOutdated", { name }), "info"), fail);
  }
}

export async function launchFlow(id, item, name, launchId = null) {
  try {
    await api.launch(id, item, false, false, launchId);
    toast(t("launch.done", { name }), "ok");
  }
  catch (e) {
    const d = errorDetail(e);
    if (errorCode(e) === "needs_update" && d && d.kind === "needs_update") {
      await needsUpdateFlow(id, item, name, d);
      return;
    }
    fail(e);
  }
}

/** Components that the selection needs too (`requires`, also hidden ones). */
export function withRequires(cv, sel) {
  const by = new Map(cv.components.map((c) => [c.id, c]));
  const out = new Set(sel);
  const todo = [...sel];
  while (todo.length)
    for (const r of by.get(todo.pop())?.requires ?? [])
      if (!out.has(r)) {
        out.add(r);
        todo.push(r);
      }
  return out;
}

/** Bytes on disk and to download for a selection (base always included). */
export function selectionSize(cv, sel) {
  const all = withRequires(cv, sel);
  let disk = cv.base_size;
  let download = cv.base_download;
  for (const c of cv.components)
    if (all.has(c.id)) {
      disk += c.size;
      download += c.download_size;
    }
  return { disk, download, all };
}

/**
 * Component list (install sheet and “Manage…”): check boxes, groups as a sub-heading,
 * radio buttons for “exactly one”, sizes right in tabular figures; a component that
 * another needs is checked and locked with it. Returns the list and a getter.
 */
export function componentList(cv, selected, onChange) {
  const sel = new Set(selected.filter((x) => cv.components.some((c) => c.id === x && !c.hidden)));
  const list = h("div", { class: "comp-list", role: "group", ariaLabel: t("comp.title") });
  const inputs = new Map();
  const paint = () => {
    const forced = withRequires(cv, sel);
    for (const [id, input] of inputs) {
      const needed = forced.has(id) && !sel.has(id);
      input.checked = sel.has(id) || needed;
      input.disabled = needed;
      input.closest(".comp-row")?.classList.toggle("is-required", needed);
    }
    onChange?.(new Set(sel));
  };
  const row = (c, group) => {
    const radio = group?.one;
    const input = h("input", { type: radio ? "radio" : "checkbox", name: radio ? `grp-${group.id}` : undefined, attrs: { "data-component": c.id } });
    input.addEventListener("change", () => {
      if (radio)
        cv.components.filter((x) => x.group === group.id).forEach((x) => sel.delete(x.id));
      if (input.checked)
        sel.add(c.id);
      else
        sel.delete(c.id);
      paint();
    });
    inputs.set(c.id, input);
    return h("label", { class: `comp-row${group ? " comp-in-group" : ""}` }, input,
      h("span", { class: "comp-name ellipsis", title: c.label }, c.label),
      h("span", { class: "comp-size num" }, bytes(c.size)));
  };
  const visible = cv.components.filter((c) => !c.hidden);
  const done = new Set();
  for (const c of visible) {
    if (done.has(c.id))
      continue;
    const group = c.group ? cv.groups.find((g) => g.id === c.group) : null;
    if (group) {
      list.appendChild(h("div", { class: "comp-group" }, group.label));
      for (const m of visible.filter((x) => x.group === group.id)) {
        list.appendChild(row(m, group));
        done.add(m.id);
      }
    }
    else {
      list.appendChild(row(c, null));
      done.add(c.id);
    }
  }
  paint();
  return { el: list, selection: () => [...sel] };
}

/// Install sheet for items with components: choose, see sizes, install.
async function componentSheet(cv, name) {
  const total = h("div", { class: "comp-total" });
  const paintTotal = (sel) => {
    const s = selectionSize(cv, sel);
    total.replaceChildren(
      h("span", null, t("comp.download", { size: bytes(s.download) })),
      h("span", null, t("comp.disk", { size: bytes(s.disk) })),
      cv.free_space !== null && cv.free_space !== undefined ? h("span", { class: s.disk > cv.free_space ? "text-danger" : "" }, t("comp.free", { size: bytes(cv.free_space) })) : null);
  };
  const list = componentList(cv, cv.selected, paintTotal);
  const ok = await dialog(t("comp.installTitle", { name }), [
    list.el,
    total,
    h("p", { class: "comp-where" }, h("span", { class: "text-muted" }, t("comp.location")), h("code", { class: "path ellipsis", title: cv.location }, cv.location)),
  ], [{ label: t("act.install"), value: "install", kind: "primary", action: "install-confirm" }], { cls: "dialog-sheet" });
  return ok ? list.selection() : null;
}

/// Driver (step kernel_driver, A7): the client always warns before installing.
/// Items with components first show the install sheet.
export async function installFlow(id, item, name, licenseKey, onSheet = null) {
  let components = null;
  const cv = await api.componentsView(id, item).catch(() => null);
  if (cv && cv.components.some((c) => !c.hidden)) {
    onSheet?.();
    components = await componentSheet(cv, name);
    if (!components)
      return null;
  }
  try {
    return await api.install(id, item, name, licenseKey, false, components);
  }
  catch (e) {
    if (errorCode(e) !== "confirm_kernel_driver")
      throw e;
    const ok = await dialog(t("drv.title"), [
      h("p", null, t("drv.text", { name })),
      h("p", null, t("drv.fix")),
    ], [{ label: t("drv.confirm"), value: "yes", kind: "danger" }], { focusCancel: true, tone: "danger" });
    if (!ok)
      return null;
    return api.install(id, item, name, licenseKey, true, components);
  }
}

/// Cancel removes what was downloaded; ask first when a lot is already there.
export async function cancelJob(j) {
  const ok = j.bytes_done < 50_000_000 || await dialog(t("dl.cancelTitle", { name: j.name }), [h("p", null, t("dl.cancelText", { size: bytes(j.bytes_done) }))], [{ label: t("dl.cancelConfirm"), value: "yes", kind: "danger" }], { tone: "danger", focusCancel: true, cancelLabel: t("dl.keepDownloading") });
  if (ok)
    await api.downloadAction(j.job_id, "cancel").catch(fail);
}

/// Menu items while a job runs: pause or resume, Downloads, cancel.
export function jobMenuItems(j) {
  const paused = j.state === "paused";
  return [
    { label: paused ? t("job.resume") : t("dl.pause"), icon: paused ? "play" : "pause", disabled: !!j.stopping, onSelect: () => api.downloadAction(j.job_id, paused ? "resume" : "pause").catch(fail) },
    { label: t("job.toDownloads"), icon: "downloads", onSelect: () => go({ page: "downloads" }) },
    "separator",
    { label: t("dl.cancelDots"), icon: "close", danger: true, disabled: !!j.stopping, onSelect: () => cancelJob(j) },
  ];
}

/// “…” next to the main button; the items are built when it opens.
export function moreButton(name, items) {
  const more = h("button", { class: "btn btn-more", title: t("act.more"), ariaLabel: t("act.menuFor", { name }), attrs: { "aria-haspopup": "menu", "aria-expanded": "false", "data-action": "more" } }, svgIcon("more"));
  more.addEventListener("click", () => {
    if (justClosedBy(more))
      return;
    const list = items();
    if (list.length)
      openMenu({ items: list, label: t("act.menuFor", { name }), anchor: more });
  });
  return more;
}

/**
 * Product page from the library without a connection: only what is known locally
 * about the installed item, marked as offline; no purchase or install.
 * @param {import("../shared/types").InstalledView} iv
 */
function installedOffline(root, iv, back, retry) {
  clear(root);
  if (iv.accent)
    setAccent(root, iv.accent);
  const id = iv.server_id;
  const item = iv.item_id;
  const reconnect = iconButton("refresh", t("off.reconnect"), async () => {
    reconnect.disabled = true;
    reconnect.classList.add("is-busy");
    await retry();
  }, "btn btn-quiet btn-sm");
  const state = h("div", { class: "source source-offline", role: "status", title: iv.last_connected ? t("prod.offlineSince", { when: relative(iv.last_connected) }) : t("prod.offline") },
    svgIcon("cloud-off"), h("span", { class: "source-text" }, t("prod.offlineBadge")), reconnect);
  const a = actionButton({ progressLabel: t("dl.progress", { name: iv.name }) });
  a.set(iv.launchable
    ? { label: iv.game ? t("act.play") : t("act.open"), filled: true, onClick: () => launchFlow(id, item, iv.name), action: "launch" }
    : { label: t("act.open"), filled: true, onClick: () => openFlow(id, item, iv.name), action: "open" });
  const more = moreButton(iv.name, () => [
    { label: t("act.reveal"), icon: "folder", onSelect: () => api.revealInstallDir(id, item).catch(fail) },
    { label: t("nav.library"), icon: "library", onSelect: () => go({ page: "library" }) },
  ]);
  root.append(
    h("div", { class: "page-tools product-tools" }, back, h("span", { class: "grow" }), state),
    h("article", { class: "product" },
      h("header", { class: "product-head" },
        itemTile({ serverId: id, hash: iv.icon, name: iv.name, color: iv.accent?.color ?? null, size: "l" }),
        h("div", { class: "product-names" },
          h("h1", { class: "ellipsis-2", title: iv.name }, iv.name),
          h("p", { class: "product-by" }, h("span", null, iv.server_name))),
        h("div", { class: "product-action" }, h("div", { class: "act-wrap" }, a.el, more))),
      h("div", { class: "product-body" },
        iv.changelog.length ? changelogSection(id, iv.version, iv.changelog, "prod.whatsNew") : null,
        h("section", { class: "section" }, h("h2", { class: "section-title" }, t("prod.details")), factList([
          [t("prod.f.server"), iv.server_name],
          [t("prod.f.address"), iv.origin, "path"],
          [t("prod.f.version"), iv.version],
          [t("prod.f.channel"), iv.channel],
          [t("prod.f.installed"), iv.installed_at ? date(iv.installed_at) : null],
          [t("prod.f.location"), iv.install_dir, "path"],
        ])))));
}

/**
 * @param {string} from `store`, `library` or `start` (start view of a single-title
 *   store: no back arrow; `extra.allItems` adds “All items” to the frame bar).
 * @param {{ allItems?: boolean }} extra
 */
export function productPage(root, id, item, from = "store", extra = {}) {
  root.appendChild(spinner());
  const back = from === "start" ? null : iconButton("back", t("common.back"), () => (canGoBack() ? goBack() : go({ page: "store", id })), "btn btn-quiet back", true);
  let rt = null;
  const render = async (p) => {
    const c = p.card;
    const [all, look, servers] = await Promise.all([
      api.library().catch(() => []),
      loadLook(id),
      api.servers().catch(() => []),
    ]);
    const libs = new Map(all.filter((l) => l.server_id === id).map((l) => [l.item_id, l]));
    const lib = c.installed ? libs.get(item) ?? null : null;
    const rel = p.relations;
    const server = servers.find((s) => s.id === id) ?? null;
    clear(root);
    root.classList.add("page-frame");
    setAccent(root, p.accent);
    const needsLicense = c.access === "purchase" && !!p.external_purchase;
    const license = needsLicense && !c.installed ? h("input", { class: "input", type: "text", placeholder: t("prod.license"), ariaLabel: t("prod.license") }) : null;
    const offered = !c.installed && p.installable;
    // Buying in the client (commerce): one main button “Buy” while not owned.
    const sellable = !c.installed && !p.installable && p.offers.length > 0 && !p.not_in_country && !p.purchase_blocked;
    let action = offered || c.installed || jobFor(id, item)
      ? itemAction({ card: c, lib, installable: p.installable, license: () => (license && license.value ? license.value : null), onChanged: load })
      : null;
    if (!action && sellable) {
      const buy = actionButton({ progressLabel: t("act.buy") });
      buy.set({ label: t("act.buy"), filled: true, action: "buy", onClick: () => buyFlow(id, p.offers[0], c.name, load) });
      action = { el: buy.el };
    }
    // An add-on needs its base first (A7 `extends`): the main button leads there.
    if (rel.base && !rel.base_installed && !c.installed && !jobFor(id, item)) {
      const first = actionButton({ progressLabel: t("act.install") });
      const base = rel.base;
      first.set({ label: t("prod.installBaseFirst", { name: base.name }), filled: true, action: "base-first", onClick: () => go({ page: "product", id, item: base.item_id }) });
      action = { el: first.el };
    }
    const blockedNote = p.purchase_blocked && !c.installed
      ? h("p", { class: "act-note" }, t(`prod.block.${p.purchase_blocked}`), p.purchase_basis ? tip(p.purchase_basis) : null)
      : null;
    const demo = rel.demo ? { label: t("prod.tryDemo"), icon: "play", onSelect: () => go({ page: "product", id, item: rel.demo }) } : null;
    const more = moreButton(c.name, () => {
      const j = jobFor(id, item);
      if (j)
        return jobMenuItems(j);
      const now = lib;
      const items = now ? menuItems(now, load).filter((x) => x === "separator" || x.label !== t("act.product")) : [];
      return demo ? [demo, ...(items.length ? ["separator", ...items] : [])] : items;
    });
    const below = [
      license,
      !action && !blockedNote && !p.not_in_country ? h("p", { class: "act-note" }, p.blocked_reason ? t("prod.notInstallableBecause", { reason: p.blocked_reason }) : t("prod.notInstallable")) : null,
      blockedNote,
      p.external_purchase && !c.installed && !p.purchase_blocked
        ? h("button", { class: "link-btn", onClick: () => confirmExternal(p.external_purchase[0]) }, t("prod.buyAt", { host: p.external_purchase[1] }), svgIcon("external"))
        : null,
    ];
    rt?.destroy();
    let bar = null;
    const stage = h("div", { class: "stage" });
    const content = h("div", { class: "stage-content" });
    const wrap = h("div", { class: "stage-wrap" }, stage);
    root.append(h("div"), wrap);
    rt = prepareStage(stage, id, look, (running, paused) => bar?.paintPause(running, paused));
    stopGrace?.();
    stopGrace = connectionGrace(root, id, () => load());
    if (rt) {
      rt.page(stage);
      stage.dataset.lkMotion = rt.level;
    }
    stage.appendChild(content);
    const open = (x) => go({ page: "product", id, item: x.item_id });
    // Ratings: re-render only the section after rating (keeps scroll and focus).
    const ratings = {
      rate: (v) => api.feedbackRate(id, item, v).then((r) => {
        p.rating = r;
        const old = content.querySelector("[data-section=ratings]");
        const next = ratingSection(r, ratings, rt ? " guard" : "");
        if (old && next)
          old.replaceWith(next);
      }, fail),
      load: () => api.feedbackLoad(id, item).then((r) => {
        p.rating = r;
        const old = content.querySelector("[data-section=ratings]");
        const next = ratingSection(r, ratings, rt ? " guard" : "");
        if (old && next)
          old.replaceWith(next);
      }, fail),
      signIn: () => api.login(id, false).then(() => {
        document.dispatchEvent(new Event("fsip-servers"));
        load();
      }, fail),
    };
    content.append(...productView(p, {
      lib,
      rt,
      lookAsset: (key) => api.lookAsset(id, key),
      news: {
        open: (x) => go({ page: "post", id, feed: x.feed, post: x.id }),
        all: (feed) => go({ page: "news", id, feed, item }),
      },
      ratings,
      action: action ? h("div", { class: "act-wrap" }, action.el, c.installed || jobFor(id, item) || demo ? more : null) : null,
      below,
      rel: {
        open,
        // Add-ons install into the base: offered only when the base is installed.
        pill: (x, role) => {
          const l = libs.get(x.item_id) ?? null;
          // An installed add-on without a start entry: nothing to launch, only its state.
          if (l && role === "addon" && !l.launchable && l.state === "installed") {
            const done = actionButton({ size: "s", progressLabel: x.name });
            done.set({ label: t("lib.state.installed"), quiet: true, disabled: true });
            return done.el;
          }
          return cardAction(x, l, "s", role !== "addon" || c.installed).el;
        },
        tiles: (cards) => h("div", { class: "card-row-scroll", role: "list" }, ...cards.map((x) => {
          const el = storeCard(x, { rt: null, libs, open, action: cardAction, color: p.accent.color });
          el.setAttribute("role", "listitem");
          return el;
        })),
      },
    }));
    // Bundle (collection): after the purchase one button queues every contained item.
    const missing = (rel.contains ?? []).filter((x) => !x.installed && x.runs_here && x.kind_supported && !jobFor(id, x.item_id));
    if (c.kind === "collection" && !sellable && missing.length > 1) {
      const sec = content.querySelector("[data-rel=contains] .section-title");
      sec?.after(h("button", { class: "btn btn-sm rel-install-all", attrs: { "data-action": "install-all" }, onClick: async (e) => {
        e.currentTarget.disabled = true;
        for (const x of missing)
          await api.install(id, x.item_id, x.name, null).catch(fail);
        toast(t("prod.installAllQueued", { n: String(missing.length) }), "info");
      } }, t("prod.installAll")));
    }
    // Texts from users (stage 2): reviews under the ratings, read without an account.
    if (server) {
      api.communityConfig(id).then((cfg) => {
        if (!cfg || cfg.review_text === "none" || !content.isConnected)
          return;
        const sec = reviewsSection(server, item, cfg, p.rating, ratings.signIn);
        const after = content.querySelector("[data-section=ratings]");
        if (after)
          after.after(sec);
        else
          content.querySelector(".product-body")?.append(sec);
      }, () => undefined);
    }
    bar = framebar({
      server,
      name: server ? serverLabel(server) : "",
      back,
      trust: trustMark(p.release ? t("prod.sealRelease", { version: p.release.version }) : t("prod.sealPage")),
      source: p.source,
      reload: load,
      look,
      onDesign: (on) => setDesign(id, on, load),
      onPause: (on) => {
        rt?.director.setPaused(on);
        api.setStoreLook(id, null, on).catch(fail);
      },
      allItems: extra.allItems ? () => go({ page: "store", id, all: true }) : null,
    });
    root.firstChild?.replaceWith(bar.el);
    if (rt)
      bar.paintPause(rt.director.hasAutoplay(), !!look?.paused);
    const line = legalLine(server);
    if (line)
      root.appendChild(line);
    // The menu appears once a job starts (Pause, Cancel), without a page reload.
    if (action && !c.installed) {
      const wrapAct = action.el.parentElement;
      const sync = () => {
        const want = !!jobFor(id, item);
        if (want && !more.isConnected)
          wrapAct?.appendChild(more);
      };
      onJobs(action.el, sync);
    }
  };
  const load = () => api.product(id, item).then(render, async (e) => {
    const code = errorCode(e);
    // From the library: without a connection show what is known locally.
    if (from === "library" && code === "not_connected") {
      const iv = await api.installedItem(id, item).catch(() => null);
      if (iv) {
        root.classList.remove("page-frame");
        installedOffline(root, iv, back, load);
        return;
      }
    }
    if (await showDisconnected(root, id, e, load)) {
      if (back)
        root.prepend(h("div", { class: "page-tools" }, back));
      return;
    }
    clear(root);
    root.classList.remove("page-frame");
    root.append(h("div", { class: "page-tools" }, back), errorState(e, load, t("prod.loadFailed")));
    if (!back)
      root.firstChild?.remove();
  });
  load();
}
