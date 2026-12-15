// Item editor → Posts (items of kind `feed`): the list the client shows under
// “News”, and an editor for one post with Markdown (same subset as descriptions),
// pictures with alternative text, a cover, the item and release it is about, and how
// clients may point at it. Posts are signed with the next publish.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t, tOr } from "../shared/i18n/index.js";
import { postRow } from "../shared/news-view.js";
import { tip } from "../shared/tip.js";
import { busy, button, check, dropZone, field, input, select, textarea } from "../form.js";
import { dialog, fail, toast } from "../ui.js";
import { mdPreview } from "./item.js";

const TYPES = ["news", "devlog", "patch_notes", "event", "sale"];
const NOTIFY = ["none", "list", "alert"];

function blank() {
  return { id: "", kind: "news", title: "", summary: "", body: "", item: "", release: null, notify: "list", has_cover: false, cover_alt: "", starts_at: "", ends_at: "", pinned: false };
}

function day(s) {
  return s ? String(s).slice(0, 10) : "";
}

/** Notify as a radio group with the budget rule behind an (i). */
function notifyGroup(current, onPick) {
  return h("div", { class: "segmented", role: "radiogroup", attrs: { "aria-label": t("posts.notify") } },
    ...NOTIFY.map((v) => h("button", {
      type: "button",
      class: "segment",
      role: "radio",
      attrs: { "aria-checked": String(v === current), "data-action": `post-notify-${v}` },
      onClick: () => onPick(v),
    }, t(`posts.notify.${v}`))));
}

/**
 * Posts panel of a feed item. `items`: rows of the item list (for “About”).
 * @param {HTMLElement} content
 * @param {string} feed
 */
export async function postsPanel(content, feed) {
  const wrap = h("div", { class: "posts" });
  content.append(wrap);
  const items = await api.items().catch(() => []);

  async function list() {
    let rows;
    try {
      rows = await api.posts(feed);
    }
    catch (e) {
      fail(e);
      return;
    }
    clear(wrap);
    const add = button(t("posts.new"), "post-new", () => edit(null), "primary", "plus");
    wrap.append(h("div", { class: "section-head" },
      h("h2", { class: "section-title" }, t("posts.title"), tip(t("posts.titleTip"))), add));
    if (!rows.length) {
      wrap.append(h("p", { class: "text-muted" }, t("posts.none")));
      return;
    }
    wrap.append(h("div", { class: "news-list posts-list", role: "list" }, ...rows.map((p) => {
      const r = postRow(p, () => edit(p.id));
      r.setAttribute("role", "listitem");
      const marks = h("span", { class: "posts-marks" },
        p.pinned ? h("span", { class: "badge" }, t("posts.pinned")) : null,
        p.notify === "alert" ? h("span", { class: "badge" }, svgIcon("bell"), t("posts.notify.alert")) : null);
      r.appendChild(marks);
      return r;
    })));
    wrap.append(h("p", { class: "text-muted text-s" }, t("posts.publishHint")));
  }

  async function edit(id) {
    let f = blank();
    if (id) {
      try {
        f = await api.postForm(feed, id);
      }
      catch (e) {
        fail(e);
        return;
      }
    }
    let notify = f.notify;
    let cover = null;
    clear(wrap);
    const title = input("title", f.title, { maxLength: 120 });
    const summary = input("summary", f.summary, { maxLength: 300 });
    const body = textarea("body", f.body, 14);
    const prev = h("div", { class: "md-side" }, mdPreview(f.body));
    body.addEventListener("input", () => {
      clear(prev);
      prev.appendChild(mdPreview(body.value));
    });
    const kind = select("kind", TYPES.map((k) => [k, tOr(`news.type.${k}`, k)]), f.kind);
    const about = select("item", [["", t("posts.aboutNone")], ...items.filter((r) => r.id !== feed).map((r) => [r.id, r.name])], f.item);
    const release = input("release", f.release == null ? "" : String(f.release), { inputMode: "numeric", placeholder: t("posts.releasePh") });
    const starts = input("starts_at", day(f.starts_at), { type: "date" });
    const ends = input("ends_at", day(f.ends_at), { type: "date" });
    const pinned = check("pinned", t("posts.pin"), f.pinned, t("posts.pinTip"));
    const alt = input("cover_alt", f.cover_alt, { maxLength: 200 });
    const coverState = h("p", { class: "text-muted text-s" }, f.has_cover ? t("posts.coverKept") : t("posts.coverNone"));
    const coverDrop = dropZone(t("posts.coverDrop"), t("posts.coverHint"), async ([path]) => {
      try {
        const c = await api.imageCheck(path, "media");
        if (!c.data_url) {
          toast(t("img.rejected"), "error", tOr(`img.${c.problem}`, c.problem ?? ""));
          return;
        }
        cover = path;
        clear(coverState);
        coverState.append(h("img", { class: "post-cover-thumb", src: c.data_url, alt: "" }), " ", t("posts.coverNew"));
      }
      catch (e) {
        fail(e);
      }
    }, "post-cover");
    const insertImage = button(t("posts.insertImage"), "post-insert-image", async () => {
      try {
        const [path] = await api.pickPaths(false);
        if (!path)
          return;
        const at = body.selectionStart ?? body.value.length;
        const snippet = `\n\n![${t("posts.altPlaceholder")}](${path})\n\n`;
        body.value = body.value.slice(0, at) + snippet + body.value.slice(at);
        body.dispatchEvent(new Event("input"));
        body.focus();
      }
      catch {
        // dialog closed
      }
    }, "sm", "plus");
    const notifyBox = h("div", { class: "field field-wide" });
    // Rebuilds only the radio group (keeps typed text).
    const paintNotify = () => {
      const seg = notifyGroup(notify, (v) => {
        notify = v;
        paintNotify();
      });
      notifyBox.replaceChildren(h("span", { class: "field-label" }, t("posts.notify"), tip(t("posts.notifyTip"))), seg,
        notify === "alert" ? h("p", { class: "field-hint" }, t("posts.alertHint")) : null);
    };
    paintNotify();
    const dates = h("div", { class: "posts-dates" }, field(t("posts.starts"), starts), field(t("posts.ends"), ends));
    const syncDates = () => { dates.hidden = !["event", "sale"].includes(kind.value); };
    kind.addEventListener("change", syncDates);
    syncDates();

    const back = h("button", { class: "btn btn-quiet back", attrs: { "data-action": "posts-back" }, onClick: () => list() }, svgIcon("back"), t("posts.back"));
    const save = button(t("posts.save"), "post-save", () => busy(save, async () => {
      if (cover && !alt.value.trim()) {
        toast(t("posts.altMissing"), "error");
        alt.focus();
        return;
      }
      try {
        const rel = release.value.trim();
        await api.postSave(feed, {
          id: f.id,
          kind: kind.value,
          title: title.value,
          summary: summary.value,
          body: body.value,
          item: about.value || null,
          release: rel ? Number(rel) : null,
          notify,
          cover,
          cover_alt: alt.value,
          starts_at: dates.hidden ? null : starts.value || null,
          ends_at: dates.hidden ? null : ends.value || null,
          pinned: pinned.querySelector("input")?.checked ?? false,
        });
        toast(t("posts.saved"), "ok", t("posts.publishHint"));
        list();
      }
      catch (e) {
        fail(e, wrap);
      }
    }), "primary");
    const remove = id ? button(t("posts.remove"), "post-remove", async () => {
      const ok = await dialog(t("posts.removeTitle"), [h("p", null, t("posts.removeLead"))], [{ label: t("posts.remove"), value: "yes", kind: "danger", action: "post-remove-confirm" }], { tone: "danger", focusCancel: true });
      if (ok !== "yes")
        return;
      try {
        await api.postRemove(feed, id);
        list();
      }
      catch (e) {
        fail(e);
      }
    }, "quiet") : null;

    wrap.append(
      h("div", { class: "page-tools" }, back),
      h("div", { class: "form-grid post-form" },
        field(t("posts.type"), kind),
        field(t("posts.about"), about, t("posts.aboutHint")),
        field(t("posts.titleField"), title, "", true),
        field(t("posts.summary"), summary, t("posts.summaryHint"), true),
        dates,
        field(t("posts.release"), release, t("posts.releaseHint")),
        notifyBox,
        h("div", { class: "field field-wide" }, pinned)),
      h("div", { class: "md-editor" },
        h("div", null, field(t("posts.body"), body, t("posts.bodyHint")), h("div", { class: "posts-tools" }, insertImage)),
        h("div", null, h("span", { class: "field-label" }, t("item.descPreview")), prev)),
      h("section", { class: "section" },
        h("h2", { class: "section-title" }, t("posts.cover"), tip(t("posts.coverTip"))),
        coverState, coverDrop, field(t("posts.alt"), alt, t("posts.altHint"))),
      h("div", { class: "form-actions" }, remove, save));
    title.focus();
  }

  await list();
}

