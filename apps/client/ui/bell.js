// Notifications (C6, change 2027-01-J): one bell in the frame (sidebar head), a list
// over all stores in the client's own look. Every entry has a type; the text is built
// here. Store text appears only as the title of a signed post, with the store name
// in front. Targets are views of the client, never addresses.
import { api } from "./api.js";
import { h, svgIcon } from "./shared/dom.js";
import { date, relative } from "./shared/format.js";
import { t, tn } from "./shared/i18n/index.js";
import { closeMenu } from "./shared/menu.js";
import { go } from "./shared/nav.js";
import { decisionsDialog } from "./community.js";
import { listen } from "./shared/tauri.js";

const CLASS_ICON = { security: "shield", updates: "update", downloads: "downloads", access: "key", news: "news" };

/** Sentence of an entry (client words; only a post title comes from a store). */
export function noticeText(n) {
  const p = { item: n.item_name ?? n.item ?? "", store: n.store ?? "", title: n.title ?? "", date: n.date ? date(n.date) : "" };
  switch (n.kind) {
    case "updates.installed":
      return (n.count ?? 1) > 1 ? tn("ntf.updatesMany", n.count) : t("ntf.updated", p);
    case "news.many":
      return t("ntf.newsMany", { n: n.count ?? 2, store: p.store });
    default:
      return t(`ntf.${n.kind}`, p);
  }
}

function targetRoute(x) {
  switch (x?.to) {
    case "library":
      return { page: "library" };
    case "product":
      return { page: "product", id: x.server, item: x.item };
    case "post":
      return { page: "post", id: x.server, feed: x.feed, post: x.post };
    case "feed":
      return { page: "news", id: x.server, feed: x.feed };
    case "store":
      return { page: "store", id: x.server };
    case "downloads":
      return { page: "downloads" };
    default:
      return { page: "servers" };
  }
}

/**
 * The bell: a button with a dot (filled) or a square (security) for unread entries,
 * no counter. Returns the element; the popover opens below it.
 */
export function bell() {
  const dot = h("span", { class: "bell-dot", attrs: { hidden: true, "aria-hidden": "true" } });
  const btn = h("button", { class: "btn btn-quiet btn-sm btn-icon bell", title: t("ntf.title"), ariaLabel: t("ntf.title"), attrs: { "aria-haspopup": "dialog", "aria-expanded": "false", "data-action": "bell" } }, svgIcon("bell"), dot);
  let pop = null;
  const paint = (v) => {
    dot.hidden = !v.unread;
    dot.classList.toggle("bell-dot-security", !!v.security_unread);
    btn.setAttribute("aria-label", v.unread ? t("ntf.titleUnread") : t("ntf.title"));
  };
  const refresh = () => api.notices().then(paint, () => undefined);
  const close = () => {
    pop?.remove();
    pop = null;
    btn.setAttribute("aria-expanded", "false");
    document.removeEventListener("pointerdown", outside, true);
  };
  const outside = (e) => {
    if (pop && !pop.contains(e.target) && !btn.contains(e.target))
      close();
  };
  async function open() {
    closeMenu(false);
    const v = await api.notices();
    paint(v);
    pop = h("div", { class: "bell-pop", role: "dialog", ariaLabel: t("ntf.title"), attrs: { tabindex: "-1" }, onKeydown: (e) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        close();
        btn.focus();
      }
    } });
    const list = h("div", { class: "bell-list", role: "list" });
    const head = h("div", { class: "bell-head" },
      h("h2", null, t("ntf.title")),
      h("span", { class: "bell-head-actions" },
        v.unread ? h("button", { class: "btn btn-quiet btn-sm", attrs: { "data-action": "bell-read-all" }, onClick: async () => {
          paint(await api.noticesRead(null));
          list.querySelectorAll(".bell-row.is-unread").forEach((r) => r.classList.remove("is-unread"));
        } }, t("ntf.markAll")) : null,
        h("button", { class: "btn btn-quiet btn-sm btn-icon", title: t("ntf.settings"), ariaLabel: t("ntf.settings"), attrs: { "data-action": "bell-settings" }, onClick: () => {
          close();
          go({ page: "settings", section: "notifications" });
        } }, svgIcon("settings"))));
    if (!v.items.length)
      list.append(h("div", { class: "bell-empty" }, svgIcon("bell"), h("span", null, t("ntf.empty"))));
    for (const n of v.items) {
      const plate = h("span", { class: `bell-plate bell-plate-${n.class}`, attrs: { "aria-hidden": "true" } }, svgIcon(CLASS_ICON[n.class] ?? "info"));
      list.append(h("button", { class: `bell-row${n.read ? "" : " is-unread"}`, role: "listitem", attrs: { "data-kind": n.kind }, onClick: async () => {
        close();
        await api.noticesRead(n.id).then(paint, () => undefined);
        if (n.target?.to === "decisions") {
          const s = (await api.servers().catch(() => [])).find((x) => x.id === n.target.server);
          if (s)
            decisionsDialog(s);
          return;
        }
        go(targetRoute(n.target));
      } },
      h("span", { class: "bell-unread", attrs: { "aria-hidden": "true" } }),
      plate,
      h("span", { class: "bell-text" },
        h("span", { class: "bell-sentence" }, noticeText(n)),
        h("span", { class: "bell-meta" }, n.store ? h("span", { class: "ellipsis" }, n.store) : h("span", null, t("app.name")), h("span", null, relative(n.created))))));
    }
    pop.append(head, list);
    document.body.appendChild(pop);
    const r = btn.getBoundingClientRect();
    pop.style.left = `${Math.round(Math.min(r.left, window.innerWidth - 376))}px`;
    pop.style.top = `${Math.round(r.bottom + 6)}px`;
    btn.setAttribute("aria-expanded", "true");
    document.addEventListener("pointerdown", outside, true);
    pop.focus();
  }
  btn.addEventListener("click", () => (pop ? close() : open()));
  document.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && e.key.toLowerCase() === "n") {
      e.preventDefault();
      if (pop)
        close();
      else
        open();
    }
  });
  listen("core:notice", (e) => {
    const n = e.payload;
    refresh();
    // System notification only behind the switch (core decides), sender is the client.
    if (n.os && !(n.class === "downloads" && document.hasFocus()))
      api.systemNotify(n.store || t("app.name"), noticeText(n)).catch(() => undefined);
  });
  listen("core:notice-lagged", () => refresh());
  refresh();
  return btn;
}
