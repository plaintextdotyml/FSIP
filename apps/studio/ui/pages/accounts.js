// Accounts: grant and revoke rights, redeem codes, reports (DSA notices) and
// simple download statistics (counts only, no personal data).
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { date, number } from "../shared/format.js";
import { t, tn, tOr } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { badge } from "../shared/tiles.js";
import { justClosedBy, openMenu } from "../shared/menu.js";
import { tip } from "../shared/tip.js";
import { busy, button, check, field, input, pageHead, read, select, tabIntro, tabs, textarea } from "../form.js";
import { copyText, dialog, fail, toast } from "../ui.js";

function unix(s) {
  const n = Date.parse(s ?? "");
  return Number.isFinite(n) ? Math.floor(n / 1000) : null;
}

export function accountsPage(root, tab) {
  const content = h("div", { class: "accounts" });
  root.append(pageHead(t("acc.title"), null),
    tabs([["rights", t("acc.tab.rights")], ["codes", t("acc.tab.codes")], ["reports", t("acc.tab.reports")], ["stats", t("acc.tab.stats")]], tab, (next) => go({ page: "accounts", tab: next })),
    content);

  async function itemChoices() {
    const rows = await api.items().catch(() => []);
    return rows.map((r) => [r.id, `${r.name} (${r.id})`]);
  }

  async function rights() {
    const items = await itemChoices();
    const view = h("div");
    const f = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() },
      field(t("acc.sub_"), input("sub", "", { class: "input mono", placeholder: "user-42" }), t("acc.subHint"), true),
      field(t("acc.item"), select("item", items, items[0]?.[0])),
      field(t("acc.until"), input("valid_until", "", { type: "date" }), t("acc.untilHint")),
      field(t("acc.reason"), input("reason", ""), t("acc.reasonHint")));
    const show = (e) => {
      clear(view);
      view.append(h("h2", { class: "section-title" }, t("acc.rightsOf", { sub: e.sub })), h("p", { class: "text-s text-muted" }, t("acc.revision", { n: e.revision })));
      if (!e.items.length)
        view.appendChild(h("p", { class: "text-muted" }, t("acc.noRights")));
      for (const it of e.items)
        view.appendChild(h("div", { class: "release-row" }, h("strong", { class: "mono" }, it.item ?? "?"), h("span", null, (it.grant ?? []).join(", ")),
          it.valid_until ? h("span", { class: "text-s" }, t("acc.validUntil", { date: date(unix(it.valid_until)) })) : null,
          it.state && it.state !== "active" ? badge(tOr(`acc.state.${it.state}`, it.state), "danger") : badge(t("acc.active"), "ok")));
    };
    const v = () => read(f);
    const look = button(t("acc.lookup"), "acc-lookup", () => busy(look, () => api.accountGet(v().sub).then(show, (e) => fail(e, f))), "", "search");
    const grant = button(t("acc.grant"), "acc-grant", () => busy(grant, async () => {
      const x = v();
      try {
        show(await api.accountGrant(x.sub, x.item, x.valid_until ? `${x.valid_until}T23:59:59Z` : null));
        toast(t("acc.granted"), "ok");
      }
      catch (e) {
        fail(e, f);
      }
    }), "primary", "plus");
    const revoke = button(t("acc.revoke"), "acc-revoke", () => busy(revoke, async () => {
      const x = v();
      try {
        show(await api.accountRevoke(x.sub, x.item, x.reason || "revoked"));
        toast(t("acc.revokedToast"), "ok");
      }
      catch (e) {
        fail(e, f);
      }
    }), "quiet", "trash");
    content.append(tabIntro(t("acc.tab.rights"), t("acc.rightsIntro")), f, h("div", { class: "form-actions" }, look, grant, revoke), view);
  }

  // Codes: batches with uses, window and passphrase (Change 2027-01-J). The codes and
  // links are shown once, right after creating; the server keeps only hashes.
  async function codes() {
    const items = await itemChoices();
    // Server-tier areas can be unlocked with codes, too (Store → Access).
    const access = await api.access().catch(() => ({ spaces: [] }));
    for (const sp of access.spaces.filter((x) => x.tier === "server"))
      items.push([`space:${sp.name}`, t("codes.area", { name: sp.title })]);
    const names = Object.fromEntries(items.map(([id, label]) => [id, label.replace(/ \(.*\)$/, "")]));
    const list = h("div", { class: "code-list", role: "list" });
    const newBtn = button(t("codes.new"), "codes-new", () => createDialog(), "primary");
    content.append(h("div", { class: "section-head" },
      h("h2", { class: "section-title tab-intro" }, t("acc.tab.codes"), tip(t("codes.intro"))), newBtn), list);

    async function load() {
      const batches = await api.codesList();
      clear(list);
      if (!batches.length) {
        list.append(h("div", { class: "state-empty state-empty-inline" }, svgIcon("ticket"),
          h("strong", null, t("codes.empty")), h("span", { class: "text-muted" }, t("codes.emptyHint"))));
        return;
      }
      for (const b of batches)
        list.append(row(b));
    }

    function stateBadge(b) {
      if (b.state === "revoked")
        return badge(t("codes.state.revoked"), "muted");
      if (b.paused_codes > 0)
        return badge(t("codes.state.paused"), "warn");
      if (b.state === "ended")
        return badge(t("codes.state.ended"), "muted");
      if (b.state === "scheduled")
        return badge(t("codes.state.scheduled"), "info");
      return badge(t("codes.state.active"), "ok");
    }

    function row(b) {
      const total = b.count * b.max_redemptions;
      const areas = (b.spaces ?? []).map((id) => t("codes.area", { name: access.spaces.find((x) => x.id === id)?.title ?? id }));
      const what = [...b.items.map((g) => names[g.item] ?? g.item), ...areas].join(", ");
      const more = h("button", { class: "btn btn-quiet btn-sm btn-icon", title: t("codes.more"), ariaLabel: t("codes.moreFor", { label: b.label || what }), attrs: { "aria-haspopup": "menu", "aria-expanded": "false", "data-action": `codes-more-${b.id}` } }, svgIcon("more"));
      more.addEventListener("click", () => {
        if (justClosedBy(more))
          return;
        openMenu({ label: t("codes.moreFor", { label: b.label || what }), anchor: more, items: [
          { label: t("codes.revokeDots"), icon: "trash", danger: true, disabled: b.state === "revoked", onSelect: () => revoke(b, what) },
        ] });
      });
      const facts = [
        b.redeem_until ? t("codes.until", { date: date(unix(b.redeem_until)) }) : null,
        b.passphrase ? t("codes.withPassphrase") : null,
      ].filter(Boolean);
      return h("div", { class: `code-row${b.state === "revoked" ? " is-revoked" : ""}`, role: "listitem", attrs: { "data-batch": b.id } },
        h("span", { class: "code-name" }, h("strong", null, b.label || what), h("span", { class: "text-s text-muted" }, b.label ? what : t("codes.created", { date: date(unix(b.created_at)) }))),
        h("span", { class: "text-s text-muted" }, facts.join(", ")),
        h("span", { class: "code-uses num" }, t("codes.uses", { n: number(b.redemptions), total: number(total) })),
        h("span", { class: "code-state" }, stateBadge(b)),
        h("span", { class: "row-actions" }, more));
    }

    async function revoke(b, what) {
      const end = check("end_rights", t("codes.alsoEnd"), false, t("codes.alsoEndTip"));
      const ok = await dialog(t("codes.revokeTitle", { label: b.label || what }), [h("p", null, t("codes.revokeText")), end],
        [{ label: t("codes.revoke"), value: "yes", kind: "danger", action: "codes-revoke" }], { tone: "danger", focusCancel: true });
      if (!ok)
        return;
      try {
        const r = await api.codesRevoke(b.id, end.querySelector("input").checked);
        toast(r.ended ? tn("codes.revokedEnded", r.ended) : t("codes.revoked"), "ok");
        await load();
      }
      catch (e) {
        fail(e);
      }
    }

    async function createDialog() {
      const pass = input("passphrase", "", { autocomplete: "off", spellcheck: false });
      const gen = button(t("codes.generate"), "codes-generate", async () => { pass.value = await api.codesPassphrase(); }, "quiet");
      const f = h("form", { class: "form-grid form-dialog", onSubmit: (e) => e.preventDefault() },
        field(t("codes.label"), input("label", "", { placeholder: t("codes.labelPh") })),
        field(t("acc.item"), select("item", items, items[0]?.[0])),
        field(t("acc.count"), input("count", "10", { type: "number", min: "1", max: "1000", class: "input input-num" })),
        field(t("codes.usesPer"), input("uses", "1", { type: "number", min: "1", max: "100000", class: "input input-num" }), t("codes.usesTip")),
        field(t("codes.redeemUntil"), input("redeem_until", "", { type: "date" }), t("codes.redeemUntilTip")),
        field(t("codes.accessUntil"), input("valid_until", "", { type: "date" }), t("codes.accessUntilTip")),
        field(t("codes.passphrase"), h("span", { class: "input-row" }, pass, gen), t("codes.passphraseTip"), true));
      const ok = await dialog(t("codes.newTitle"), [f], [{ label: t("codes.create"), value: "yes", kind: "primary", action: "codes-create" }], { cls: "dialog-wide" });
      if (!ok)
        return;
      const x = read(f);
      try {
        const r = await api.codesCreate({ label: x.label, item: x.item, count: Number(x.count), uses: Number(x.uses),
          redeem_until: x.redeem_until || null, valid_until: x.valid_until || null, passphrase: x.passphrase || null });
        await load();
        await resultDialog(r, x.passphrase);
      }
      catch (e) {
        fail(e);
      }
    }

    async function resultDialog(r, passphrase) {
      const text = r.codes.join("\n");
      const area = textarea("codes", text, Math.min(10, r.codes.length + 1), { readOnly: true });
      area.classList.add("mono");
      const actions = h("div", { class: "form-actions" },
        button(t("codes.copyCodes"), "codes-copy", () => copyText(text), "", "copy"),
        r.links.length ? button(t("codes.copyLinks"), "codes-copy-links", () => copyText(r.links.join("\n")), "", "link") : null,
        button(t("codes.copyCsv"), "codes-copy-csv", () => copyText(r.csv), "quiet"),
        passphrase ? button(t("codes.copyPassphrase"), "codes-copy-pass", () => copyText(passphrase), "quiet", "key") : null);
      const lines = h("ul", { class: "attn-list" },
        h("li", { class: "attn attn-warn" }, svgIcon("warning"), h("span", { class: "attn-text" }, t("codes.once"))),
        passphrase ? h("li", { class: "attn attn-info" }, svgIcon("key"), h("span", { class: "attn-text" }, t("codes.sendSeparately"))) : null);
      await dialog(tn("codes.createdTitle", r.codes.length), [lines, area, actions], [{ label: t("codes.done"), value: true, kind: "primary" }], { noCancel: true, cls: "dialog-wide" });
    }

    await load();
  }

  async function reports() {
    const list = await api.reports();
    content.append(tabIntro(t("acc.tab.reports"), t("acc.reportsIntro")));
    if (!list.reports.length) {
      content.append(h("p", { class: "text-muted" }, t("acc.noReports")));
      return;
    }
    for (const r of list.reports) {
      const q = r.request ?? {};
      const s = r.response ?? {};
      const box = h("div", { class: "report-card" });
      const f = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() },
        field(t("acc.status"), select(`status_${s.report_id}`, ["received", "in_review", "action_taken", "rejected", "closed"].map((x) => [x, tOr(`acc.st.${x}`, x)]), s.status ?? "received")),
        field(t("acc.decision"), input(`decision_${s.report_id}`, typeof s.decision === "string" ? s.decision : (s.decision?.en ?? Object.values(s.decision ?? {})[0] ?? "")), t("acc.decisionHint"), true));
      const save = button(t("acc.reportSave"), `report-save-${s.report_id}`, () => busy(save, async () => {
        const x = read(f);
        try {
          await api.reportUpdate(s.report_id, x[`status_${s.report_id}`], x[`decision_${s.report_id}`] || null);
          toast(t("acc.reportSaved"), "ok");
        }
        catch (e) {
          fail(e, f);
        }
      }), "", "check");
      box.append(h("div", { class: "report-head" }, h("strong", null, tOr(`acc.cat.${q.reason}`, q.reason ?? "?")), h("span", { class: "mono text-s" }, q.item ?? ""), badge(tOr(`acc.st.${s.status}`, s.status ?? ""), "muted"), h("span", { class: "text-s text-muted" }, s.received_at ? date(unix(s.received_at)) : "")),
        h("p", { class: "report-text" }, String(q.explanation ?? "")),
        f, h("div", { class: "form-actions" }, save));
      content.append(box);
    }
  }

  async function stats() {
    const s = await api.stats();
    const rows = Object.entries(s.items ?? {}).sort((a, b) => b[1].total - a[1].total);
    content.append(tabIntro(t("acc.tab.stats"), t("acc.statsIntro")));
    if (!rows.length) {
      content.append(h("p", { class: "text-muted" }, t("acc.noStats")));
      return;
    }
    const max = Math.max(1, ...rows.map(([, v]) => v.total));
    content.append(h("table", { class: "table" },
      h("thead", null, h("tr", null, h("th", null, t("acc.item")), h("th", { class: "num" }, t("acc.downloads")), h("th", null, t("acc.last7")))),
      h("tbody", null, ...rows.map(([id, v]) => {
        const days = Object.entries(v.days ?? {}).sort().slice(-7).reduce((a, [, n]) => a + n, 0);
        const bar = h("span", { class: "bar" });
        bar.style.width = `${Math.round((v.total / max) * 100)}%`;
        return h("tr", null, h("td", { class: "mono" }, id), h("td", { class: "num" }, number(v.total)), h("td", null, h("span", { class: "bar-track" }, bar), " ", number(days)));
      }))));
  }

  const panels = { rights, codes, reports, stats };
  (panels[tab] ?? rights)().catch((e) => {
    clear(content);
    content.append(h("div", { class: "note note-warn" }, svgIcon("cloud-off"), h("span", null, t("acc.needServer"))));
    fail(e);
  });
}
