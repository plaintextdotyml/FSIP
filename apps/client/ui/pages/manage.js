// “Manage…” of an installed item (C3 “Components and add-ons”, change 2027-01-J1):
// a page of its own with tabs. Components: the list of the install sheet with the
// current state; changes collect and “Apply” runs them as one job (staging, atomic
// switch, the old choice stays as the previous version). Add-ons: recognised add-ons
// and extras with their state. Files: location, size, verify.
import { api } from "../api.js";
import { clear, h, setAccent } from "../shared/dom.js";
import { bytes } from "../shared/format.js";
import { t, tn } from "../shared/i18n/index.js";
import { back as goBack, canGoBack, go } from "../shared/nav.js";
import { fail, toast } from "../ui.js";
import { empty, errorState, iconButton, itemTile, spinner } from "../widgets.js";
import { setJobs } from "../jobs.js";
import { componentList, selectionSize, withRequires } from "./product.js";
import { cardAction } from "./store.js";
import { openFlow } from "./library.js";

const TABS = [["components", "man.components"], ["addons", "man.addons"], ["files", "man.files"]];

function componentsTab(body, lib, refresh) {
  body.appendChild(spinner());
  api.componentsView(lib.server_id, lib.item_id).then((cv) => {
    clear(body);
    if (!cv.components.some((c) => !c.hidden)) {
      body.appendChild(empty(t("man.noComponents.title"), t("man.noComponents.text"), null, "box"));
      return;
    }
    const before = withRequires(cv, cv.selected);
    const meta = h("span", { class: "man-delta" });
    const apply = h("button", { class: "btn btn-primary", disabled: true, attrs: { "data-action": "apply" } }, t("man.apply"));
    let chosen = [...cv.selected];
    const paint = (sel) => {
      chosen = [...sel];
      const now = selectionSize(cv, sel).all;
      let download = 0;
      let frees = 0;
      for (const c of cv.components) {
        if (now.has(c.id) && !before.has(c.id))
          download += c.download_size;
        if (!now.has(c.id) && before.has(c.id))
          frees += c.size;
      }
      const changed = download > 0 || frees > 0 || [...now].some((x) => !before.has(x)) || [...before].some((x) => !now.has(x));
      apply.disabled = !changed;
      meta.textContent = !changed ? "" : download && frees ? t("man.deltaBoth", { download: bytes(download), frees: bytes(frees) }) : download ? t("man.deltaDownload", { download: bytes(download) }) : t("man.deltaFrees", { frees: bytes(frees) });
    };
    const list = componentList(cv, cv.selected, paint);
    apply.addEventListener("click", async () => {
      apply.disabled = true;
      try {
        await api.changeComponents(lib.server_id, lib.item_id, chosen);
        toast(t("man.queued", { name: lib.name }), "info");
        setJobs(await api.downloads());
        refresh();
      }
      catch (e) {
        fail(e);
        apply.disabled = false;
      }
    });
    body.append(list.el, h("div", { class: "man-foot" }, meta, apply));
  }, (e) => {
    clear(body);
    body.appendChild(errorState(e, refresh, t("man.loadFailed")));
  });
}

function addonsTab(body, lib) {
  body.appendChild(spinner());
  Promise.all([api.product(lib.server_id, lib.item_id), api.library().catch(() => [])]).then(([p, all]) => {
    clear(body);
    const libs = new Map(all.filter((l) => l.server_id === lib.server_id).map((l) => [l.item_id, l]));
    const rows = [...p.relations.addons.map((c) => [c, "addon"]), ...p.relations.extras.map((c) => [c, "extra"])];
    if (!rows.length) {
      body.appendChild(empty(t("man.noAddons.title"), t("man.noAddons.text"), null, "box"));
      return;
    }
    body.appendChild(h("div", { class: "rel-list", role: "list" }, ...rows.map(([c, role]) => h("div", { class: "rel-row", attrs: { role: "listitem", "data-item": c.item_id } },
      h("button", { class: "rel-open", onClick: () => go({ page: "product", id: lib.server_id, item: c.item_id }), ariaLabel: c.name },
        itemTile({ serverId: c.server_id, hash: c.icon, name: c.name, size: "s", kind: c.kind }),
        h("span", { class: "rel-text" }, h("span", { class: "rel-name ellipsis" }, c.name), h("span", { class: "rel-summary ellipsis" }, role === "addon" ? t("man.kind.addon") : t("man.kind.extra")))),
      h("span", { class: "rel-act" }, cardAction(c, libs.get(c.item_id) ?? null, "s").el)))));
  }, (e) => {
    clear(body);
    body.appendChild(errorState(e, () => addonsTab(body, lib), t("man.addonsOffline")));
  });
}

function filesTab(body, lib, refresh) {
  const where = h("button", { class: "link-btn path ellipsis", title: lib.install_dir, onClick: () => api.revealInstallDir(lib.server_id, lib.item_id).catch(fail) }, lib.install_dir);
  const verify = iconButton("shield", t("man.verify"), async () => {
    verify.disabled = true;
    try {
      const n = await api.repair(lib.server_id, lib.item_id);
      toast(n ? tn("lib.repaired", n) : t("lib.repairOk"), "ok");
    }
    catch (e) {
      fail(e);
    }
    verify.disabled = false;
    refresh();
  }, "btn");
  const open = lib.launchable ? null : iconButton("open", t("man.openFile"), () => openFlow(lib.server_id, lib.item_id, lib.name), "btn");
  body.append(
    h("dl", { class: "kv" },
      h("dt", null, t("prod.f.location")), h("dd", null, where),
      h("dt", null, t("man.onDisk")), h("dd", { class: "num" }, bytes(lib.size)),
      h("dt", null, t("prod.f.version")), h("dd", null, lib.version)),
    h("div", { class: "actions" }, verify, open));
}

/**
 * @param {string} id Server
 * @param {string} item Item
 * @param {string} tab `components`, `addons`, `files`
 */
export function managePage(root, id, item, tab) {
  root.appendChild(spinner());
  const load = () => api.library().then((all) => {
    const lib = all.find((l) => l.server_id === id && l.item_id === item);
    clear(root);
    const back = iconButton("back", t("common.back"), () => (canGoBack() ? goBack() : go({ page: "library" })), "btn btn-quiet back", true);
    if (!lib) {
      root.append(h("div", { class: "page-tools" }, back), empty(t("man.gone.title"), t("man.gone.text"), null, "library"));
      return;
    }
    if (lib.accent)
      setAccent(root, lib.accent);
    const tabs = h("div", { class: "tabs", role: "tablist", ariaLabel: t("man.tabs") });
    const body = h("div", { class: "man-body", role: "tabpanel" });
    const show = (key) => {
      tab = key;
      tabs.querySelectorAll(".tab").forEach((b) => b.setAttribute("aria-selected", String(b.dataset.tab === key)));
      clear(body);
      if (key === "components")
        componentsTab(body, lib, load);
      else if (key === "addons")
        addonsTab(body, lib);
      else
        filesTab(body, lib, load);
    };
    for (const [key, label] of TABS)
      tabs.appendChild(h("button", { class: "tab", role: "tab", attrs: { "data-tab": key, "aria-selected": String(key === tab) }, onClick: () => show(key) }, t(label)));
    root.append(
      h("div", { class: "page-tools" }, back),
      h("header", { class: "man-head" },
        itemTile({ serverId: id, hash: lib.icon, name: lib.name, color: lib.accent?.color ?? null, size: "m" }),
        h("div", { class: "man-names" }, h("h1", { class: "ellipsis" }, lib.name), h("p", { class: "text-muted" }, lib.server_name))),
      tabs,
      body);
    show(TABS.some(([k]) => k === tab) ? tab : "components");
  }, (e) => {
    clear(root);
    root.appendChild(errorState(e, load, t("man.loadFailed")));
  });
  load();
}

