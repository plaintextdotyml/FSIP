// New store in four steps: store and keys, legal details, server, root key backup.
// Signing keys are created here and stay on this computer.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { busy, button, check, field, input, read, select } from "../form.js";
import { legalFields } from "./legal.js";
import { serverConnectForm } from "./server.js";
import { setupCard } from "../setup/status.js";
import { folderInput, usbPlaceholder, withFolder } from "../folder.js";
import { refreshProject } from "../main.js";
import { copyText, fail, toast } from "../ui.js";

const STEPS = ["create.s.store", "create.s.legal", "create.s.server", "create.s.backup"];

function stepper(current) {
  return h("ol", { class: "stepper" }, ...STEPS.map((k, i) =>
    h("li", { class: i < current ? "done" : i === current ? "current" : "", attrs: { "aria-current": i === current ? "step" : null } },
      h("span", { class: "stepper-n" }, i < current ? svgIcon("check") : String(i + 1)), h("span", null, t(k)))));
}

let draft = {};

export function createPage(root, app, step) {
  root.append(h("header", { class: "page-head" }, h("div", { class: "page-title" }, h("h1", null, t("create.title")), h("p", { class: "page-sub" }, t("create.sub")))), stepper(step));
  const body = h("div", { class: "wizard-body" });
  root.appendChild(body);
  if (step === 0)
    storeStep(body, app);
  else if (step === 1)
    legalStep(body);
  else if (step === 2)
    serverStep(body, app);
  else
    backupStep(body);
}

function storeStep(body, app) {
  const dir = app.state?.default_dir ?? "";
  const f = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() },
    field(t("create.name"), input("name", draft.name ?? "", { placeholder: t("create.namePlaceholder") }), t("create.nameHint")),
    field(t("create.origin"), input("origin", draft.origin ?? "", { placeholder: "store.example.de" }), t("create.originHint")),
    field(t("create.publisher"), input("publisher", draft.publisher ?? ""), t("create.publisherHint")),
    field(t("create.dir"), folderInput("dir", draft.dir ?? dir), t("create.dirHint")),
    field(t("create.pass"), input("passphrase", "", { type: "password", autocomplete: "new-password" }), t("create.passHint")),
    field(t("create.pass2"), input("passphrase2", "", { type: "password", autocomplete: "new-password" })),
    app.state?.keyring ? check("remember", t("create.remember"), true, t("create.rememberHint")) : h("p", { class: "note note-warn" }, svgIcon("warning"), h("span", null, t("create.noKeyring"))),
    h("details", { class: "advanced field-wide" },
      h("summary", null, t("create.multi")),
      h("p", { class: "text-muted text-s" }, t("create.multiText")),
      h("div", { class: "form-grid" },
        field(t("create.rootKeys"), select("root_keys", [["1", "1"], ["2", "2"], ["3", "3"], ["5", "5"]], "1")),
        field(t("create.threshold"), select("root_threshold", [["1", "1"], ["2", "2"], ["3", "3"]], "1"), t("create.thresholdHint")))));
  const name = f.querySelector("[name=name]");
  const dirIn = f.querySelector("[name=dir]");
  name?.addEventListener("input", () => {
    if (dirIn instanceof HTMLInputElement && name instanceof HTMLInputElement && !draft.dirTouched) {
      const slug = name.value.trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
      dirIn.value = slug ? `${dir}/${slug}` : dir;
    }
  });
  dirIn?.addEventListener("input", () => (draft.dirTouched = true));
  const next = button(t("create.next"), "create-next", () => {
    const v = read(f);
    if (v.passphrase !== v.passphrase2) {
      const el = f.querySelector("[name=passphrase2]");
      el?.setAttribute("aria-invalid", "true");
      toast(t("create.passMismatch"), "error", t("create.passMismatch.fix"));
      return;
    }
    draft = { ...draft, ...v };
    go({ page: "create", step: 1 });
  }, "primary");
  body.append(f, h("div", { class: "form-actions" }, button(t("common.back"), "create-back", () => go({ page: "welcome" })), next));
}

function legalStep(body) {
  const f = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() }, ...legalFields(draft.legal ?? { business: false, country: "DE" }));
  const create = button(t("create.createStore"), "create-store-now", async () => {
    const legal = read(f);
    draft.legal = legalForm(legal);
    await busy(create, async () => {
      try {
        await api.projectCreate({
          dir: draft.dir,
          name: draft.name,
          origin: draft.origin,
          publisher: draft.publisher ?? "",
          root_keys: Number(draft.root_keys ?? 1),
          root_threshold: Number(draft.root_threshold ?? 1),
          passphrase: draft.passphrase,
          remember: !!draft.remember,
          legal: legalForm(legal),
        });
        draft.passphrase = "";
        draft.passphrase2 = "";
        await refreshProject();
        go({ page: "create", step: 2 });
      }
      catch (e) {
        fail(e, f);
      }
    });
  }, "primary", "check");
  body.append(h("p", { class: "note note-info" }, svgIcon("info"), h("span", null, t("create.legalNote"))), f,
    h("div", { class: "form-actions" }, button(t("common.back"), "create-back", () => go({ page: "create", step: 0 })), create));
}

/** Form values → LegalForm of the core. */
export function legalForm(v) {
  return {
    business: v.business === "business" || v.business === true,
    name: v.legal_name ?? "", form: v.legal_form ?? "", address: v.address ?? "", email: v.email ?? "",
    phone: v.phone ?? "", register: v.register ?? "", vat_id: v.vat_id ?? "", country: v.country ?? "",
    support_email: v.support_email ?? "", terms_url: v.terms_url ?? "", privacy_url: v.privacy_url ?? "",
  };
}

function serverStep(body, app) {
  const summary = h("div", { class: "id-plate-big" });
  api.projectSummary().then((p) => {
    summary.append(h("span", { class: "text-muted text-s" }, t("create.serverId")),
      h("code", { class: "mono id-full" }, p.server_id),
      button(t("common.copy"), "copy-id", () => copyText(p.server_id), "quiet", "copy"));
  }, fail);
  body.append(
    h("p", { class: "lead" }, t("create.serverLead")),
    summary,
    setupCard("create"),
    h("details", { class: "advanced pair-instead" },
      h("summary", null, t("setup.pairInstead")),
      h("p", { class: "text-muted" }, t("setup.pairText")),
      serverConnectForm(app, () => go({ page: "create", step: 3 }))),
    h("div", { class: "form-actions" }, button(t("create.skipServer"), "create-skip-server", () => go({ page: "create", step: 3 }), "quiet")));
}

function backupStep(body) {
  const out = h("div");
  const f = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() },
    field(t("backup.target"), folderInput("backup-target", "", { placeholder: usbPlaceholder() }), t("backup.targetHint"), true),
    check("backup-remove", t("backup.remove"), true, t("backup.removeHint")));
  const run = button(t("backup.run"), "backup-run", async () => {
    const v = read(f);
    await busy(run, async () => {
      try {
        const r = await withFolder((create) => api.rootBackup(v["backup-target"], !!v["backup-remove"], create));
        if (!r)
          return;
        clear(out);
        out.append(h("div", { class: "note note-ok" }, svgIcon("check"), h("span", null, r.removed ? t("backup.doneRemoved", { n: r.copied.length }) : t("backup.done", { n: r.copied.length }))),
          h("ul", { class: "mono text-s" }, ...r.copied.map((c) => h("li", null, c))));
        await refreshProject();
      }
      catch (e) {
        fail(e, f);
      }
    });
  }, "primary", "key");
  body.append(
    h("div", { class: "backup-explain" },
      h("h2", null, t("backup.why")),
      h("ol", { class: "steps-list numbered" },
        h("li", null, t("backup.s1")), h("li", null, t("backup.s2")), h("li", null, t("backup.s3")), h("li", null, t("backup.s4")))),
    f, out,
    h("div", { class: "form-actions" }, button(t("backup.later"), "backup-later", () => go({ page: "overview" }), "quiet"), run, button(t("create.finish"), "create-finish", () => go({ page: "overview" }))));
}
