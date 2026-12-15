// News pages (change 2027-01-J): all posts of a feed and one post. Both stand on the
// stage of the store with the frame bar of the client; texts of the store are text.
import { api } from "../api.js";
import { subpageBar } from "../frame.js";
import { clear, h, setImage } from "../shared/dom.js";
import { date } from "../shared/format.js";
import { t, tOr } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { textBlocks } from "../shared/blocks.js";
import { postRow } from "../shared/news-view.js";
import { errorState, spinner } from "../widgets.js";
import { showDisconnected } from "./store.js";
import { commentsSection } from "../community.js";
import { fail } from "../ui.js";



/** All posts of a feed (`item`: only those about this item). */
export function newsPage(root, id, feed, item = null) {
  root.appendChild(spinner());
  const load = () => api.newsFeed(id, feed, item).then((n) => {
    clear(root);
    const list = h("div", { class: "news-list", role: "list" }, ...n.posts.map((x) => {
      const r = postRow(x, (p) => go({ page: "post", id, feed: p.feed, post: p.id }));
      r.setAttribute("role", "listitem");
      return r;
    }));
    root.classList.add("page-frame", "page-sub");
    root.append(subpageBar(id, load),
      h("header", { class: "page-head" }, h("div", { class: "page-title" }, h("h1", null, t("news.title")))),
      n.posts.length ? list : h("p", { class: "text-muted" }, t("news.empty")));
  }, async (e) => {
    if (await showDisconnected(root, id, e, load))
      return;
    clear(root);
    root.append(errorState(e, load, t("news.loadFailed")));
  });
  load();
}

/** One post: title, date and type, cover image, blocks; a way to its item. */
export function postPage(root, id, feed, post) {
  root.appendChild(spinner());
  const load = () => api.post(id, feed, post).then(async (x) => {
    clear(root);
    const r = x.row;
    const cover = r.cover ? h("img", { class: "post-cover", attrs: { decoding: "async" } }) : null;
    if (cover && r.cover)
      api.asset(id, r.cover[0]).then((u) => setImage(cover, u, r.cover[1]), () => cover.remove());
    const meta = h("p", { class: "post-meta" },
      h("span", null, date(r.published_at)),
      h("span", null, tOr(`news.type.${r.kind}`, r.kind)),
      x.author ? h("span", null, x.author) : null,
      x.updated_at ? h("span", { title: date(x.updated_at) }, t("news.edited")) : null);
    const item = r.item ? h("button", { class: "btn btn-sm", attrs: { "data-action": "post-item" }, onClick: () => go({ page: "product", id, item: r.item }) }, t("news.openItem")) : null;
    root.classList.add("page-frame", "page-sub");
    root.append(subpageBar(id, load),
      h("article", { class: "post-page" },
        h("h1", null, r.title),
        meta,
        cover,
        textBlocks(id, x.blocks),
        item ? h("div", { class: "post-foot" }, item) : null,
        h("p", { class: "text-s text-muted post-feed" }, h("button", { class: "link-btn", onClick: () => go({ page: "news", id, feed }) }, t("news.moreFrom", { feed: x.feed_name })))));
    // Comments under the post (stage 2), only when the store turned them on.
    const [cfg, servers] = await Promise.all([api.communityConfig(id).catch(() => null), api.servers().catch(() => [])]);
    const server = servers.find((s) => s.id === id);
    if (cfg?.post_comments && server && root.isConnected) {
      const signIn = () => api.login(id, false).then(() => { document.dispatchEvent(new Event("fsip-servers")); load(); }, fail);
      root.querySelector(".post-page")?.append(commentsSection(server, feed, post, cfg, signIn));
    }
  }, async (e) => {
    if (await showDisconnected(root, id, e, load))
      return;
    clear(root);
    root.append(errorState(e, load, t("news.loadFailed")));
  });
  load();
}
