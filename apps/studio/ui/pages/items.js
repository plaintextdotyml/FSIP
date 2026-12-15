// Contents: list with icon, kind, access, latest release, platforms and markers.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t, tn, tOr } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { itemTile } from "../shared/tiles.js";
import { button, pageHead } from "../form.js";
import { copyText, fail } from "../ui.js";
import { stateBadge } from "./publish.js";

export function itemsPage(root) {
  const list = h("div", { class: "item-list", role: "list" }, h("p", { class: "text-muted" }, t("common.loading")));
  const head = pageHead(t("items.title"), null, button(t("items.new"), "item-new", () => go({ page: "item", id: null }), "primary", "plus"));
  root.append(head, list);
  api.items().then((rows) => {
    clear(list);
    if (!rows.length) {
      list.appendChild(h("div", { class: "state-empty" }, h("span", { class: "state-icon" }, svgIcon("library")), h("h2", null, t("items.empty")), h("p", null, t("items.emptyText")),
        button(t("items.new"), "item-new-empty", () => go({ page: "item", id: null }), "primary", "plus")));
      return;
    }
    list.appendChild(h("div", { class: "item-head", attrs: { "aria-hidden": "true" } }, h("span", null, t("items.col.name")), h("span", null, t("items.col.release")), h("span", null, t("items.col.access")), h("span", null, t("items.col.state"))));
    const pending = rows.filter((r) => r.state !== "published").length;
    if (pending)
      head.querySelector(".page-title")?.append(h("p", { class: "page-sub" }, tn("items.pending", pending), " ", button(t("items.toPublish"), "go-publish", () => go({ page: "publish" }), "quiet sm")));
    for (const r of rows) {
      const state = stateBadge(r.state);
      state.title = t(`state.${r.state}Hint`);
      const missing = [!r.releases ? t("items.noRelease") : null, !r.rated ? t("items.noRating") : null, r.no_icon ? t("items.noIcon") : null].filter(Boolean);
      const marks = [
        r.markets.length ? h("span", { class: "text-xs text-muted", title: t("items.markets", { list: r.markets.join(", ") }) }, r.markets.join(", ")) : null,
        missing.length ? h("span", { class: "item-warn", title: missing.join(", "), role: "img", ariaLabel: missing.join(", ") }, svgIcon("warning")) : null,
        state,
      ];
      const copy = h("button", { class: "btn btn-quiet btn-icon btn-sm id-copy", type: "button", title: t("items.copyId"), ariaLabel: t("items.copyIdFor", { id: r.id }), attrs: { "data-action": `copy-id-${r.id}` }, onClick: (e) => {
        e.stopPropagation();
        copyText(r.id).catch(fail);
      } }, svgIcon("copy"));
      list.appendChild(h("div", { class: "item-row", role: "listitem", attrs: { "data-action": `item-${r.id}` }, onClick: () => go({ page: "item", id: r.id }) },
        h("span", { class: "item-name" }, itemTile({ serverId: "", hash: r.icon, name: r.name, color: "#2c63d6", size: "s" }),
          h("span", { class: "item-names" }, h("button", { class: "link-btn item-open", type: "button", onClick: (e) => {
            e.stopPropagation();
            go({ page: "item", id: r.id });
          } }, h("strong", null, r.name)), h("span", { class: "item-id" }, h("span", { class: "mono text-xs text-muted selectable" }, r.id), copy))),
        h("span", { title: r.platforms.join(", ") }, r.latest ? r.latest : h("span", { class: "text-muted" }, t("items.none"))),
        h("span", { class: "text-muted" }, tOr(`access.${r.access}`, r.access)),
        h("span", { class: "item-marks" }, ...marks)));
    }
  }, (e) => {
    clear(list);
    fail(e);
  });
}
