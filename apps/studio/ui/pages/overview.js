// Overview: a few figures, what needs attention (one line each), store and server.
import { syncBanner } from "../sync.js";
import { api } from "../api.js";
import { clear, h } from "../shared/dom.js";
import { date, relative } from "../shared/format.js";
import { t } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { attention, busy, button, pageHead } from "../form.js";
import { projectFolder } from "../folder.js";
import { resetWizard } from "../setup/state.js";
import { fail } from "../ui.js";

function kv(rows) {
  return h("dl", { class: "kv" }, ...rows.filter(([, v]) => v !== null && v !== undefined && v !== "").flatMap(([k, v, cls]) => [h("dt", null, k), h("dd", { class: cls ?? "" }, v)]));
}

function unix(s) {
  const n = Date.parse(s);
  return Number.isFinite(n) ? Math.floor(n / 1000) : null;
}

function startSetup() {
  resetWizard("install", "store");
  go({ page: "setup", purpose: "install", step: "connect", from: "store" });
}

/// One figure of the overview: value large, label small.
function metric(label, value, tone = "") {
  const v = h("span", { class: `metric-value${tone ? " text-" + tone : ""}` }, value);
  return { el: h("div", { class: "metric" }, h("span", { class: "metric-label" }, label), v), set: (x, tn2 = "") => {
    v.textContent = x;
    v.className = `metric-value${tn2 ? " text-" + tn2 : ""}`;
  } };
}

export function overviewPage(root, app) {
  const p = app.project;
  const body = h("div", { class: "overview" });
  root.append(pageHead(p.name, p.origins.join(", "), button(t("overview.publish"), "go-publish", () => go({ page: "publish" }), "primary")), body);
  root.querySelector(".page-sub")?.classList.add("mono");
  const items = metric(t("overview.items"), String(p.items));
  const published = metric(t("overview.published"), p.published_snapshot ? t("overview.snapshotV", { v: p.published_snapshot }) : t("overview.never"));
  const pending = metric(t("overview.pending"), "–");
  const online = metric(t("overview.server"), p.server ? "–" : t("overview.noServerShort"), p.server ? "" : "warn");
  api.syncStatus().then((s) => pending.set(String((s.pending_items ?? 0) + (s.pending_store ? 1 : 0))), () => undefined);
  const todo = h("ul", { class: "attn-list" });
  // Checked on opening: is the server where this project left it?
  const sync = p.server ? syncBanner(() => go({ page: "overview" }), true) : null;
  if (!p.server)
    todo.appendChild(attention("warn", "cloud-off", t("overview.noServer"), button(t("setup.start"), "go-setup", startSetup, "sm")));
  if (!p.legal_complete)
    todo.appendChild(attention(p.business ? "danger" : "warn", "warning", t(p.business ? "overview.legalBusiness" : "overview.legalPrivate"), button(t("overview.fillLegal"), "go-legal", () => go({ page: "store", tab: "legal" }), "sm")));
  if (p.root_keys_local > 0)
    todo.appendChild(attention("warn", "key", t("overview.rootLocal"), button(t("overview.backup"), "go-backup", () => go({ page: "keys", tab: "backup" }), "sm"), t("overview.rootLocalTip")));
  if (p.items === 0)
    todo.appendChild(attention("info", "info", t("overview.noItems"), button(t("items.new"), "go-new-item", () => go({ page: "item", id: null }), "sm")));
  const serverCard = h("section", { class: "section" }, h("h2", { class: "section-title" }, t("overview.server")), h("p", { class: "text-muted" }, t("common.loading")));
  body.append(
    h("div", { class: "metrics" }, items.el, published.el, pending.el, online.el),
    sync,
    todo,
    h("div", { class: "overview-grid" },
      h("section", { class: "section" }, h("h2", { class: "section-title" }, t("overview.store")), kv([
        [t("overview.serverId"), p.server_id, "mono"],
        [t("overview.root"), t("overview.rootV", { v: p.root_version, until: date(unix(p.root_expires)) })],
        [t("overview.timestamp"), p.timestamp_by_server ? t("overview.tsServer") : t("overview.tsLocal")],
        [t("overview.folder"), projectFolder(p.dir)],
      ])),
      serverCard));
  if (!p.server) {
    clear(serverCard);
    serverCard.append(h("h2", { class: "section-title" }, t("overview.server")), h("p", { class: "text-muted" }, t("overview.noServerShort")),
      h("div", { class: "form-actions" }, button(t("setup.start"), "overview-setup", startSetup, "primary"),
        button(t("setup.pairInstead"), "go-connect", () => go({ page: "store", tab: "server" }), "quiet")));
    return;
  }
  const paintServer = (v) => {
    clear(serverCard);
    serverCard.append(h("h2", { class: "section-title" }, t("overview.server")));
    if (!v || v.error) {
      online.set(t("overview.offline"), "danger");
      const check = button(t("overview.checkConnection"), "overview-check", () => busy(check, () => api.serverView().then(paintServer, fail)), "", "refresh");
      serverCard.append(
        h("dl", { class: "kv" }, h("dt", null, t("overview.address")), h("dd", { class: "mono" }, v?.link?.url ?? "")),
        h("ul", { class: "attn-list" }, attention("danger", "cloud-off", t("overview.unreachable"), null, t("overview.unreachableHint"))),
        h("div", { class: "form-actions" }, check, button(t("setup.start"), "overview-setup", startSetup, "quiet")));
      return;
    }
    const i = v.info;
    const ts = unix(i.versions.timestamp_expires ?? "");
    online.set(t("overview.online"), "ok");
    serverCard.append(kv([
      [t("overview.address"), v.link.url, "mono"],
      [t("overview.role"), t(`role.${i.role}`)],
      [t("overview.live"), i.versions.snapshot ? t("overview.snapshotV", { v: i.versions.snapshot }) : t("overview.never")],
      [t("overview.tsValid"), ts ? relative(ts) : null],
      [t("overview.renew"), v.online_trusted ? t("overview.autoRenew") : t("overview.manualRenew")],
      [t("overview.audit"), i.audit_head ? t("overview.auditN", { n: i.audit_head.seq }) : null],
    ]));
    if (v.areas_expire)
      serverCard.append(h("ul", { class: "attn-list" }, attention("warn", "clock", t("overview.areasExpire", { date: date(unix(v.areas_expire)) }),
        button(t("overview.publish"), "overview-publish-areas", () => go({ page: "publish" }), "sm"), t("overview.areasExpireHint"))));
    if (!i.versions.snapshot)
      serverCard.append(h("ul", { class: "attn-list" }, attention("info", "info", p.items ? t("overview.notLive") : t("overview.notLiveEmpty"),
        button(t("overview.publish"), "overview-publish-first", () => go({ page: "publish" }), "sm"))));
  };
  api.serverView().then(paintServer, () => paintServer(null));
}
