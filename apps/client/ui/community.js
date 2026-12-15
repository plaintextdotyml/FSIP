// Texts from users (feedback@1 stage 2): reviews on the product page, comments under
// news posts, the store's replies, "Helpful", reports, own decisions and appeals.
// Texts arrive cleaned by the core and are put into the DOM as text only: links are
// never clickable, there are no foreign pictures (a pattern drawn from the author's
// pseudonymous ID stands in), and nothing a user wrote can look like the store or the
// client (the core marks store replies; names claiming to be the store are refused).
import { api } from "./api.js";
import { explain } from "./errors.js";
import { clear, h, svgEl, svgIcon } from "./shared/dom.js";
import { t, tn } from "./shared/i18n/index.js";
import { justClosedBy, openMenu } from "./shared/menu.js";
import { tip } from "./shared/tip.js";
import { copyText, dialog, fail, toast } from "./ui.js";

const REASONS = ["spam", "harassment", "hate", "scam", "privacy", "illegal", "sexual_content", "violence", "minors", "self_harm", "copyright", "other"];
const when = (s) => new Date(s * 1000).toLocaleDateString(undefined, { dateStyle: "medium" });

/** 5×5 symmetric pattern from the author's ID: tells authors apart without a picture. */
export function authorMark(id) {
  let x = 2166136261;
  for (const c of String(id))
    x = Math.imul(x ^ c.charCodeAt(0), 16777619) >>> 0;
  const hue = x % 360;
  const cells = [];
  for (let row = 0; row < 5; row++) {
    for (let col = 0; col < 3; col++) {
      if ((x >>> (row * 3 + col)) & 1) {
        cells.push(svgEl("rect", { x: col, y: row, width: 1, height: 1 }));
        if (col < 2)
          cells.push(svgEl("rect", { x: 4 - col, y: row, width: 1, height: 1 }));
      }
    }
  }
  const svg = svgEl("svg", { viewBox: "-0.5 -0.5 6 6", class: "author-mark", "aria-hidden": "true" }, ...cells);
  svg.style.setProperty("--mark-hue", String(hue));
  return svg;
}

function ratingMark(scale, v) {
  if (v === null || v === undefined)
    return null;
  if (scale === "binary")
    return h("span", { class: "entry-rating", title: v > 0 ? t("fb.up") : t("fb.down") }, svgIcon(v > 0 ? "thumb-up" : "thumb-down"));
  if (scale === "stars")
    return h("span", { class: "entry-rating", attrs: { "aria-label": t("cx.stars", { n: String(v) }) } }, ...[1, 2, 3, 4, 5].map((i) => svgIcon(i <= v ? "star-fill" : "star")));
  return h("span", { class: "entry-rating num" }, t("cx.points", { n: String(v) }));
}

/** Long text: clamp with “Read more”. Text only, direction from the text itself. */
function body(text) {
  const p = h("p", { class: "entry-text", attrs: { dir: "auto" } }, text);
  if (text.length < 420)
    return p;
  p.classList.add("is-clamped");
  const more = h("button", { class: "link-btn text-s", attrs: { "aria-expanded": "false" }, onClick: () => {
    const open = p.classList.toggle("is-clamped") === false;
    more.setAttribute("aria-expanded", String(open));
    more.textContent = open ? t("cx.less") : t("cx.more");
  } }, t("cx.more"));
  return h("div", null, p, more);
}

/**
 * One entry. `ctx`: { server, cfg, scale, onChange }.
 */
function entryRow(e, ctx, nested = false) {
  const store = e.role === "store";
  const head = h("div", { class: "entry-head" },
    store ? h("span", { class: "entry-store-mark" }, svgIcon("store")) : authorMark(e.author_id),
    h("span", { class: "entry-author", attrs: { dir: "auto" } }, store ? t("cx.storeReply", { store: ctx.storeName }) : e.author_name),
    e.owner && !store ? h("span", { class: "badge badge-muted" }, t("cx.owner")) : null,
    ratingMark(ctx.scale, e.rating),
    h("span", { class: "text-s text-muted" }, when(e.created), e.edited ? `, ${t("cx.edited")}` : ""));
  const actions = h("div", { class: "entry-actions" });
  if (ctx.cfg.helpful && e.kind === "review") {
    let on = false;
    let n = e.helpful;
    const btn = h("button", { class: "btn btn-quiet btn-sm", attrs: { "aria-pressed": "false", "data-action": `cx-helpful-${e.id}` } }, t("cx.helpful"), n ? h("span", { class: "num" }, ` ${n}`) : null);
    btn.addEventListener("click", async () => {
      try {
        n = await api.feedbackHelpful(ctx.server.id, e.id, !on);
        on = !on;
        btn.setAttribute("aria-pressed", String(on));
        btn.lastChild?.remove?.();
        btn.append(h("span", { class: "num" }, n ? ` ${n}` : ""));
      }
      catch (err) {
        fail(err);
      }
    });
    actions.append(btn);
  }
  if (!nested && ctx.cfg.replies === "all" && ctx.cfg.can_write)
    actions.append(h("button", { class: "btn btn-quiet btn-sm", attrs: { "data-action": `cx-reply-${e.id}` }, onClick: () => replyDialog(e, ctx) }, t("cx.reply")));
  const more = h("button", { class: "btn btn-quiet btn-sm btn-icon", title: t("cx.moreFor"), ariaLabel: t("cx.moreFor"), attrs: { "aria-haspopup": "menu", "aria-expanded": "false", "data-action": `cx-more-${e.id}` } }, svgIcon("more"));
  more.addEventListener("click", () => {
    if (justClosedBy(more))
      return;
    openMenu({ label: t("cx.moreFor"), anchor: more, items: [
      ctx.cfg.reports ? { label: t("cx.reportDots"), icon: "warning", onSelect: () => reportDialog(ctx.server, `entry:${e.id}`) } : null,
      store ? null : { label: t("cx.hideUser"), icon: "close", onSelect: () => hideUser(e, ctx) },
      { label: t("cx.copyText"), icon: "copy", onSelect: () => copyText([e.title, e.text].filter(Boolean).join("\n\n")) },
    ].filter(Boolean) });
  });
  actions.append(more);
  const row = h("article", { class: `entry${nested ? " entry-reply" : ""}${store ? " entry-by-store" : ""}`, attrs: { "data-entry": e.id } },
    head,
    e.title ? h("h3", { class: "entry-title", attrs: { dir: "auto" } }, e.title) : null,
    body(e.text),
    actions);
  if (e.first_reply)
    row.append(entryRow(e.first_reply, ctx, true));
  if (e.reply_count > (e.first_reply ? 1 : 0))
    row.append(h("button", { class: "link-btn text-s entry-replies", onClick: async (ev) => {
      ev.currentTarget.remove();
      try {
        const r = await api.feedbackEntries(ctx.server.id, `replies:${e.id}`);
        for (const x of r.entries.filter((x) => x.id !== e.first_reply?.id))
          row.append(entryRow(x, ctx, true));
      }
      catch (err) {
        fail(err);
      }
    } }, tn("cx.showReplies", e.reply_count - (e.first_reply ? 1 : 0))));
  return row;
}

async function hideUser(e, ctx) {
  try {
    await api.feedbackMute(ctx.server.id, e.author_id, true);
    toast(t("cx.hidden"), "ok", t("cx.hiddenHint"));
    ctx.onChange?.();
  }
  catch (err) {
    fail(err);
  }
}

/** A list of entries for `target` with sort and “Show more”. */
function entryList(target, ctx) {
  const list = h("div", { class: "entry-list", role: "list" });
  const foot = h("div", { class: "entry-foot" });
  let sort = null;
  const load = async (cursor = null) => {
    if (!cursor)
      clear(list);
    clear(foot);
    try {
      const r = await api.feedbackEntries(ctx.server.id, target, sort, cursor);
      if (!cursor && !r.entries.length)
        list.append(h("p", { class: "text-muted" }, ctx.emptyText));
      list.append(...r.entries.map((x) => entryRow(x, ctx)));
      if (r.next_cursor)
        foot.append(h("button", { class: "btn btn-sm", onClick: () => load(r.next_cursor) }, t("cx.showMore")));
      if (!cursor && r.sorts.length > 1 && !ctx.sortEl) {
        ctx.sortEl = h("select", { class: "input select", name: "sort", attrs: { "aria-label": t("cx.sort") } }, ...r.sorts.map((s) => h("option", { value: s }, t(`cx.sort.${s}`))));
        ctx.sortEl.value = r.sort;
        ctx.sortEl.addEventListener("change", () => { sort = ctx.sortEl.value; load(); });
        ctx.toolbar?.append(ctx.sortEl);
      }
    }
    catch (err) {
      clear(list);
      list.append(h("p", { class: "text-muted" }, explain(err).title));
    }
  };
  ctx.onChange = () => load();
  load();
  return h("div", null, list, foot);
}

/** Product page: “Reviews” under the ratings. */
export function reviewsSection(server, item, cfg, rating, onSignIn) {
  const ctx = { server, cfg, scale: rating?.scale ?? "stars", storeName: server.name || server.host, emptyText: t("cx.noReviews") };
  const toolbar = h("div", { class: "section-tools" });
  ctx.toolbar = toolbar;
  const signedIn = server.session === "signed_in";
  if (cfg.review_text !== "none") {
    if (signedIn && cfg.can_write)
      toolbar.append(h("button", { class: "btn btn-sm", attrs: { "data-action": "cx-write-review" }, onClick: () => reviewDialog(server, item, cfg, rating, ctx) }, t("cx.writeReview")));
    else if (!signedIn && onSignIn)
      toolbar.append(h("button", { class: "btn btn-sm", onClick: onSignIn }, t("cx.signInToWrite")));
  }
  return h("section", { class: "section guard community", attrs: { "data-section": "reviews" } },
    h("div", { class: "section-head" }, h("h2", { class: "section-title" }, t("cx.reviews"), tip(t("cx.reviewsTip"))), toolbar),
    entryList(`item:${item}`, ctx));
}

/** News post: comments below the post. */
export function commentsSection(server, feed, post, cfg, onSignIn) {
  const ctx = { server, cfg, scale: null, storeName: server.name || server.host, emptyText: t("cx.noComments") };
  const signedIn = server.session === "signed_in";
  const toolbar = h("div", { class: "section-tools" });
  ctx.toolbar = toolbar;
  const box = h("div", { class: "comment-new" });
  if (signedIn && cfg.can_write) {
    const area = h("textarea", { class: "input textarea", name: "comment", maxLength: cfg.max_chars[1], attrs: { "aria-label": t("cx.comment"), rows: "3" } });
    area.placeholder = t("cx.commentPh");
    const send = h("button", { class: "btn btn-sm", attrs: { "data-action": "cx-send-comment" }, onClick: async () => {
      try {
        await api.feedbackComment(server.id, feed, post, area.value);
        area.value = "";
        toast(cfg.moderation === "pre" ? t("cx.waiting") : t("cx.sent"), "ok");
        ctx.onChange?.();
      }
      catch (err) {
        fail(err);
      }
    } }, t("cx.send"));
    box.append(area, h("div", { class: "comment-new-foot" }, h("span", { class: "text-s text-muted" }, t("cx.plainText")), send));
  }
  else if (onSignIn) {
    box.append(h("button", { class: "btn btn-sm", onClick: onSignIn }, t("cx.signInToComment")));
  }
  return h("section", { class: "section community", attrs: { "data-section": "comments" } },
    h("div", { class: "section-head" }, h("h2", { class: "section-title" }, t("cx.comments")), toolbar),
    box,
    entryList(`post:${feed}/${post}`, ctx));
}

function counter(el, max) {
  const c = h("span", { class: "text-s text-muted num counter" });
  const paint = () => { c.textContent = t("cx.left", { n: String(Math.max(0, max - [...el.value].length)) }); };
  el.addEventListener("input", paint);
  paint();
  return c;
}

async function reviewDialog(server, item, cfg, rating, ctx) {
  const scale = rating?.scale ?? "stars";
  const options = scale === "binary" ? [[1, t("fb.up")], [-1, t("fb.down")]]
    : scale === "stars" ? [5, 4, 3, 2, 1].map((n) => [n, t("cx.stars", { n: String(n) })])
      : Array.from({ length: 11 }, (_, i) => [10 - i, String(10 - i)]);
  const value = h("select", { class: "input select", name: "value" }, ...options.map(([v, l]) => h("option", { value: String(v) }, l)));
  if (rating?.mine !== null && rating?.mine !== undefined)
    value.value = String(rating.mine);
  const title = h("input", { class: "input", name: "title", maxLength: cfg.max_chars[2], attrs: { "aria-label": t("cx.title") } });
  const text = h("textarea", { class: "input textarea", name: "text", maxLength: cfg.max_chars[0], attrs: { rows: "7", "aria-label": t("cx.text") } });
  const body = [
    h("label", { class: "field" }, h("span", { class: "field-label" }, t("cx.rating")), value),
    h("label", { class: "field" }, h("span", { class: "field-label" }, t("cx.title")), title),
    h("label", { class: "field" }, h("span", { class: "field-label" }, t("cx.text"), cfg.review_text === "required" ? null : h("span", { class: "text-muted" }, ` ${t("cx.optional")}`)), text, counter(text, cfg.max_chars[0])),
    h("p", { class: "text-s text-muted" }, t("cx.publicAs"), " ", tip(t("cx.publicAsTip"))),
  ];
  const r = await dialog(t("cx.writeReview"), body, [{ label: t("cx.publish"), value: "ok", kind: "primary", action: "cx-publish-review" }], { cls: "dialog-wide" });
  if (r !== "ok")
    return;
  try {
    const state = await api.feedbackReview(server.id, item, Number(value.value), title.value, text.value);
    toast(state === "pending" ? t("cx.waiting") : t("cx.sent"), "ok");
    ctx.onChange?.();
  }
  catch (err) {
    fail(err);
  }
}

async function replyDialog(e, ctx) {
  const text = h("textarea", { class: "input textarea", name: "text", maxLength: ctx.cfg.max_chars[1], attrs: { rows: "4", "aria-label": t("cx.reply") } });
  const r = await dialog(t("cx.replyTo", { name: e.author_name }), [text, counter(text, ctx.cfg.max_chars[1])], [{ label: t("cx.send"), value: "ok", kind: "primary", action: "cx-send-reply" }], { cls: "dialog-wide" });
  if (r !== "ok")
    return;
  try {
    await api.feedbackReply(ctx.server.id, e.id, text.value);
    toast(t("cx.sent"), "ok");
    ctx.onChange?.();
  }
  catch (err) {
    fail(err);
  }
}

/** “Report…” for an entry, an item or a post (also without an account). */
export async function reportDialog(server, target) {
  const reason = h("select", { class: "input select", name: "reason" }, ...REASONS.map((r) => h("option", { value: r }, t(`cx.reason.${r}`))));
  const text = h("textarea", { class: "input textarea", name: "explanation", maxLength: 4000, attrs: { rows: "5", "aria-label": t("cx.why") } });
  const name = h("input", { class: "input", name: "name", autocomplete: "name", attrs: { "aria-label": t("cx.yourName") } });
  const email = h("input", { class: "input", name: "email", type: "email", autocomplete: "email", attrs: { "aria-label": t("cx.yourEmail") } });
  const body = [
    h("label", { class: "field" }, h("span", { class: "field-label" }, t("cx.reason")), reason),
    h("label", { class: "field" }, h("span", { class: "field-label" }, t("cx.why")), text),
    h("details", { class: "report-contact" }, h("summary", null, t("cx.contact")),
      h("label", { class: "field" }, h("span", { class: "field-label" }, t("cx.yourName")), name),
      h("label", { class: "field" }, h("span", { class: "field-label" }, t("cx.yourEmail")), email)),
    h("p", { class: "text-s text-muted" }, t("cx.goodFaith"), " ", tip(t("cx.goodFaithTip", { host: server.host }))),
  ];
  const r = await dialog(t("cx.reportTitle"), body, [{ label: t("cx.report"), value: "ok", kind: "primary", action: "cx-send-report" }], { cls: "dialog-wide" });
  if (r !== "ok")
    return;
  try {
    await api.feedbackReport(server.id, target, reason.value, text.value, name.value || null, email.value || null);
    toast(t("cx.reported"), "ok", t("cx.reportedHint"));
  }
  catch (err) {
    fail(err);
  }
}

/** Decisions about own texts, with the statement of reasons and “Appeal…”. */
export async function decisionsDialog(server) {
  let list = [];
  try {
    list = await api.feedbackDecisions(server.id);
  }
  catch (err) {
    fail(err);
    return;
  }
  const rows = list.map((d) => {
    const appeal = d.appeal ? h("span", { class: "badge badge-muted" }, t(`cx.appeal.${d.appeal.state}`))
      : h("button", { class: "btn btn-sm", attrs: { "data-action": `cx-appeal-${d.id}` }, onClick: async () => {
        const text = h("textarea", { class: "input textarea", name: "text", maxLength: 4000, attrs: { rows: "5", "aria-label": t("cx.appealWhy") } });
        const r = await dialog(t("cx.appealTitle"), [h("label", { class: "field" }, h("span", { class: "field-label" }, t("cx.appealWhy")), text)],
          [{ label: t("cx.appeal"), value: "ok", kind: "primary", action: "cx-send-appeal" }], { cls: "dialog-wide" });
        if (r !== "ok")
          return;
        try {
          await api.feedbackAppeal(server.id, d.id, text.value);
          toast(t("cx.appealSent"), "ok");
        }
        catch (err) {
          fail(err);
        }
      } }, t("cx.appealDots"));
    return h("div", { class: "decision-row", role: "listitem" },
      h("strong", null, t(`cx.action.${d.action}`)),
      h("dl", { class: "decision-facts" },
        h("dt", null, t("cx.ground")), h("dd", null, t(`cx.ground.${d.ground}`)),
        h("dt", null, t("cx.reference")), h("dd", { attrs: { dir: "auto" } }, d.reference),
        h("dt", null, t("cx.facts")), h("dd", { attrs: { dir: "auto" } }, d.facts)),
      appeal);
  });
  await dialog(t("cx.decisionsTitle", { store: server.name || server.host }),
    rows.length ? [h("div", { class: "decision-list", role: "list" }, ...rows)] : [h("p", { class: "text-muted" }, t("cx.noDecisions"))],
    [], { cancelLabel: t("common.close"), cls: "dialog-wide" });
}
