// Store → Access (spaces@1, realms@1): areas that only people with a link or a code
// see, and items only for signed-in accounts. The link tier ("static") needs no
// server but is weaker; the core keeps link secrets encrypted and shows a new link
// and its passphrase exactly once.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t, tn } from "../shared/i18n/index.js";
import { tip } from "../shared/tip.js";
import { openMenu, justClosedBy } from "../shared/menu.js";
import { attention, busy, button, field, input, read, tabIntro } from "../form.js";
import { copyText, dialog, fail, toast } from "../ui.js";
import { go } from "../shared/nav.js";

const radioMark = () => h("span", { class: "check-box check-radio", attrs: { "aria-hidden": "true" } });
const date = (s) => (s ? new Date(s).toLocaleDateString() : "");

function tierBadge(tier) {
  return tier === "server"
    ? h("span", { class: "badge badge-ok" }, t("ax.tier.server"))
    : h("span", { class: "badge badge-warn" }, t("ax.tier.static"));
}

/** Store → Access. */
export async function accessPage(content) {
  const wrap = h("div", { class: "ax" });
  content.append(tabIntro(t("store.tab.access"), t("ax.intro")), wrap);
  let v = await api.access();

  const paint = () => {
    clear(wrap);
    const head = h("div", { class: "section-head" },
      h("h2", { class: "section-title" }, t("ax.areas"), tip(t("ax.areasTip"))),
      button(t("ax.newArea"), "ax-new-area", () => createArea(), "primary"));
    wrap.append(head);
    if (!v.spaces.length)
      wrap.append(h("p", { class: "text-muted" }, t("ax.noAreas")));
    for (const sp of v.spaces)
      wrap.append(areaBlock(sp));
    wrap.append(itemsBlock(), leakBlock());
  };

  function areaBlock(sp) {
    const more = h("button", { class: "btn btn-quiet btn-sm btn-icon", title: t("ax.more"), ariaLabel: t("ax.moreFor", { name: sp.title }), attrs: { "aria-haspopup": "menu", "aria-expanded": "false", "data-action": `ax-more-${sp.name}` } }, svgIcon("more"));
    more.addEventListener("click", () => {
      if (justClosedBy(more))
        return;
      openMenu({ label: t("ax.moreFor", { name: sp.title }), anchor: more, items: [
        sp.tier === "static" ? { label: t("ax.newLinkDots"), icon: "link", onSelect: () => newLink(sp) } : { label: t("ax.codesDots"), icon: "key", onSelect: () => go({ page: "accounts", tab: "codes" }) },
        { label: t("ax.rotateDots"), icon: "refresh", onSelect: () => rotate(sp) },
      ] });
    });
    const items = sp.items.length;
    const box = h("section", { class: "ax-area", attrs: { "data-area": sp.name } },
      h("div", { class: "ax-area-head" },
        h("span", { class: "ax-area-name" }, h("strong", null, sp.title), h("span", { class: "text-s text-muted mono" }, sp.name)),
        tierBadge(sp.tier),
        h("span", { class: "text-s text-muted" }, tn("ax.itemsCount", items)),
        h("span", { class: "row-actions" }, more)));
    const notes = [];
    if (sp.tier === "static")
      notes.push(attention("warn", "warning", t("ax.staticWeak"), null, t("ax.staticWeakTip")));
    if (sp.rotation_due)
      notes.push(attention("info", "refresh", t("ax.rotateDue"), button(t("ax.rotate"), `ax-rotate-${sp.name}`, () => rotate(sp), "quiet sm"), t("ax.rotateDueTip")));
    if (notes.length)
      box.append(h("ul", { class: "attn-list" }, ...notes));
    if (sp.tier === "static") {
      const rows = sp.links.map((l) => linkRow(sp, l));
      box.append(rows.length
        ? h("div", { class: "ax-links", role: "list" }, ...rows)
        : h("p", { class: "text-s text-muted" }, t("ax.noLinks")));
    }
    return box;
  }

  function linkRow(sp, l) {
    const state = l.revoked
      ? h("span", { class: "badge badge-muted" }, t("ax.link.revoked"))
      : h("span", { class: "badge badge-ok" }, t("ax.link.active"));
    const revoke = l.revoked ? null : button(t("ax.revoke"), `ax-revoke-${l.locator}`, () => revokeLink(l), "quiet sm");
    return h("div", { class: `ax-link${l.revoked ? " is-revoked" : ""}`, role: "listitem" },
      h("span", { class: "ax-link-name" }, l.label || t("ax.link.unnamed")),
      h("span", { class: "text-s text-muted" }, t("ax.link.created", { date: date(l.created) })),
      h("span", { class: "text-s text-muted" }, l.passphrase ? t("ax.link.withPass") : t("ax.link.noPass")),
      state,
      h("span", { class: "row-actions" }, revoke));
  }

  function itemsBlock() {
    const choices = [["public", t("ax.place.public")], ["members", t("ax.place.members")], ...v.spaces.map((s) => [s.name, s.title])];
    const rows = v.items.map((it) => {
      const sel = h("select", { class: "input select", name: `place_${it.id}`, attrs: { "aria-label": t("ax.placeFor", { name: it.name }) } },
        ...choices.map(([val, label]) => h("option", { value: val }, label)));
      sel.value = it.place;
      sel.addEventListener("change", async () => {
        try {
          v = await api.accessPlace(it.id, sel.value);
          toast(t("ax.placed"), "ok", t("ax.placedHint"));
          paint();
        }
        catch (e) {
          sel.value = it.place;
          fail(e);
        }
      });
      return h("div", { class: "item-row ax-item", role: "listitem" },
        h("span", { class: "ax-item-name" }, h("strong", null, it.name), h("span", { class: "text-s text-muted mono" }, it.id)),
        sel);
    });
    return h("section", { class: "ax-items" },
      h("h2", { class: "section-title" }, t("ax.items"), tip(v.has_server ? t("ax.itemsTip") : t("ax.itemsTipNoServer"))),
      rows.length ? h("div", { role: "list" }, ...rows) : h("p", { class: "text-muted" }, t("ax.noItems")));
  }

  function leakBlock() {
    const out = h("ul", { class: "attn-list" });
    const run = button(t("ax.leakCheck"), "ax-leak-check", () => busy(run, async () => {
      clear(out);
      try {
        const r = await api.accessLeakCheck();
        if (r.ok)
          out.append(attention("ok", "check", t("ax.leakNone")));
        else if (r.leaks.length)
          out.append(...r.leaks.map((l) => attention("danger", "warning", t("ax.leakFound", { file: l.file, item: l.item }), null, t("ax.leakFoundTip"))));
        else
          out.append(attention("warn", "warning", t("ax.leakUnchecked"), null, r.error ?? ""));
      }
      catch (e) {
        fail(e);
      }
    }), "quiet", "shield");
    return h("section", { class: "ax-leak" },
      h("h2", { class: "section-title" }, t("ax.leak"), tip(t("ax.leakTip"))),
      h("div", { class: "form-actions" }, run), out);
  }

  async function createArea() {
    const tierServer = h("input", { type: "radio", name: "tier", value: "server", checked: v.has_server, disabled: !v.has_server });
    const tierStatic = h("input", { type: "radio", name: "tier", value: "static", checked: !v.has_server });
    const warn = h("ul", { class: "attn-list" }, attention("warn", "warning", t("ax.staticWeak"), null, t("ax.staticWeakTip")));
    const sync = () => { warn.hidden = !tierStatic.checked; };
    tierServer.addEventListener("change", sync);
    tierStatic.addEventListener("change", sync);
    sync();
    const f = h("form", { class: "form-grid form-dialog", onSubmit: (e) => e.preventDefault() },
      field(t("ax.title"), input("title", "", { placeholder: t("ax.titlePh"), maxLength: 80 }), t("ax.titleTip")),
      field(t("ax.name"), input("name", "", { class: "input mono", placeholder: "patrons", maxLength: 40 }), t("ax.nameTip")),
      h("fieldset", { class: "field field-wide plain-set" }, h("legend", { class: "field-label" }, t("ax.tier")),
        h("label", { class: "check" }, tierServer, radioMark(), h("span", null, t("ax.tier.serverLong")), tip(v.has_server ? t("ax.tier.serverTip") : t("ax.tier.needsServer"))),
        h("label", { class: "check" }, tierStatic, radioMark(), h("span", null, t("ax.tier.staticLong")), tip(t("ax.tier.staticTip")))),
      h("div", { class: "field field-wide" }, warn));
    const ok = await dialog(t("ax.newAreaTitle"), [f], [{ label: t("ax.create"), value: "yes", kind: "primary", action: "ax-create" }], { cls: "dialog-wide" });
    if (!ok)
      return;
    const x = read(f);
    try {
      v = await api.accessCreate(x.name.trim(), x.title.trim(), tierStatic.checked ? "static" : "server");
      toast(t("ax.created"), "ok");
      paint();
    }
    catch (e) {
      fail(e);
    }
  }

  async function newLink(sp) {
    const mode = { value: "generate" };
    const own = input("passphrase", "", { type: "password", autocomplete: "new-password" });
    const show = h("button", { type: "button", class: "btn btn-quiet btn-sm", attrs: { "aria-pressed": "false", "data-action": "ax-show-pass" }, onClick: () => {
      const on = own.type === "password";
      own.type = on ? "text" : "password";
      show.setAttribute("aria-pressed", String(on));
      show.textContent = on ? t("ax.hide") : t("ax.show");
    } }, t("ax.show"));
    const ownRow = h("div", { class: "field field-wide" }, h("span", { class: "input-row" }, own, show),
      h("span", { class: "field-hint" }, t("ax.passMin", { n: String(v.passphrase_min_chars) })));
    const radios = ["generate", "own", "none"].map((m) => {
      const r = h("input", { type: "radio", name: "pass_mode", value: m, checked: m === "generate" });
      r.addEventListener("change", () => { mode.value = m; ownRow.hidden = m !== "own"; });
      return h("label", { class: "check" }, r, radioMark(), h("span", null, t(`ax.pass.${m}`)), m === "none" ? tip(t("ax.pass.noneTip")) : null);
    });
    ownRow.hidden = true;
    const f = h("form", { class: "form-grid form-dialog", onSubmit: (e) => e.preventDefault() },
      field(t("ax.linkLabel"), input("label", "", { placeholder: t("ax.linkLabelPh"), maxLength: 80 }), t("ax.linkLabelTip")),
      field(t("ax.linkDays"), input("days", "", { type: "number", min: "0", max: "3650", class: "input input-num" }), t("ax.linkDaysTip")),
      h("fieldset", { class: "field field-wide plain-set" }, h("legend", { class: "field-label" }, t("ax.passphrase"), tip(t("ax.passphraseTip"))), ...radios),
      ownRow,
      h("div", { class: "field field-wide" }, h("ul", { class: "attn-list" }, attention("warn", "warning", t("ax.staticWeak"), null, t("ax.staticWeakTip")))));
    const ok = await dialog(t("ax.newLinkTitle", { name: sp.title }), [f], [{ label: t("ax.createLink"), value: "yes", kind: "primary", action: "ax-create-link" }], { cls: "dialog-wide" });
    if (!ok)
      return;
    const x = read(f);
    try {
      const r = await api.accessLink({ space: sp.name, label: x.label.trim(), passphrase_mode: mode.value, passphrase: own.value, days: Number(x.days || 0) });
      own.value = "";
      v = await api.access();
      paint();
      await linkResult(r);
    }
    catch (e) {
      fail(e);
    }
  }

  async function linkResult(r) {
    const link = input("link", r.link, { readOnly: true, class: "input mono" });
    const rows = [
      h("ul", { class: "attn-list" },
        attention("warn", "warning", t("ax.once")),
        r.passphrase ? attention("info", "key", t("ax.sendSeparately")) : null),
      field(t("ax.link"), h("span", { class: "input-row" }, link, button(t("ax.copy"), "ax-copy-link", () => copyText(r.link), "quiet sm", "copy")), "", true),
    ];
    if (r.passphrase) {
      const pass = input("passphrase", r.passphrase, { readOnly: true, class: "input mono" });
      rows.push(field(t("ax.passphrase"), h("span", { class: "input-row" }, pass, button(t("ax.copy"), "ax-copy-pass", () => copyText(r.passphrase), "quiet sm", "copy")), "", true));
    }
    rows.push(h("p", { class: "text-s text-muted" }, t("ax.publishToUse")));
    await dialog(t("ax.linkCreated"), rows, [{ label: t("ax.done"), value: true, kind: "primary" }], { noCancel: true, cls: "dialog-wide" });
  }

  async function revokeLink(l) {
    const rot = h("input", { type: "checkbox", name: "rotate", checked: true });
    const ok = await dialog(t("ax.revokeTitle", { name: l.label || t("ax.link.unnamed") }),
      [h("p", null, t("ax.revokeText")), h("label", { class: "check" }, rot, h("span", { class: "check-box", attrs: { "aria-hidden": "true" } }, svgIcon("check")), h("span", null, t("ax.revokeRotate")), tip(t("ax.revokeRotateTip")))],
      [{ label: t("ax.revoke"), value: "yes", kind: "danger", action: "ax-revoke" }], { tone: "danger", focusCancel: true });
    if (!ok)
      return;
    try {
      v = await api.accessRevoke(l.locator, rot.checked);
      toast(t("ax.revoked"), "ok", t("ax.publishToUse"));
      paint();
    }
    catch (e) {
      fail(e);
    }
  }

  async function rotate(sp) {
    const ok = await dialog(t("ax.rotateTitle", { name: sp.title }), [h("p", null, t("ax.rotateText"))],
      [{ label: t("ax.rotate"), value: "yes", kind: "primary", action: "ax-rotate" }]);
    if (!ok)
      return;
    try {
      v = await api.accessRotate(sp.name);
      toast(t("ax.rotated"), "ok", t("ax.publishToUse"));
      paint();
    }
    catch (e) {
      fail(e);
    }
  }

  paint();
}
