// Step 3 (setup only): domain with DNS check, how the store runs, customer
// accounts, operator, Let's Encrypt and the optional hardening (all off).
import { api } from "../api.js";
import { clear, h } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { list } from "../shared/format.js";
import { busy, button, check, field, input, read, section } from "../form.js";
import { fail } from "../ui.js";
import { note, segmented } from "./common.js";
import { dnsPanel } from "./dns.js";
import { goStep, setupHead, wiz } from "./state.js";

export function detailsStep(root, app) {
  root.append(...setupHead("store"));
  const body = h("div", { class: "wizard-body" });
  root.appendChild(body);
  const s = wiz.survey;
  if (!s) {
    goStep("connect");
    return;
  }
  const c = wiz.choices ?? {
    domain: s.suggested_domain, mode: "single", auth: "none", issuer: "", business: !!app.project?.business,
    acme_email: "", install_certbot: true, harden: {},
  };
  wiz.choices = c;
  let dnsState = wiz.dns && wiz.dns.domain === c.domain ? wiz.dns.state : "";
  const domainIn = input("domain", c.domain, { placeholder: "store.example.de", spellcheck: "false", autocomplete: "off" });
  const dns = dnsPanel(() => domainIn.value.trim().toLowerCase(), (st) => {
    dnsState = st;
    paintNext();
  });
  const dnsBtn = button(t("setup.dnsCheck"), "dns-check", () => dns.check(dnsBtn), "", "search");
  domainIn.addEventListener("input", () => {
    dnsState = "";
    wiz.dns = null;
    dns.stop();
    clear(dns.el);
    paintNext();
  });
  domainIn.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      dns.check(dnsBtn);
    }
  });
  const modeNote = h("div", { class: "field-wide" });
  const issuerBox = h("div", { class: "field-wide" });
  const paintMode = (m) => {
    c.mode = m;
    clear(modeNote);
    if (m !== "single")
      modeNote.append(note("info", t("setup.mode.manual")));
    paintNext();
  };
  const paintAuth = (a) => {
    c.auth = a;
    clear(issuerBox);
    issuerBox.append(a === "oidc"
      ? field(t("setup.issuer"), input("issuer", c.issuer, { placeholder: "https://login.example.de/realms/fsip", spellcheck: "false" }), t("setup.issuerHint"))
      : h("p", { class: "text-muted text-s" }, t("setup.signin.noneHint")));
  };
  const needsEmail = s.web_choice === "own" || s.web_choice === "nginx" || s.web_choice === "apache";
  const f = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() },
    h("div", { class: "field field-wide" }, h("span", { class: "field-label" }, t("setup.domain")),
      h("div", { class: "input-row" }, domainIn, dnsBtn), h("span", { class: "field-hint" }, t("setup.domainHint"))),
    dns.el,
    h("div", { class: "field field-wide" }, h("span", { class: "field-label" }, t("setup.mode")),
      segmented("mode", [["single", t("setup.mode.single")], ["cluster", t("setup.mode.cluster")], ["cloud", t("setup.mode.cloud")]], c.mode, paintMode, t("setup.mode"))),
    modeNote,
    h("div", { class: "field" }, h("span", { class: "field-label" }, t("setup.signin")),
      segmented("auth", [["none", t("setup.signin.none")], ["oidc", t("setup.signin.oidc")]], c.auth, paintAuth, t("setup.signin"))),
    h("div", { class: "field" }, h("span", { class: "field-label" }, t("setup.operator")),
      segmented("operator", [["private", t("setup.operator.private")], ["business", t("setup.operator.business")]], c.business ? "business" : "private", (v) => (c.business = v === "business"), t("setup.operator"))),
    issuerBox,
    needsEmail ? field(t("setup.acmeEmail"), input("acme_email", c.acme_email, { type: "email", autocomplete: "email" }), t("setup.acmeEmailHint")) : null,
    s.certbot_missing ? h("div", { class: "field-wide" }, check("install_certbot", t("setup.certbot"), c.install_certbot, t("setup.certbotHint"))) : null);
  const hd = s.harden;
  const opt = (name, label, hint, ok, off) => {
    const el = check(name, label, ok && !!c.harden[name], ok ? hint : off);
    const box = el.querySelector("input");
    if (box instanceof HTMLInputElement && !ok)
      box.disabled = true;
    return el;
  };
  const hardening = h("details", { class: "advanced harden" },
    h("summary", { attrs: { "data-action": "harden-toggle" } }, t("setup.harden")),
    note("warn", t("setup.hardenWarn")),
    h("div", { class: "harden-list" },
      opt("firewall", t("setup.h.firewall"), [t("setup.h.firewallHint", { ssh: hd.ssh_port }), hd.firewall_blocks.length ? " " + t("setup.h.firewallBlocks", { ports: list(hd.firewall_blocks) }) : ""].join(""), hd.firewall, t("setup.h.firewallNo")),
      opt("auto_updates", t("setup.h.updates"), hd.auto_updates_on ? t("setup.h.updatesOn") : t("setup.h.updatesHint"), hd.auto_updates, t("setup.h.updatesNo")),
      opt("no_password_login", t("setup.h.password"), t("setup.h.passwordHint"), hd.no_password_login, t("setup.h.passwordNo")),
      opt("no_root_login", t("setup.h.root"), t("setup.h.rootHint", { users: list(hd.sudo_users.filter((u) => u !== "root")) }), hd.no_root_login, t("setup.h.rootNo"))));

  hardening.open = Object.values(c.harden).some(Boolean);
  const next = button(t("setup.showPlan"), "setup-plan", async () => {
    const v = read(root);
    Object.assign(c, {
      domain: v.domain.trim().toLowerCase(), issuer: v.issuer ?? c.issuer, acme_email: v.acme_email ?? "",
      install_certbot: v.install_certbot ?? false,
      harden: { firewall: !!v.firewall, auto_updates: !!v.auto_updates, no_password_login: !!v.no_password_login, no_root_login: !!v.no_root_login },
    });
    const choices = {
      domain: c.domain,
      auth: c.auth === "oidc" ? { kind: "oidc", issuer: c.issuer.trim() } : { kind: "none" },
      business: c.business, acme_email: c.acme_email.trim(), install_certbot: c.install_certbot, harden: c.harden, keep_data: false,
    };
    await busy(next, async () => {
      try {
        wiz.plan = await api.setupPlan({ choices, device: app.state?.device ?? "" });
        wiz.planChoices = choices;
        goStep("plan");
      }
      catch (e) {
        fail(e, root);
      }
    });
  }, "primary", "check");
  const hint = h("p", { class: "text-muted text-s next-hint" });
  function paintNext() {
    const ok = c.mode === "single" && (dnsState === "ok" || dnsState === "partial");
    next.disabled = !ok;
    hint.textContent = c.mode === "single" && !ok ? t("setup.dns.needed") : "";
  }
  body.append(section(t("setup.s.store"), f), hardening,
    h("div", { class: "form-actions" }, button(t("common.back"), "setup-back", () => goStep("check")), hint, next));
  paintAuth(c.auth);
  paintMode(c.mode);
  if (wiz.dns && wiz.dns.domain === c.domain)
    dns.paint();
  else if (c.domain)
    dns.check(null);
  paintNext();
}
