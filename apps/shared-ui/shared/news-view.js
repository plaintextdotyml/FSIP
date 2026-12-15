// News of a feed (change 2027-01-J): rows with date, type as text, title and one
// line. Titles are signed texts of the store, always set as text. Shared by the
// product page, the store block `news`, the “All posts” page and the Studio editor.
import { h } from "./dom.js";
import { date } from "./format.js";
import { t, tOr } from "./i18n/index.js";

/** One post as a row (button that opens the post). */
export function postRow(p, open) {
  return h("button", { class: "news-row", attrs: { "data-post": p.id }, onClick: () => open?.(p) },
    h("span", { class: "news-date" }, date(p.published_at)),
    h("span", { class: "news-type" }, tOr(`news.type.${p.kind}`, p.kind)),
    h("span", { class: "news-text" },
      h("span", { class: "news-title ellipsis" }, p.title),
      p.summary ? h("span", { class: "news-summary ellipsis" }, p.summary) : null));
}

/**
 * Section “News” (product page, store block). `o.open(post)` opens a post,
 * `o.all()` the list of all posts; `title` replaces the heading (store block).
 * @param {{ feed: string, posts: any[], more: boolean }} n
 */
export function newsSection(n, o, title = null, guard = "") {
  if (!n || !n.posts.length)
    return null;
  return h("section", { class: `section news-section${guard}`, attrs: { "data-section": "news" } },
    h("div", { class: "section-head" },
      h("h2", { class: "section-title lk-heading" }, title || t("news.title")),
      n.more && o.all ? h("button", { class: "btn btn-quiet btn-sm", attrs: { "data-action": "news-all" }, onClick: () => o.all(n.feed) }, t("news.all")) : null),
    h("div", { class: "news-list", role: "list" }, ...n.posts.map((p) => {
      const r = postRow(p, o.open);
      r.setAttribute("role", "listitem");
      return r;
    })));
}
