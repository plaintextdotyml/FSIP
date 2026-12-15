// Description blocks as DOM (spec §6: no HTML from the server). Texts may carry simple
// inline Markdown (`code`, **bold**, *italic*, links) – see markdown.js.
import { h, setImage, svgIcon } from "./dom.js";
import { inline, plain } from "./markdown.js";
import { asset, openLink } from "./host.js";
import { t } from "./i18n/index.js";

const md = { onLink: (url) => openLink(url) };

/** Text with inline Markdown as children of an element. */
function rich(tag, text, attrs = null) {
  return h(tag, attrs, ...inline(text ?? "", md));
}

/**
 * @param {string} serverId
 * @param {import("./types").TextBlock[]} blocks
 * @param {{ skipTitle?: string, skipLead?: string }} [opts] skips a leading
 *   heading with this text, or the first paragraph if it equals the short text
 */
export function textBlocks(serverId, blocks, opts = {}) {
  const out = h("div", { class: "prose" });
  let leadSeen = false;
  blocks.forEach((b, i) => {
    if (i === 0 && b.kind === "heading" && opts.skipTitle !== undefined && b.text?.trim() === opts.skipTitle.trim())
      return;
    if (b.kind === "paragraph" && !leadSeen) {
      leadSeen = true;
      if (opts.skipLead !== undefined && plain(b.text ?? "").trim() === plain(opts.skipLead).trim())
        return;
    }
    const el = block(serverId, b);
    if (el)
      out.appendChild(el);
  });
  return out;
}

function block(serverId, b) {
  switch (b.kind) {
    case "heading":
      return rich("h3", b.text);
    case "paragraph":
      return rich("p", b.text);
    case "notice":
      return h("div", { class: "note note-info" }, svgIcon("info"), rich("span", b.text));
    case "code":
      return h("pre", { class: "code-block" }, h("code", null, b.text ?? ""));
    case "list":
      return h(b.ordered ? "ol" : "ul", null, ...b.items.map((i) => rich("li", i.join(" "))));
    case "table":
      return h("div", { class: "table-wrap" }, h("table", null, ...b.items.map((r, ri) => h("tr", null, ...r.map((c) => rich(ri === 0 ? "th" : "td", c))))));
    case "link": {
      const url = b.url;
      if (!url)
        return null;
      return h("p", null, h("button", { class: "link-btn", title: url, onClick: () => openLink(url) }, svgIcon("external"), h("span", null, b.text ?? url), h("span", { class: "link-host" }, b.host ?? "")));
    }
    case "image": {
      const img = h("img", { class: "media" });
      img.alt = b.text ?? "";
      img.loading = "lazy";
      const fig = h("figure", { class: "figure is-loading" }, img, b.text ? h("figcaption", null, b.text) : null);
      if (b.asset)
        asset(serverId, b.asset).then((u) => {
          setImage(img, u, b.text ?? "");
          fig.classList.remove("is-loading");
        }, () => fig.classList.add("is-broken"));
      return fig;
    }
    case "video":
      return h("p", { class: "text-muted" }, t("blocks.video", { title: b.text ?? "" }));
    default:
      return h("p", { class: "text-muted" }, t("blocks.unsupported"));
  }
}
