// Store → Markets & legal: per country either the country rules (profile) or a
// restriction of what is offered there, the profile's questions, a checklist with a
// state per rule and the missing details as fields. Russia and embargo countries stay
// locked until the operator confirms the sanctions notice by name (audit log).
// An aid, not legal advice.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { date } from "../shared/format.js";
import { language, t, tn, tOr } from "../shared/i18n/index.js";
import { tip } from "../shared/tip.js";
import { attention, button, input } from "../form.js";
import { dialog, fail, toast } from "../ui.js";

const RESTRICTIONS = ["free", "documents", "demos", "show_only"];

/** Country or group name in the UI language (Intl), the profile's name as fallback. */
function countryName(c) {
  try {
    return new Intl.DisplayNames([language()], { type: "region" }).of(c.code) ?? c.name;
  }
  catch {
    return c.name;
  }
}

function stateText(c) {
  if (c.mode === "locked")
    return t("mk.state.locked");
  if (c.mode === "restricted")
    return t(`mk.r.${c.restriction ?? "show_only"}`);
  if (c.mode === "profile")
    return c.missing ? tn("mk.missing", c.missing) : t("mk.state.profile");
  return t("mk.state.off");
}

function stateIcon(c) {
  if (c.mode === "locked")
    return svgIcon("lock");
  if (c.mode === "profile" && c.missing)
    return h("span", { class: "mk-dot mk-dot-missing", attrs: { "aria-hidden": "true" } });
  if (c.mode !== "off")
    return h("span", { class: "mk-dot mk-dot-on", attrs: { "aria-hidden": "true" } });
  return h("span", { class: "mk-dot", attrs: { "aria-hidden": "true" } });
}

/** Segmented control as a radio group. */
function segmented(options, current, onPick) {
  return h("div", { class: "segmented", role: "radiogroup", attrs: { "aria-label": t("mk.mode") } },
    ...options.map(([v, label]) => h("button", { class: "segment", role: "radio", attrs: { "aria-checked": String(v === current), "data-action": `mk-mode-${v}` }, onClick: () => onPick(v) }, label)));
}

const STATUS_ICON = { ok: "check", missing: "warning", todo: "info" };

function hostOf(url) {
  try {
    return new URL(url).host;
  }
  catch {
    return "";
  }
}

/** Opens a source after the operator has seen the host. */
async function openSource(s) {
  const host = hostOf(s.url);
  if (!host || !s.url.startsWith("https://"))
    return;
  const ok = await dialog(t("mk.openTitle"), [
    h("p", null, t("mk.openLead")),
    h("p", { class: "mk-host" }, host),
  ], [{ label: t("mk.openButton"), value: "open", kind: "primary", action: "mk-open-source" }]);
  if (ok !== "open")
    return;
  try {
    await api.openUrl(s.url);
  }
  catch (e) {
    fail(e);
  }
}

function sourceRow(s, i) {
  return h("li", { class: "mk-source" },
    h("span", { class: "mk-source-text" },
      h("span", { class: "mk-source-title" }, s.title),
      h("span", { class: "text-muted text-s" }, [s.publisher, hostOf(s.url)].filter(Boolean).join(" · "))),
    h("button", { class: "btn btn-sm", attrs: { "data-action": `mk-source-${i}`, "data-value": String(i) } }, t("mk.open")));
}

/** "Learn more": official sources first, everything else under "Commentary". */
async function learnMore(c) {
  const official = c.sources.filter((s) => s.official);
  const other = c.sources.filter((s) => !s.official);
  const ordered = [...official, ...other];
  let closeDialog = null;
  const list = (items, offset) => {
    const ul = h("ul", { class: "mk-sources" }, ...items.map((s, i) => sourceRow(s, i + offset)));
    ul.addEventListener("click", (ev) => {
      const b = ev.target instanceof Element ? ev.target.closest("[data-value]") : null;
      if (b && closeDialog)
        closeDialog(Number(b.getAttribute("data-value")));
    });
    return ul;
  };
  const picked = await dialog(t("mk.learnTitle"), [
    h("p", null, c.hint || c.text),
    c.do_text ? h("p", { class: "text-s" }, h("strong", null, t("mk.whatToDo")), " ", c.do_text) : null,
    official.length ? h("h3", { class: "mk-sub" }, t("mk.official")) : null,
    official.length ? list(official, 0) : null,
    c.pending || !official.length ? h("p", { class: "text-muted text-s" }, t("mk.pending")) : null,
    other.length ? h("h3", { class: "mk-sub" }, t("mk.commentary")) : null,
    other.length ? list(other, official.length) : null,
    h("p", { class: "text-muted text-s" }, h("strong", null, t("mk.technical")), " ", c.text),
    h("p", { class: "text-muted text-s" }, t("mk.notAdviceShort")),
  ].filter(Boolean), [], { cls: "mk-learn", cancelLabel: t("common.close"), onOpen: (close) => { closeDialog = close; } });
  if (typeof picked === "number" && ordered[picked])
    await openSource(ordered[picked]);
}

function fixButton(c, focusField) {
  if (!c.go || !c.go.startsWith("legal."))
    return null;
  return button(t("mk.fix"), `mk-fix-${c.id}`, () => focusField(c.go), "sm");
}

function checkRow(c, focusField) {
  const more = [c.do_text, c.hint ? c.text : "", [c.basis, t(`mk.conf.${c.confidence}`)].filter(Boolean).join(", ")].filter(Boolean).join(" ");
  const learn = c.sources.length || c.pending
    ? h("button", { class: "link-btn mk-learn-btn", attrs: { "data-action": `mk-learn-${c.id}` }, onClick: () => learnMore(c) }, t("mk.learnMore"))
    : null;
  return h("li", { class: `mk-check mk-${c.status}`, attrs: { "data-rule": c.id } },
    svgIcon(STATUS_ICON[c.status] ?? "info"),
    h("span", { class: "mk-check-text" }, c.hint || c.text, tip(more),
      c.status === "missing" ? fixButton(c, focusField) : null, learn),
    h("span", { class: "mk-level" }, t(`mk.level.${c.level}`)));
}

/// One missing detail as a field with Save.
function fieldRow(code, f, reload) {
  const el = input(`mk_${f.path}`, f.value, { placeholder: f.path.endsWith("_url") ? "https://" : "", ariaLabel: tOr(`mk.field.${f.path}`, f.path) });
  const save = button(t("mk.save"), `mk-save-${f.path}`, async () => {
    try {
      await api.marketField(code, f.path, el.value);
      toast(t("mk.saved"), "ok");
      reload();
    }
    catch (e) {
      fail(e);
    }
  }, "sm");
  return h("div", { class: "mk-field" },
    h("label", { class: "field-label" }, tOr(`mk.field.${f.path}`, f.path)),
    h("div", { class: "mk-field-row" }, el, save));
}

async function unlockDialog(d, reload) {
  const name = input("mk_name", "", { autocomplete: "name", ariaLabel: t("mk.unlockName") });
  const agree = h("input", { type: "checkbox", attrs: { "data-action": "mk-unlock-agree" } });
  const ok = await dialog(t("mk.unlockTitle", { name: countryName(d.row) }), [
    h("p", { class: "note note-warn" }, svgIcon("warning"), h("span", null, d.high_risk_notice ?? t("mk.locked"))),
    d.regimes.length ? h("p", { class: "text-muted text-s" }, t("mk.regimes", { list: d.regimes.join(", ") })) : null,
    h("p", { class: "text-s" }, t("mk.unlockLead")),
    h("label", { class: "field" }, h("span", { class: "field-label" }, t("mk.unlockName")), name),
    h("label", { class: "check" }, agree, h("span", { class: "check-box", attrs: { "aria-hidden": "true" } }, svgIcon("check")), h("span", { class: "check-label" }, t("mk.unlockConfirm"))),
  ].filter(Boolean), [{ label: t("mk.unlockButton"), value: "yes", kind: "danger", action: "mk-unlock" }], {
    tone: "danger",
    focusCancel: true,
    onOpen: () => {
      const btn = document.querySelector("[data-action=mk-unlock]");
      const sync = () => { btn.disabled = !agree.checked || name.value.trim().length < 2; };
      agree.addEventListener("change", sync);
      name.addEventListener("input", sync);
      sync();
    },
  });
  if (ok !== "yes")
    return;
  try {
    await api.marketUnlock(d.row.code, name.value, agree.checked);
    toast(t("mk.unlockedToast", { name: countryName(d.row) }), "ok");
  }
  catch (e) {
    fail(e);
  }
  reload();
}

function detailView(d, view, reload) {
  const c = d.row;
  const code = c.code;
  const set = async (mode, restriction = null) => {
    try {
      await api.marketSet(code, mode, restriction);
      reload();
    }
    catch (e) {
      fail(e);
    }
  };
  const head = h("div", { class: "mk-head" },
    h("h2", { class: "section-title" }, countryName(c), h("span", { class: "mk-code" }, code)),
    h("span", { class: "mk-meta text-muted text-s" }, t("mk.asOf", { status: tOr(`mk.status.${d.status}`, d.status), date: date(d.as_of) }),
      h("span", { class: "mk-advice" }, t("mk.notAdvice"), tip(t("mk.notAdviceTip")))));
  const out = [head];
  if (c.mode === "locked") {
    out.push(h("ul", { class: "attn-list" }, attention("danger", "lock", t("mk.locked"), button(t("mk.unlock"), "mk-unlock-open", () => unlockDialog(d, reload), "sm"), t("mk.lockedTip"))));
    return out;
  }
  const mode = c.mode;
  out.push(h("div", { class: "mk-modes" },
    segmented([["off", t("mk.mode.off")], ["profile", t("mk.mode.profile")], ["restricted", t("mk.mode.restricted")]], mode, (v) => set(v, v === "restricted" ? c.restriction ?? "show_only" : null)),
    tip(t(mode === "restricted" ? "mk.restrictTip" : "mk.profileTip"))));
  if (mode === "restricted") {
    const sel = h("select", { class: "input select", name: "mk_restriction", ariaLabel: t("mk.restriction") }, ...RESTRICTIONS.map((r) => h("option", { value: r }, t(`mk.r.${r}`))));
    sel.value = c.restriction ?? "show_only";
    sel.addEventListener("change", () => set("restricted", sel.value));
    out.push(h("div", { class: "field mk-restriction" }, h("span", { class: "field-label" }, t("mk.restriction")), sel));
    if (c.restriction === "demos" && !view.demo_items)
      out.push(h("ul", { class: "attn-list" }, attention("warn", "info", t("mk.noDemos"))));
    if (c.restriction === "documents" && !view.document_items)
      out.push(h("ul", { class: "attn-list" }, attention("warn", "info", t("mk.noDocuments"))));
  }
  if (d.unlock)
    out.push(h("p", { class: "text-muted text-s" }, t("mk.unlocked", { name: d.unlock.name, date: date(d.unlock.at) }), " ", d.unlock.logged ? t("mk.logged") : t("mk.notLogged"), " ",
      h("button", { class: "link-btn", attrs: { "data-action": "mk-relock" }, onClick: () => api.marketLock(code).then(reload, fail) }, t("mk.relock"))));
  if (d.questions.some((q) => q.sets)) {
    out.push(h("section", { class: "mk-section" }, h("h3", { class: "mk-sub" }, t("mk.questions")),
      ...d.questions.filter((q) => q.sets).map((q) => {
        const box = h("input", { type: "checkbox", checked: q.yes, attrs: { "data-question": q.id } });
        box.addEventListener("change", () => api.marketAnswer(code, q.sets, box.checked).then(reload, fail));
        return h("label", { class: "check" }, box, h("span", { class: "check-box", attrs: { "aria-hidden": "true" } }, svgIcon("check")), h("span", { class: "check-label" }, q.ask));
      })));
  }
  const relevant = d.checklist.filter((x) => x.status !== "na");
  const missing = d.missing_fields;
  const focusField = (path) => {
    const el = document.querySelector(`[name="mk_${CSS.escape(path)}"]`);
    if (el instanceof HTMLElement)
      el.focus();
    else
      toast(t("mk.fixElsewhere"), "info");
  };
  out.push(h("section", { class: "mk-section" },
    h("h3", { class: "mk-sub" }, t("mk.missingTitle")),
    missing.length
      ? h("div", { class: "mk-fields" }, ...missing.filter((f) => f.editable).map((f) => fieldRow(code, f, reload)),
        ...missing.filter((f) => !f.editable).map((f) => h("p", { class: "text-s mk-path" }, tOr(`mk.field.${f.path}`, f.path))))
      : h("p", { class: "text-muted" }, t("mk.allSet"))));
  out.push(h("section", { class: "mk-section" },
    h("h3", { class: "mk-sub" }, t("mk.checklist")),
    h("ul", { class: "mk-checks" }, ...relevant.map((c) => checkRow(c, focusField)))));
  const outdated = d.review_by && new Date(d.review_by) < new Date();
  out.push(h("p", { class: "mk-foot text-muted text-s" }, t("mk.footer", { date: date(d.as_of) }),
    outdated ? h("span", null, " ", t("mk.outdated")) : null));
  return out;
}

/** Store → Markets & legal. */
export function marketsPage(content) {
  const wrap = h("div", { class: "mk" });
  content.append(wrap);
  let current = "EU";
  const render = async () => {
    let view;
    let detail;
    try {
      view = await api.markets();
      if (view.error) {
        clear(wrap);
        wrap.append(h("ul", { class: "attn-list" }, attention("danger", "warning", t("mk.profilesError"), null, view.error)));
        return;
      }
      if (!view.countries.some((c) => c.code === current))
        current = view.countries[0]?.code ?? "EU";
      detail = await api.market(current);
    }
    catch (e) {
      fail(e);
      return;
    }
    clear(wrap);
    const list = h("ul", { class: "mk-list", role: "listbox", attrs: { "aria-label": t("mk.countries") } },
      ...view.countries.map((c) => h("li", null, h("button", {
        class: `mk-row${c.code === current ? " active" : ""}`,
        role: "option",
        attrs: { "aria-selected": String(c.code === current), "data-country": c.code },
        onClick: () => {
          current = c.code;
          render();
        },
      }, stateIcon(c), h("span", { class: "mk-name" }, countryName(c)), h("span", { class: "mk-state" }, stateText(c))))));
    wrap.append(list, h("div", { class: "mk-detail" }, ...detailView(detail, view, render)));
  };
  render();
}
