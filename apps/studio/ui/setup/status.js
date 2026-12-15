// Store, Server: status from the server's admin interface (version, uptime,
// memory, latest warnings and errors) and the SSH actions “Update server program”
// and “Remove FSIP from server”.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { bytes, date, clock, duration } from "../shared/format.js";
import { go } from "../shared/nav.js";
import { busy, button, section } from "../form.js";
import { fail } from "../ui.js";
import { facts, note } from "./common.js";
import { resetWizard } from "./state.js";
import { diagnosisSection } from "./diagnose.js";

function statusFacts(v) {
  const s = v.status;
  const rows = [
    [t("srv.version"), s.version, "mono"],
    s.uptime_secs !== null && s.uptime_secs !== undefined ? [t("srv.uptime"), duration(s.uptime_secs)] : null,
    s.memory_bytes ? [t("srv.memory"), bytes(s.memory_bytes)] : null,
  ];
  const out = [facts(rows)];
  if (v.bundled_version && v.bundled_version !== s.version)
    out.push(note("info", t("srv.updateAvailable", { version: v.bundled_version })));
  out.push(h("h3", { class: "subhead" }, t("srv.recent")));
  if (!s.recent.length)
    out.push(h("p", { class: "text-muted text-s" }, t("srv.recentNone")));
  else
    out.push(h("ul", { class: "log-lines" }, ...s.recent.slice().reverse().map((l) =>
      h("li", { class: l.level === "error" ? "log-error" : "log-warn" },
        h("span", { class: "log-time text-muted text-xs" }, `${date(l.time)} ${clock(l.time)}`),
        h("span", { class: `badge ${l.level === "error" ? "badge-danger" : "badge-warn"}` }, l.level),
        h("span", { class: "mono text-s" }, l.message)))));
  return out;
}

/** Status panel and SSH actions for a connected server. */
export function serverTools() {
  const box = h("div", { class: "status-box" });
  const load = button(t("srv.statusLoad"), "server-status", async () => busy(load, async () => {
    try {
      const v = await api.serverStatus();
      clear(box);
      box.append(...statusFacts(v));
    }
    catch (e) {
      fail(e);
    }
  }), "", "refresh");
  const start = (purpose) => {
    resetWizard(purpose, "store");
    go({ page: "setup", purpose, step: "connect", from: "store" });
  };
  return [
    diagnosisSection(),
    section(t("srv.status"), h("p", { class: "text-muted text-s" }, t("srv.statusSub")), box, h("div", { class: "form-actions" }, load)),
    section(t("srv.program"), h("p", { class: "text-muted" }, t("srv.programText")),
      h("div", { class: "form-actions" }, button(t("setup.title.update"), "server-update", () => start("update"), "", "update"))),
    section(t("srv.remove"), h("p", { class: "text-muted" }, t("srv.removeText")),
      h("div", { class: "form-actions" }, button(t("setup.title.remove"), "server-remove", () => start("remove"), "danger", "trash"))),
  ];
}

/** Entry point when no server is connected yet. */
export function setupCard(from) {
  return h("div", { class: "card-panel card-panel-accent setup-card" },
    h("div", { class: "setup-card-head" }, svgIcon("servers", "ico ico-l"), h("h2", null, t("setup.start"))),
    h("p", null, t("setup.startText")),
    h("div", { class: "form-actions" }, button(t("setup.start"), "setup-start", () => {
      resetWizard("install", from);
      go({ page: "setup", purpose: "install", step: "connect", from });
    }, "primary", "servers")));
}
