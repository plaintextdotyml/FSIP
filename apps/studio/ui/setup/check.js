// Step 2: the server's fingerprint (confirm on first contact; a changed one stops
// at Connect), then what the read-only survey found.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t, tn } from "../shared/i18n/index.js";
import { bytes, list } from "../shared/format.js";
import { busy, button, section } from "../form.js";
import { fail } from "../ui.js";
import { facts, issueList, note } from "./common.js";
import { go } from "../shared/nav.js";
import { goStep, setupHead, wiz } from "./state.js";

/** Identity plate for the SSH host key (dashed until confirmed). */
function plate(hk) {
  const known = hk.status.state === "known" || wiz.hostConfirmed;
  return h("div", { class: `ident ident-big ${known ? "ident-confirmed" : "ident-unconfirmed"}` },
    h("span", { class: "ident-mark", attrs: { "aria-hidden": "true" } }),
    h("span", { class: "ident-host" }, hk.port === 22 ? hk.host : `${hk.host}:${hk.port}`),
    h("span", { class: "ident-id mono" }, hk.fingerprint),
    h("span", { class: "ident-state" }, svgIcon(known ? "check" : "warning"), t(known ? "setup.hk.badge.known" : "setup.hk.badge.unknown")));
}

function knownText(st) {
  if (st.line === 0)
    return t("setup.hk.knownProject");
  return t("setup.hk.knownLine", { file: st.file, line: st.line });
}

export function checkStep(root) {
  root.append(...setupHead("check"));
  const body = h("div", { class: "wizard-body" });
  root.appendChild(body);
  const hk = wiz.hostKey;
  if (!hk) {
    goStep("connect");
    return;
  }
  const keyBox = h("section", { class: "section hostkey" }, h("h2", { class: "section-title" }, t("setup.hk.title")), plate(hk));
  const found = h("div", { class: "found" });
  body.append(keyBox, found);
  if (wiz.survey) {
    keyBox.append(note("ok", hk.status.state === "known" ? knownText(hk.status) : t("setup.hk.confirmed")));
    paintSurvey(found, wiz.survey);
    return;
  }
  const actions = h("div", { class: "form-actions" });
  const go = button(t(hk.status.state === "known" ? "setup.hk.continue" : "setup.hk.match"), "hostkey-confirm", async () => {
    await busy(go, async () => {
      clear(found);
      found.append(h("p", { class: "loading text-muted" }, h("span", { class: "spinner", attrs: { "aria-hidden": "true" } }), t("setup.hk.checking")));
      try {
        wiz.survey = await api.setupTrust(true);
        wiz.hostConfirmed = hk.status.state !== "known";
        goStep("check");
      }
      catch (e) {
        clear(found);
        fail(e);
        if (e?.code === "setup_no_session" || e?.code === "setup_host_key_not_confirmed")
          goStep("connect");
      }
    });
  }, "primary", hk.status.state === "known" ? "check" : "shield");
  const cancel = button(t("setup.cancel"), "setup-cancel", async () => {
    await api.setupCancel().catch(() => undefined);
    goStep("connect");
  }, "quiet");
  if (hk.status.state === "known")
    keyBox.append(note("ok", knownText(hk.status)));
  else
    keyBox.append(
      h("p", null, t("setup.hk.unknown", { host: hk.host })),
      h("pre", { class: "code-line mono" }, t("setup.hk.command")),
      h("p", { class: "text-muted text-s" }, t("setup.hk.unknownHint")));
  actions.append(cancel, go);
  keyBox.append(actions);
}

function webText(w) {
  if (!w.sites.length)
    return t("setup.web.noSites", { name: w.name });
  return tn("setup.web.sites", w.sites.length, { name: w.name, sites: list(w.sites) });
}

function firewallText(fw) {
  const name = fw.kind === "ufw" ? "ufw" : fw.kind === "firewalld" ? "firewalld" : "nftables";
  if (fw.kind === "none")
    return t("setup.fw.none");
  if (fw.active === false)
    return t("setup.fw.inactive", { name });
  return t("setup.fw.open", { name });
}

/** What the survey found, in plain words. */
export function paintSurvey(el, s) {
  const mem = t("setup.f.memoryValue", { total: bytes(s.memory_mb * 1e6), free: bytes(s.memory_free_mb * 1e6) });
  const webRows = s.web.length ? s.web.map((w) => h("p", null, webText(w))) : [h("p", null, t("setup.web.none"))];
  if (s.web.length && s.web_choice && s.web_choice !== "own")
    webRows.push(h("p", { class: "text-muted text-s" }, t("setup.web.keep")));
  const opens = s.issues.some((i) => i.code === "firewall_opens");
  const fwText = opens ? t("setup.fw.opens", { name: s.firewall.kind }) : firewallText(s.firewall);
  el.append(section(t("setup.found"),
    h("p", { class: "text-muted text-s" }, t("setup.foundSub")),
    facts([
      [t("setup.f.system"), `${s.os}, ${s.hostname}`],
      [t("setup.f.arch"), s.arch, "mono"],
      [t("setup.f.memory"), mem],
      s.disk_free_mb !== null ? [t("setup.f.disk"), bytes(s.disk_free_mb * 1e6)] : null,
      [t("setup.f.services"), s.systemd ? t("setup.f.systemd") : t("setup.f.noSystemd")],
      [t("setup.f.signedIn"), t(s.privilege === "root" ? "setup.f.signedInRoot" : "setup.f.signedInSudo", { user: s.user })],
      [t("setup.f.web"), h("div", null, ...webRows)],
      [t("setup.f.firewall"), fwText],
      [t("setup.f.program"), s.program ? t("setup.program", { version: s.program.version, arch: s.program.arch, size: bytes(s.program.size) }) : t("setup.noProgram")],
    ]),
    s.installed ? note("info", t("setup.installed", { version: s.installed.version || "fsip-serverd", url: s.installed.public_url || "–" }), h("span", { class: "text-s" }, t("setup.installedRepair"))) : null));
  const issues = s.issues.filter((i) => !["installed", "own_tls"].includes(i.code));
  if (issues.length)
    el.append(issueList(issues));
  if (s.blocked)
    el.append(note("danger", t("setup.blockedTitle")));
  const next = wiz.purpose === "diagnose"
    ? button(t("diag.sshRead"), "diag-ssh-read", async () => busy(next, async () => {
      try {
        wiz.sshReport = await api.diagnoseSsh();
        go({ page: "store", tab: "server" });
      }
      catch (e) {
        fail(e);
      }
    }), "primary", "check")
    : button(t("setup.continue"), "setup-continue", () => goStep(wiz.purpose === "install" ? "store" : "plan"), "primary");
  next.disabled = s.blocked && wiz.purpose !== "diagnose";
  const cancel = button(t("setup.cancel"), "setup-cancel", async () => {
    await api.setupCancel().catch(() => undefined);
    wiz.survey = null;
    goStep("connect");
  }, "quiet");
  el.append(h("div", { class: "form-actions" }, cancel, next));
}
