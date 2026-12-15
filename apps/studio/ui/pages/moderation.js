// Store → Moderation (Change 2027-01-J3): reported and waiting texts, decisions with a
// statement of reasons (measure, ground, rule or law, facts), the store's replies,
// appeals and the figures for a transparency report. Texts from users are shown as
// plain text only: no links, no pictures, no formatting.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t, tn } from "../shared/i18n/index.js";
import { tip } from "../shared/tip.js";
import { attention, button, field, input, read, select, tabIntro, textarea } from "../form.js";
import { copyText, dialog, fail, toast } from "../ui.js";
import { go } from "../shared/nav.js";
import { justClosedBy, openMenu } from "../shared/menu.js";

const VIEWS = ["reported", "pending", "published", "removed", "appeals", "report"];
const ACTIONS = ["removed", "visibility_restricted", "edit_required", "posting_suspended", "account_restricted"];
const date = (s) => (s ? new Date(s).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" }) : "");
// Direction overrides, isolates and invisible format characters never reach the screen
// (the core cleans texts too; this is the second line).
const plain = (s) => String(s ?? "").replace(/[\u200B-\u200F\u202A-\u202E\u2060-\u2069\u061C\uFEFF]/g, "");

function kindLabel(e) {
  if (e.kind === "review")
    return t("mod.kind.review");
  if (e.kind === "reply")
    return t("mod.kind.reply");
  return t("mod.kind.comment");
}

/** One text of a user as plain text (textContent only). */
function userText(e) {
  return h("div", { class: "mod-text" },
    e.title ? h("strong", { class: "mod-text-title", attrs: { dir: "auto" } }, plain(e.title)) : null,
    h("p", { class: "mod-text-body", attrs: { dir: "auto" } }, plain(e.text)));
}

/** Store → Moderation. */
export async function moderationPage(content) {
  const wrap = h("div", { class: "mod" });
  const list = h("div", { class: "mod-list", role: "list" });
  content.append(tabIntro(t("store.tab.moderation"), t("mod.intro")), wrap);
  const cv = await api.community().catch(() => null);
  const textsOn = cv && (cv.review_text !== "none" || cv.post_comments || cv.replies === "all");
  if (!textsOn)
    wrap.append(h("ul", { class: "attn-list" }, attention("info", "info", t("mod.textsOff"), button(t("mod.toCommunity"), "mod-to-community", () => go({ page: "store", tab: "community" }), "quiet sm"))));
  let view = "reported";
  let templates = await api.moderationTemplates().catch(() => []);

  const seg = h("div", { class: "segmented", role: "radiogroup", attrs: { "aria-label": t("mod.view") } });
  const paintSeg = () => {
    clear(seg);
    seg.append(...VIEWS.map((v) => h("button", { type: "button", class: "segment", role: "radio", attrs: { "aria-checked": String(v === view), "data-action": `mod-view-${v}` }, onClick: () => { view = v; paintSeg(); load(); } }, t(`mod.view.${v}`))));
  };
  paintSeg();
  wrap.append(h("div", { class: "mod-bar" }, seg, button(t("mod.templates"), "mod-templates", () => editTemplates(), "quiet sm")), list);

  async function load() {
    clear(list);
    try {
      if (view === "appeals")
        return paintAppeals(await api.moderationAppeals());
      if (view === "report")
        return paintReport(await api.moderationStats());
      const q = await api.moderationQueue(view);
      if (!q.entries.length) {
        list.append(h("div", { class: "state-empty" }, svgIcon("check"), h("h3", null, t(`mod.empty.${view}`))));
        return;
      }
      list.append(...q.entries.map(entryRow));
    }
    catch (e) {
      fail(e);
    }
  }

  function entryRow(e) {
    const facts = [kindLabel(e), plain(e.author?.name) || t("mod.unknownAuthor"), date(e.created_at)].filter(Boolean);
    const actions = [];
    if (e.state !== "removed")
      actions.push(button(t("mod.decideDots"), `mod-decide-${e.id}`, () => decide(e), "quiet sm"));
    const menu = [];
    if (e.state !== "removed")
      menu.push({ label: t("mod.keep"), icon: "check", onSelect: () => keep(e) });
    if (e.kind !== "reply" && cv?.replies !== "none")
      menu.push({ label: t("mod.replyDots"), icon: "news", onSelect: () => reply(e) });
    if (menu.length) {
      const more = h("button", { class: "btn btn-quiet btn-sm btn-icon", title: t("mod.more"), ariaLabel: t("mod.more"), attrs: { "aria-haspopup": "menu", "aria-expanded": "false", "data-action": `mod-more-${e.id}` } }, svgIcon("more"));
      more.addEventListener("click", () => {
        if (!justClosedBy(more))
          openMenu({ label: t("mod.more"), anchor: more, items: menu });
      });
      actions.push(more);
    }
    return h("article", { class: "mod-row", role: "listitem", attrs: { "data-entry": e.id } },
      h("div", { class: "mod-row-head" },
        h("span", { class: "text-s text-muted" }, facts.join(", ")),
        e.reports ? h("span", { class: "badge badge-warn" }, tn("mod.reports", e.reports)) : null,
        e.state && e.state !== "published" ? h("span", { class: "badge badge-muted" }, t(`mod.state.${e.state}`)) : null),
      userText(e),
      h("div", { class: "row-actions" }, ...actions));
  }

  async function keep(e) {
    try {
      await api.moderationDecide(e.id, { action: "keep" });
      toast(t("mod.kept"), "ok");
      load();
    }
    catch (err) {
      fail(err);
    }
  }

  async function decide(e) {
    const tpl = select("template", [["", t("mod.templateNone")], ...templates.map((x) => [x.id, x.name])], "");
    const action = select("action", ACTIONS.map((a) => [a, t(`mod.action.${a}`)]), "removed");
    const ground = select("ground", [["terms", t("mod.ground.terms")], ["illegal", t("mod.ground.illegal")]], "terms");
    const source = select("source", [["notice", t("mod.source.notice")], ["own_initiative", t("mod.source.own")]], e.reports ? "notice" : "own_initiative");
    const reference = input("reference", "", { maxLength: 500 });
    const facts = textarea("facts", "", 4, { maxLength: 2000 });
    tpl.addEventListener("change", () => {
      const x = templates.find((y) => y.id === tpl.value);
      if (!x)
        return;
      action.value = x.action;
      ground.value = x.ground;
      reference.value = x.reference;
      facts.value = x.facts;
    });
    const f = h("form", { class: "form-grid form-dialog", onSubmit: (ev) => ev.preventDefault() },
      h("div", { class: "field field-wide" }, userText(e)),
      field(t("mod.template"), tpl, t("mod.templateTip")),
      field(t("mod.action"), action),
      field(t("mod.ground"), ground, t("mod.groundTip")),
      field(t("mod.source"), source),
      field(t("mod.reference"), reference, t("mod.referenceTip"), true),
      field(t("mod.facts"), facts, t("mod.factsTip"), true),
      h("div", { class: "field field-wide" }, h("ul", { class: "attn-list" }, attention("info", "info", t("mod.authorSees")))));
    const ok = await dialog(t("mod.decideTitle"), [f], [{ label: t("mod.decide"), value: "yes", kind: "danger", action: "mod-decide" }], { cls: "dialog-wide", tone: "danger" });
    if (!ok)
      return;
    const x = read(f);
    try {
      await api.moderationDecide(e.id, { action: x.action, ground: x.ground, reference: x.reference, facts: x.facts, source: x.source });
      toast(t("mod.decided"), "ok", t("mod.decidedHint"));
      load();
    }
    catch (err) {
      fail(err);
    }
  }

  async function reply(e) {
    const text = textarea("text", "", 5, { maxLength: 2000 });
    const ok = await dialog(t("mod.replyTitle"), [userText(e), field(t("mod.replyText"), text, t("mod.replyTip"), true)],
      [{ label: t("mod.send"), value: "yes", kind: "primary", action: "mod-send-reply" }], { cls: "dialog-wide" });
    if (!ok)
      return;
    try {
      await api.moderationReply(e.id, text.value);
      toast(t("mod.replied"), "ok");
      load();
    }
    catch (err) {
      fail(err);
    }
  }

  function paintAppeals(r) {
    if (!r.appeals.length) {
      list.append(h("div", { class: "state-empty" }, svgIcon("check"), h("h3", null, t("mod.empty.appeals"))));
      return;
    }
    for (const a of r.appeals) {
      const d = a.decision;
      const resolve = (outcome) => async () => {
        const reason = textarea("reason", "", 4, { maxLength: 2000 });
        const ok = await dialog(t(`mod.appeal.${outcome}Title`), [field(t("mod.appeal.reason"), reason, t("mod.appeal.reasonTip"), true)],
          [{ label: t(`mod.appeal.${outcome}`), value: "yes", kind: outcome === "reversed" ? "primary" : "danger", action: `mod-appeal-${outcome}` }], { cls: "dialog-wide" });
        if (!ok)
          return;
        try {
          await api.moderationResolve(d.id, outcome, reason.value);
          toast(t("mod.appeal.done"), "ok");
          load();
        }
        catch (err) {
          fail(err);
        }
      };
      list.append(h("article", { class: "mod-row", role: "listitem" },
        h("div", { class: "mod-row-head" },
          h("span", { class: "text-s text-muted" }, [t(`mod.action.${d.action}`), t(`mod.ground.${d.ground}`), date(d.decided_at ?? d.created_at)].filter(Boolean).join(", "))),
        a.entry ? userText(a.entry) : null,
        h("p", { class: "text-s mod-text-body", attrs: { dir: "auto" } }, h("strong", null, t("mod.appeal.text")), " ", plain(a.appeal_text)),
        h("div", { class: "row-actions" },
          button(t("mod.appeal.upheld"), `mod-uphold-${d.id}`, resolve("upheld"), "quiet sm"),
          button(t("mod.appeal.reversed"), `mod-reverse-${d.id}`, resolve("reversed"), "quiet sm"))));
    }
  }

  function paintReport(r) {
    const s = r.stats ?? {};
    const rows = [
      [t("mod.stat.entries"), s.entries],
      [t("mod.stat.reports"), s.reports],
      [t("mod.stat.appeals"), s.appeals],
      [t("mod.stat.reversed"), s.appeals_reversed],
      [t("mod.stat.automated"), s.automated_detection],
      ...Object.entries(s.decisions_by_action ?? {}).map(([k, n]) => [t(`mod.action.${k}`), n]),
    ];
    list.append(h("table", { class: "info-table mod-stats" },
      h("tbody", null, ...rows.map(([k, n]) => h("tr", null, h("th", null, k), h("td", { class: "num" }, String(n ?? 0)))))),
    h("div", { class: "form-actions" }, button(t("mod.copyCsv"), "mod-copy-csv", () => copyText(r.csv), "quiet", "copy"), tip(t("mod.csvTip"))));
  }

  async function editTemplates() {
    const rows = templates.map((x) => ({ ...x }));
    const box = h("div", { class: "mod-tpl-list" });
    const paintRows = () => {
      clear(box);
      for (const [i, x] of rows.entries()) {
        const name = input(`name_${i}`, x.name, { maxLength: 80 });
        const action = select(`action_${i}`, ACTIONS.map((a) => [a, t(`mod.action.${a}`)]), x.action);
        const ground = select(`ground_${i}`, [["terms", t("mod.ground.terms")], ["illegal", t("mod.ground.illegal")]], x.ground);
        const reference = input(`reference_${i}`, x.reference, { maxLength: 500 });
        const facts = textarea(`facts_${i}`, x.facts, 2, { maxLength: 2000 });
        name.addEventListener("input", () => { x.name = name.value; });
        action.addEventListener("change", () => { x.action = action.value; });
        ground.addEventListener("change", () => { x.ground = ground.value; });
        reference.addEventListener("input", () => { x.reference = reference.value; });
        facts.addEventListener("input", () => { x.facts = facts.value; });
        box.append(h("fieldset", { class: "form-grid mod-tpl" },
          field(t("mod.tpl.name"), name), field(t("mod.action"), action), field(t("mod.ground"), ground),
          field(t("mod.reference"), reference), field(t("mod.facts"), facts, "", true),
          h("div", { class: "form-actions field-wide" }, button(t("mod.tpl.remove"), `mod-tpl-remove-${i}`, () => { rows.splice(i, 1); paintRows(); }, "quiet sm", "trash"))));
      }
      box.append(button(t("mod.tpl.add"), "mod-tpl-add", () => {
        rows.push({ id: `own-${Date.now().toString(36)}`, name: "", action: "removed", ground: "terms", reference: "", facts: "" });
        paintRows();
      }, "quiet", "plus"));
    };
    paintRows();
    const ok = await dialog(t("mod.templates"), [box], [{ label: t("mod.tpl.save"), value: "yes", kind: "primary", action: "mod-tpl-save" }], { cls: "dialog-wide" });
    if (!ok)
      return;
    try {
      templates = await api.moderationTemplatesSet(rows);
      toast(t("mod.tpl.saved"), "ok");
    }
    catch (e) {
      fail(e);
    }
  }

  load();
}
