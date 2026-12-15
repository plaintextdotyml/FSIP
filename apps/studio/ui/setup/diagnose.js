// Store, Server, Diagnosis: checks the store like a client from the internet (DNS,
// certificate, fsip.json, timestamp) and through the admin interface (version,
// storage, latest errors), compares both and says what to do. “Copy report” gives a
// text without secrets for support. “Check over SSH…” reads the server's own check,
// the store folder and the service log (read only, after the usual host key check).
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { copyText } from "../shared/feedback.js";
import { go } from "../shared/nav.js";
import { busy, button, section } from "../form.js";
import { fail } from "../ui.js";
import { resetWizard, wiz } from "./state.js";

const TONE = { ok: "ok", info: "info", warn: "warn", error: "danger" };
const ICON = { ok: "check", info: "info", warn: "warning", error: "warning" };

/** One finding as a row: what is, what to do, technical details. */
export function findingRow(f) {
  const tone = TONE[f.level] ?? "info";
  const details = f.detail
    ? h("details", { class: "diag-detail" }, h("summary", { class: "text-xs text-muted" }, t("diag.details")), h("pre", { class: "mono text-xs" }, f.detail))
    : null;
  return h("li", { class: `issue issue-${tone} diag-${f.level}`, attrs: { "data-finding": f.id } },
    svgIcon(ICON[f.level] ?? "info"),
    h("div", { class: "grow" },
      h("strong", null, t(`diag.${f.id}`, f.params)),
      f.level === "ok" ? null : h("p", { class: "text-s text-muted" }, t(`diag.${f.id}.fix`, f.params)),
      details));
}

/** Plain-text report for support (no secrets: the core never puts any in findings). */
export function reportText(d, ssh) {
  const mark = { ok: "[ok]", info: "[info]", warn: "[warn]", error: "[error]" };
  const lines = [t("diag.reportHead", { domain: d.domain, time: d.time }), ""];
  for (const f of d.findings) {
    lines.push(`${mark[f.level] ?? "[?]"} ${t(`diag.${f.id}`, f.params)}`);
    if (f.level !== "ok")
      lines.push(`    ${t(`diag.${f.id}.fix`, f.params)}`);
    if (f.detail)
      lines.push(`    ${f.detail.replace(/\n/g, "\n    ")}`);
  }
  if (ssh) {
    lines.push("", t("diag.sshHead", { host: ssh.host }));
    for (const s of ssh.sections)
      lines.push("", `## ${s.name}`, s.text.trimEnd());
  }
  return lines.join("\n");
}

function summary(d) {
  return d.online
    ? h("div", { class: "note note-ok diag-summary" }, svgIcon("check"), h("span", null, t("diag.online", { domain: d.domain })))
    : h("div", { class: "note note-danger diag-summary" }, svgIcon("warning"), h("span", null, t("diag.offline", { domain: d.domain })));
}

function sshBlock(ssh) {
  return h("div", { class: "diag-ssh" },
    h("h3", { class: "subhead" }, t("diag.sshHead", { host: ssh.host })),
    ...ssh.sections.map((s) => h("details", { class: "diag-section", open: s.name === "check" },
      h("summary", null, t(`diag.sec.${s.name === "check" || s.name === "folders" || s.name === "config" || s.name === "journal" ? s.name : "other"}`)),
      h("pre", { class: "mono text-xs log-pre" }, s.text.trimEnd() || t("diag.sshEmpty")))));
}

/** Section “Diagnosis” on Store, Server. */
export function diagnosisSection() {
  const box = h("div", { class: "diag-box" });
  let last = null;
  const copy = button(t("diag.copy"), "diag-copy", () => {
    if (last)
      copyText(reportText(last, wiz.sshReport));
  }, "", "copy");
  copy.disabled = true;
  function paint(d) {
    last = d;
    clear(box);
    box.append(summary(d), h("ul", { class: "issues diag-list" }, ...d.findings.map(findingRow)));
    if (wiz.sshReport)
      box.append(sshBlock(wiz.sshReport));
    copy.disabled = false;
  }
  const run = button(t("diag.run"), "diag-run", async () => busy(run, async () => {
    clear(box);
    box.append(h("p", { class: "loading text-muted" }, h("span", { class: "spinner", attrs: { "aria-hidden": "true" } }), t("diag.running")));
    try {
      paint(await api.diagnose());
    }
    catch (e) {
      clear(box);
      fail(e);
    }
  }), "primary", "refresh");
  const ssh = button(t("diag.ssh"), "diag-ssh", () => {
    resetWizard("diagnose", "store");
    go({ page: "setup", purpose: "diagnose", step: "connect", from: "store" });
  }, "", "servers");
  if (wiz.sshReport) {
    box.append(sshBlock(wiz.sshReport));
    copy.disabled = false;
    last = { domain: wiz.sshReport.host, time: new Date().toISOString(), findings: [], online: true };
    // Run the outside checks too, so the report is complete.
    queueMicrotask(() => run.click());
  }
  return section(t("diag.title"),
    h("p", { class: "text-muted text-s" }, t("diag.sub")),
    box,
    h("div", { class: "form-actions" }, ssh, copy, run),
    h("p", { class: "text-muted text-xs" }, t("diag.sshNote")));
}

/** After publishing: the outside check as a note (online, or cause and next step). */
export function onlineNote(d) {
  if (d.online)
    return h("div", { class: "note note-ok diag-online", attrs: { "data-online": "yes" } }, svgIcon("check"),
      h("span", null, h("strong", null, t("diag.online", { domain: d.domain })), " ", t("diag.onlineHint")));
  const f = d.findings.find((x) => x.level === "error");
  return h("div", { class: "note note-danger diag-online", attrs: { "data-online": "no" } }, svgIcon("warning"),
    h("div", { class: "note-text" },
      h("strong", null, t("diag.notOnline", { domain: d.domain })),
      f ? h("p", null, t(`diag.${f.id}`, f.params)) : null,
      f ? h("p", { class: "text-s" }, t(`diag.${f.id}.fix`, f.params)) : null,
      h("div", { class: "form-actions" }, button(t("diag.open"), "diag-open", () => go({ page: "store", tab: "server" }), "sm"))));
}
