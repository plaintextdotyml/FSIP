// Store settings: name and look, legal details (Impressum), markets, delivery and
// the server connection.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { attention, busy, button, check, field, input, listInput, listValue, pageHead, read, tabIntro, tabs } from "../form.js";
import { projectFolder } from "../folder.js";
import { tip } from "../shared/tip.js";
import { refreshProject } from "../main.js";
import { dialog, fail, toast } from "../ui.js";
import { legalFields } from "./legal.js";
import { lookPage } from "./look.js";
import { marketsPage } from "./markets.js";
import { communityPage } from "./community.js";
import { accessPage } from "./access.js";
import { moderationPage } from "./moderation.js";
import { serverConnectForm, serverNotes } from "./server.js";
import { serverTools, setupCard } from "../setup/status.js";

const SECTIONS = ["search", "new", "kinds", "categories", "all"];
const FILTERS = ["kind", "platform", "tag"];

export function storePage(root, app, tab) {
  const content = h("div", { class: "store-settings" });
  root.append(pageHead(t("store.title"), null),
    tabs([["general", t("store.tab.general")], ["look", t("store.tab.look")], ["legal", t("store.tab.legal")], ["markets", t("store.tab.markets")], ["community", t("store.tab.community")], ["access", t("store.tab.access")], ["moderation", t("store.tab.moderation")], ["delivery", t("store.tab.delivery")], ["server", t("store.tab.server")]], tab, (next) => go({ page: "store", tab: next })),
    content);

  const saveRow = (label, action, fn) => {
    const b = button(label, action, async () => busy(b, fn), "primary");
    return h("div", { class: "form-actions" }, b);
  };

  async function general() {
    const s = await api.storeGet();
    const items = await api.items().catch(() => []);
    // Single-title store (layout `start`): open the store on one product page.
    const opens = h("select", { class: "input select", name: "start_item" },
      h("option", { value: "" }, t("store.start.front")),
      ...items.map((r) => h("option", { value: r.id }, r.name)));
    opens.value = s.start_item ?? "";
    const suggestion = s.start_suggestion ? items.find((r) => r.id === s.start_suggestion) : null;
    const suggest = suggestion && !s.start_item
      ? h("ul", { class: "attn-list" }, attention("info", "info", t("store.start.suggest", { name: suggestion.name }), button(t("store.start.use"), "start-use", () => {
        opens.value = suggestion.id;
        opens.focus();
      }, "quiet sm")))
      : null;
    const f = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() },
      field(t("store.name"), input("name", s.name), t("store.nameHint")),
      field(t("store.publisher"), input("publisher", s.publisher)),
      field(t("store.homepage"), input("homepage", s.homepage, { placeholder: "https://" }), "", true),
      h("section", { class: "field field-wide", attrs: { "aria-labelledby": "start-title" } },
        h("h2", { class: "section-title", attrs: { id: "start-title" } }, t("store.startPage"), tip(t("store.sectionsHint"))),
        suggest,
        field(t("store.start"), opens, t("store.startHint")),
        h("div", { class: "start-grid" },
          h("fieldset", { class: "field plain-set" }, h("legend", { class: "field-label" }, t("store.sections")),
            ...SECTIONS.map((x) => check(`section_${x}`, t(`store.sec.${x}`), s.sections.includes(x)))),
          h("fieldset", { class: "field plain-set" }, h("legend", { class: "field-label" }, t("store.filters"), tip(t("store.filtersHint"))),
            ...FILTERS.map((x) => check(`filter_${x}`, t(`store.filter.${x}`), (s.filters ?? []).includes(x)))))),
      field(t("store.markets"), listInput("markets", s.markets, { placeholder: t("store.marketsAll") }), t("store.marketsHint"), true),
      field(t("store.origins"), input("origins", s.origins.join(", "), { disabled: true, class: "input mono" }), t("store.originsHint"), true),
      h("div", { class: "field field-wide" }, h("span", { class: "field-label" }, t("overview.folder"), tip(t("store.folderHint"))), projectFolder(app.project.dir)));
    content.append(f, saveRow(t("store.save"), "store-save", async () => {
      const v = read(f);
      try {
        await api.storeSet({ ...s, name: v.name, publisher: v.publisher, homepage: v.homepage, sections: SECTIONS.filter((x) => v[`section_${x}`]), filters: FILTERS.filter((x) => v[`filter_${x}`]), markets: listValue(v.markets), start_item: v.start_item ?? "" });
        toast(t("store.saved"), "ok", t("store.savedHint"));
        await refreshProject();
      }
      catch (e) {
        fail(e, f);
      }
    }));
  }

  function look() {
    lookPage(content, app);
  }

  async function legal() {
    const l = await api.legalGet();
    const f = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() }, ...legalFields(l));
    content.append(tabIntro(t("store.tab.legal"), t("store.legalIntro")), f, saveRow(t("store.save"), "legal-save", async () => {
      const v = read(f);
      try {
        await api.legalSet({ business: v.business === "business", name: v.legal_name, form: v.legal_form, address: v.address, email: v.email, phone: v.phone, register: v.register, vat_id: v.vat_id, country: v.country, support_email: v.support_email, terms_url: v.terms_url, privacy_url: v.privacy_url });
        toast(t("store.legalSaved"), "ok", t("store.savedHint"));
        await refreshProject();
      }
      catch (e) {
        fail(e, f);
      }
    }));
  }

  async function delivery() {
    const s = await api.storeGet();
    const f = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() },
      field(t("store.parallel"), input("max_parallel", String(s.max_parallel), { type: "number", min: "1", max: "32", class: "input input-num" }), t("store.parallelHint")),
      check("range", t("store.range"), s.range, t("store.rangeHint")));
    content.append(f, saveRow(t("store.save"), "delivery-save", async () => {
      const v = read(f);
      try {
        await api.storeSet({ ...s, max_parallel: Number(v.max_parallel), range: !!v.range });
        toast(t("store.saved"), "ok", t("store.savedHint"));
      }
      catch (e) {
        fail(e, f);
      }
    }));
  }

  async function server() {
    const cloud = h("div", { class: "card-panel cloud-card" },
      h("div", { class: "setup-card-head" }, svgIcon("servers", "ico ico-l"), h("h2", null, t("cloud.cardTitle"))),
      h("p", null, t("cloud.cardText")),
      h("div", { class: "form-actions" }, button(t("cloud.open"), "cloud-open", () => go({ page: "cloud" }), "", "servers")));
    content.append(cloud);
    if (!app.project.server) {
      content.append(setupCard("store"),
        h("details", { class: "advanced pair-instead" },
          h("summary", null, t("setup.pairInstead")),
          h("p", { class: "text-muted" }, t("setup.pairText")),
          serverConnectForm(app, () => go({ page: "store", tab: "server" }))));
      return;
    }
    const v = await api.serverView();
    const link = v.link;
    content.append(h("dl", { class: "kv" },
      h("dt", null, t("overview.address")), h("dd", { class: "mono" }, link.url),
      h("dt", null, t("server.device")), h("dd", null, link.device),
      h("dt", null, t("server.adminKey")), h("dd", { class: "mono" }, link.key_id.slice(0, 16)),
      h("dt", null, t("overview.role")), h("dd", null, v.info ? t(`role.${v.info.role}`) : "–")));
    if (v.error)
      content.append(h("div", { class: "note note-danger" }, svgIcon("cloud-off"), h("span", null, t("overview.unreachable"))));
    content.append(...serverNotes(v));
    const actions = h("div", { class: "form-actions" });
    if (v.online_pending?.length) {
      const trust = button(t("server.trust"), "server-trust", async () => busy(trust, async () => {
        try {
          const r = await api.serverTrust();
          toast(t("server.trusted"), "ok", t("server.trustedHint"));
          clear(content);
          content.append(...serverNotes(r));
          await refreshProject();
        }
        catch (e) {
          fail(e);
        }
      }), "primary", "key");
      actions.appendChild(trust);
    }
    actions.appendChild(button(t("server.disconnect"), "server-disconnect", async () => {
      const ok = await dialog(t("server.disconnectTitle"), [h("p", null, t("server.disconnectText"))], [{ label: t("server.disconnect"), value: "yes", kind: "danger" }], { tone: "danger", focusCancel: true });
      if (!ok)
        return;
      await api.serverDisconnect().catch(fail);
      await refreshProject();
      go({ page: "store", tab: "server" });
    }, "quiet", "cloud-off"));
    content.append(actions, ...serverTools());
    // Not reachable or nothing online yet: the wizard can (re)install on a server.
    if (v.error || !v.info?.versions.snapshot)
      content.append(setupCard("store"));
  }

  const markets = async () => marketsPage(content);
  const panels = { general, look: async () => look(), legal, markets, community: async () => communityPage(content), access: async () => accessPage(content), moderation: async () => moderationPage(content), delivery, server };
  (panels[tab] ?? general)().catch(fail);
}
