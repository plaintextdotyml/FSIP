// Store → Community: ratings (feedback@1, stage 1) and, only after the operator has
// confirmed a checklist of duties, texts from users (stage 2: review texts, comments
// under news, replies). Everything that shows texts of users is off by default.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { tip } from "../shared/tip.js";
import { ratingSection } from "../shared/rating-view.js";
import { attention, busy, button, check, field, input, tabIntro } from "../form.js";
import { dialog, fail, toast } from "../ui.js";

const SCALES = ["binary", "stars", "points"];

/** Sample numbers for the preview (not real ratings). */
function sample(scale, tenths) {
  if (scale === "binary")
    return { count: 128, up_percent: 0.86, dist: [18, 110] };
  if (scale === "stars")
    return { count: 128, mean: "4.3", dist: [4, 6, 12, 38, 68] };
  const dist = Array.from({ length: 11 }, (_, i) => [0, 0, 1, 2, 3, 6, 9, 22, 41, 30, 14][i]);
  return { count: 128, mean: tenths ? "7.9" : "8", dist };
}

function segmented(current, onPick) {
  return h("div", { class: "segmented", role: "radiogroup", attrs: { "aria-label": t("cm.scale") } },
    ...SCALES.map((v) => h("button", {
      type: "button",
      class: "segment",
      role: "radio",
      attrs: { "aria-checked": String(v === current), "data-action": `cm-scale-${v}` },
      onClick: () => onPick(v),
    }, v === "points" ? null : svgIcon(v === "binary" ? "thumb-up" : "star"), t(`cm.scale.${v}`))));
}

/** Store → Community. */
export async function communityPage(content) {
  let v = await api.community();
  const wrap = h("div", { class: "cm" });
  content.append(tabIntro(t("store.tab.community"), t("cm.intro")), wrap);
  const state = { ...v };

  const paint = () => {
    clear(wrap);
    const onSwitch = h("label", { class: "switch" },
      h("input", { type: "checkbox", name: "cm_enabled", checked: state.enabled, attrs: { "data-action": "cm-enabled" }, onChange: (e) => { state.enabled = e.target.checked; paint(); } }),
      h("span", { class: "switch-track", attrs: { "aria-hidden": "true" } }),
      h("span", { class: "switch-label" }, t("cm.enabled")));
    wrap.append(h("div", { class: "cm-switch" }, onSwitch, tip(t("cm.enabledTip"))));
    if (state.enabled && !state.has_server)
      wrap.append(h("ul", { class: "attn-list" }, attention("warn", "info", t("cm.needsServer"), null, t("cm.needsServerTip"))));
    if (!state.enabled) {
      wrap.append(h("p", { class: "text-muted" }, t("cm.off")));
    }
    else {
      const tenths = check("cm_tenths", t("cm.tenths"), state.tenths);
      tenths.querySelector("input")?.addEventListener("change", (e) => { state.tenths = e.target.checked; paint(); });
      const owners = check("cm_owners", t("cm.ownersOnly"), state.who === "owners", t("cm.ownersOnlyTip"));
      owners.querySelector("input")?.addEventListener("change", (e) => { state.who = e.target.checked ? "owners" : "accounts"; paint(); });
      const rules = input("cm_rules", state.rules_url, { placeholder: "https://", onInput: (e) => { state.rules_url = e.target.value; } });
      wrap.append(h("div", { class: "form-grid cm-form" },
        h("div", { class: "field field-wide" }, h("span", { class: "field-label" }, t("cm.scale")),
          segmented(state.scale, (s) => { state.scale = s; paint(); }),
          h("p", { class: "field-hint" }, t(`cm.scaleHint.${state.scale}`))),
        state.scale === "points" ? h("div", { class: "field field-wide" }, tenths) : null,
        h("div", { class: "field field-wide" }, owners),
        field(t("cm.rules"), rules, t("cm.rulesHint"), true)));
      if (state.hint)
        wrap.append(h("ul", { class: "attn-list" }, attention("info", "info", state.hint, null, t("cm.hintTip"))));
      const preview = ratingSection({
        scale: state.scale,
        tenths: state.tenths,
        host: t("cm.previewHost"),
        verification: state.who === "owners" ? "owners" : "accounts",
        summary: sample(state.scale, state.tenths),
        labels: {},
        mine: null,
        can_rate: false,
        has_auth: true,
        owners_only: state.who === "owners",
      }, { rate: () => undefined, load: () => undefined, signIn: () => undefined });
      wrap.append(h("section", { class: "cm-preview" },
        h("h3", { class: "mk-sub" }, t("cm.preview"), tip(t("cm.previewTip"))),
        h("div", { class: "cm-preview-box", attrs: { inert: "" } }, preview)));
    }
    wrap.append(textsSection());
    const save = button(t("cm.save"), "cm-save", () => busy(save, async () => {
      try {
        const form = { enabled: state.enabled, scale: state.scale, tenths: state.tenths, who: state.who, rules_url: state.rules_url.trim(),
          review_text: state.enabled ? state.review_text : "none", post_comments: state.post_comments, replies: state.replies, helpful: state.helpful, moderation: state.moderation, confirmed: [] };
        const texts = form.review_text !== "none" || form.post_comments || form.replies === "all";
        if (texts && !state.duties) {
          const confirmed = await dutiesDialog(state.duty_ids);
          if (!confirmed)
            return;
          form.confirmed = confirmed;
        }
        v = await api.communitySet(form);
        Object.assign(state, v);
        toast(state.enabled ? t("cm.savedOn") : t("cm.savedOff"), "ok", t("cm.savedHint"));
        paint();
      }
      catch (e) {
        fail(e, wrap);
      }
    }), "primary");
    wrap.append(h("div", { class: "form-actions" }, save));
  };
  /** Texts from users (stage 2): all off until switched on here. */
  function textsSection() {
    const box = h("section", { class: "cm-texts" },
      h("h3", { class: "mk-sub" }, t("cm.texts"), tip(t("cm.textsTip"))));
    const review = h("select", { class: "input select", name: "cm_review_text", disabled: !state.enabled },
      ...["none", "optional", "required"].map((x) => h("option", { value: x }, t(`cm.review.${x}`))));
    review.value = state.enabled ? state.review_text : "none";
    review.addEventListener("change", () => { state.review_text = review.value; paint(); });
    const comments = check("cm_comments", t("cm.comments"), state.post_comments, t("cm.commentsTip"));
    comments.querySelector("input")?.addEventListener("change", (e) => { state.post_comments = e.target.checked; paint(); });
    const anyText = (state.enabled && state.review_text !== "none") || state.post_comments;
    const rows = [field(t("cm.reviewText"), review, state.enabled ? t("cm.reviewTextTip") : t("cm.reviewNeedsRatings")), h("div", { class: "field field-wide" }, comments)];
    if (anyText) {
      const helpful = check("cm_helpful", t("cm.helpful"), state.helpful, t("cm.helpfulTip"));
      helpful.querySelector("input")?.addEventListener("change", (e) => { state.helpful = e.target.checked; });
      const pre = check("cm_pre", t("cm.pre"), state.moderation === "pre", t("cm.preTip"));
      pre.querySelector("input")?.addEventListener("change", (e) => { state.moderation = e.target.checked ? "pre" : "post"; });
      const all = check("cm_replies_all", t("cm.repliesAll"), state.replies === "all", t("cm.repliesAllTip"));
      all.querySelector("input")?.addEventListener("change", (e) => { state.replies = e.target.checked ? "all" : "publisher"; paint(); });
      if (state.replies !== "all")
        state.replies = "publisher";
      rows.push(state.review_text !== "none" ? h("div", { class: "field field-wide" }, helpful) : null,
        h("div", { class: "field field-wide" }, pre), h("div", { class: "field field-wide" }, all));
    }
    box.append(h("div", { class: "form-grid cm-form" }, ...rows));
    const notes = [];
    if (anyText && state.replies === "all")
      notes.push(attention("warn", "warning", t("cm.repliesAllWarn")));
    if (state.duties)
      notes.push(attention("ok", "check", t("cm.dutiesDone", { date: new Date(state.duties.at).toLocaleDateString() }), null, t("cm.dutiesDoneTip")));
    else if (anyText)
      notes.push(attention("info", "info", t("cm.dutiesNext")));
    if (notes.length)
      box.append(h("ul", { class: "attn-list" }, ...notes));
    return box;
  }

  paint();
}

/** Checklist of operator duties; resolves with the confirmed ids or `null`. */
async function dutiesDialog(ids) {
  const boxes = ids.map((id) => {
    const c = h("input", { type: "checkbox", name: `duty_${id}`, attrs: { "data-duty": id } });
    return { id, c, row: h("label", { class: "check" }, c, h("span", { class: "check-box", attrs: { "aria-hidden": "true" } }, svgIcon("check")), h("span", null, t(`cm.duty.${id}`)), tip(t(`cm.duty.${id}Tip`))) };
  });
  let confirm = null;
  const sync = () => {
    if (confirm)
      confirm.disabled = !boxes.every((b) => b.c.checked);
  };
  for (const b of boxes)
    b.c.addEventListener("change", sync);
  const body = [
    h("p", null, t("cm.dutiesIntro")),
    h("div", { class: "cm-duties" }, ...boxes.map((b) => b.row)),
    h("p", { class: "text-s text-muted" }, t("cm.notLegalAdvice")),
  ];
  const ok = await dialog(t("cm.dutiesTitle"), body, [{ label: t("cm.dutiesConfirm"), value: "yes", kind: "primary", action: "cm-duties-confirm" }], {
    cls: "dialog-wide",
    onOpen: () => {
      confirm = document.querySelector("[data-action=cm-duties-confirm]");
      sync();
    },
  });
  const chosen = ok === "yes" && boxes.every((b) => b.c.checked) ? boxes.map((b) => b.id) : null;
  return chosen;
}
