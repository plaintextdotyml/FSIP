// Step 6: the result. Success: address, Server ID, what was set up, where the
// configuration is, how to undo, “Open in client”. Failure: what happened, what to
// do, what was undone, the log.
import { api } from "../api.js";
import { h, svgIcon } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { explain } from "../errors.js";
import { button, section } from "../form.js";
import { copyText, toast } from "../ui.js";
import { facts, note } from "./common.js";
import { stepText } from "./steps.js";
import { tip } from "../shared/tip.js";
import { goStep, setupHead, wiz } from "./state.js";

export function doneStep(root) {
  root.append(...setupHead("done"));
  const body = h("div", { class: "wizard-body" });
  root.appendChild(body);
  const o = wiz.outcome;
  if (!o) {
    goStep("connect");
    return;
  }
  if (o.ok)
    success(body, o);
  else
    failure(body, o);
}

function success(body, o) {
  const purpose = o.purpose === "repair" ? "install" : o.purpose;
  const did = o.steps.filter((s) => s.state === "done");
  const plan = wiz.lastPlan?.steps ?? [];
  body.append(h("div", { class: "state state-done" },
    h("div", { class: "state-icon" }, svgIcon("check")),
    h("h2", { class: "state-title" }, t(`setup.done.title.${purpose}`)),
    h("p", { class: "state-text" }, t(purpose === "remove" ? "setup.done.subRemove" : "setup.done.sub"))));
  if (purpose !== "remove") {
    const fresh = !o.server?.info?.server_id;
    body.append(facts([
      [t("setup.done.address"), h("span", { class: "mono" }, o.public_url)],
      purpose === "install" ? [t("setup.done.serverId"), h("div", null, h("code", { class: "mono id-full" }, o.server_id), h("p", { class: "text-muted text-s" }, t(fresh ? "setup.done.idFresh" : "setup.done.idMatch")))] : null,
      purpose === "install" ? [t("setup.plan.admin"), o.admin_url, "mono"] : null,
    ]));
  }
  if (plan.length) {
    body.append(section(t("setup.done.what"), h("ul", { class: "changes" }, ...plan.filter((s) => did.some((d) => d.n === s.n) || o.steps.find((d) => d.n === s.n)?.state === "unchanged").map((s) => {
      const x = stepText(s);
      return h("li", null, svgIcon("check"), h("span", null, x.title));
    }))));
  }
  const rows = [];
  if (o.locations?.length)
    rows.push([t("setup.done.where"), h("ul", { class: "path-list" }, ...o.locations.map((l) => h("li", { class: "mono" }, l)))]);
  if (purpose !== "remove")
    rows.push([t("setup.done.undo"), t("setup.done.undoText")]);
  if (o.log_path)
    rows.push([t("setup.done.log"), o.log_path, "path"]);
  if (rows.length)
    body.append(facts(rows));
  // After an update: the store needs one more publish for settings the new server
  // delivers (access areas, review texts, new profiles in fsip.json).
  const republish = purpose === "update" && o.republish?.length;
  if (republish)
    body.append(note("info", t("setup.done.republish"), " ", tip(o.republish.map((r) => t(`setup.done.republish.${r}`)).join(" "))));
  const actions = h("div", { class: "form-actions" });
  if (purpose === "install") {
    actions.append(
      button(t("setup.done.copy"), "setup-copy", () => copyText(o.public_url), "", "copy"),
      button(t("setup.done.openClient"), "setup-open-client", async () => {
        const opened = await api.openInClient(o.public_url).catch(() => false);
        if (!opened)
          toast(t("setup.done.clientMissing"), "info", t("setup.done.clientMissing.fix"));
      }, "", "external"));
  }
  if (wiz.from === "create" && purpose === "install")
    actions.append(button(t("setup.done.continue"), "setup-finish", () => go({ page: "create", step: 3 }), "primary"));
  else if (purpose === "install" || republish)
    actions.append(button(t("setup.done.next"), "setup-publish", () => go({ page: "publish" }), "primary", "update"));
  else
    actions.append(button(t("setup.done.overview"), "setup-finish", () => go({ page: "store", tab: "server" }), "primary"));
  body.append(actions);
}

function failure(body, o) {
  const x = explain(o.error ?? {});
  const undoFailed = o.undo?.some((u) => !u.ok);
  body.append(h("div", { class: "state state-error", role: "alert" },
    h("div", { class: "state-icon" }, svgIcon("warning")),
    h("h2", { class: "state-title" }, t(undoFailed ? "setup.failed.partial" : "setup.failed.title")),
    h("p", { class: "state-text" }, x.title),
    h("p", { class: "state-text text-muted" }, undoFailed ? t("setup.failed.partialFix") : x.fix)));
  const plan = wiz.lastPlan?.steps ?? [];
  const failed = o.steps.find((s) => s.state === "failed");
  if (failed?.detail)
    body.append(note("danger", stepText(plan.find((s) => s.n === failed.n) ?? { kind: "" }).title, h("pre", { class: "run-error mono" }, failed.detail)));
  const undone = o.steps.filter((s) => s.state === "undone" || s.state === "undo_failed");
  if (undone.length) {
    body.append(section(t("setup.failed.undone"), h("ul", { class: "changes" }, ...undone.map((s) => {
      const p = plan.find((q) => q.n === s.n);
      const ok = s.state === "undone";
      return h("li", { class: ok ? "" : "text-danger" }, svgIcon(ok ? "undo" : "warning"), h("span", null, p ? stepText(p).title : String(s.n)));
    }))));
  }
  if (o.log_path)
    body.append(facts([[t("setup.done.log"), o.log_path, "path"]]));
  if (x.detail)
    body.append(h("details", { class: "details" }, h("summary", null, t("setup.failed.details")), h("pre", { class: "mono text-s" }, x.detail)));
  body.append(h("div", { class: "form-actions" },
    button(t("setup.close"), "setup-close", () => go(wiz.from === "create" ? { page: "create", step: 2 } : { page: "store", tab: "server" }), "quiet"),
    button(t("setup.failed.tryAgain"), "setup-again", () => goStep("connect"), "primary", "refresh")));
}
