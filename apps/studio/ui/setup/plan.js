// Step 4: the numbered list of every change, before anything is changed. Runs
// only after an explicit confirmation.
import { api } from "../api.js";
import { h } from "../shared/dom.js";
import { t, tn } from "../shared/i18n/index.js";
import { busy, button, check, section } from "../form.js";
import { dialog, fail } from "../ui.js";
import { facts, note } from "./common.js";
import { stepText } from "./steps.js";
import { goStep, setupHead, wiz } from "./state.js";

export async function planStep(root, app) {
  root.append(...setupHead("plan"));
  const body = h("div", { class: "wizard-body" });
  root.appendChild(body);
  if (!wiz.survey) {
    goStep("connect");
    return;
  }
  if (!wiz.plan) {
    try {
      wiz.planChoices = wiz.planChoices ?? { keep_data: wiz.purpose === "remove" };
      wiz.plan = await api.setupPlan({ choices: wiz.planChoices, device: app.state?.device ?? "" });
    }
    catch (e) {
      fail(e);
      body.append(note("danger", t("err.setup_blocked")), h("div", { class: "form-actions" }, button(t("common.back"), "setup-back", () => goStep("check"))));
      return;
    }
  }
  const p = wiz.plan;
  const host = wiz.hostKey?.host ?? "";
  body.append(h("p", { class: "lead" }, t("setup.plan.sub", { host })));
  if (p.purpose !== "remove") {
    body.append(facts([
      [t("setup.plan.address"), p.public_url, "mono"],
      p.purpose !== "update" ? [t("setup.plan.admin"), p.admin_url, "mono"] : null,
      p.web ? [t("setup.plan.https"), t(`setup.plan.https.${p.web}`)] : null,
      p.backend && p.web !== "own" ? [t("setup.plan.backend"), p.backend, "mono"] : null,
    ]));
  }
  const steps = h("ol", { class: "plan-list" }, ...p.steps.map((s) => {
    const x = stepText(s);
    return h("li", { class: "plan-step" },
      h("span", { class: "plan-n" }, String(s.n)),
      h("div", { class: "plan-text" },
        h("strong", null, x.title, s.optional ? h("span", { class: "badge badge-muted" }, t("setup.plan.optional")) : null),
        x.detail ? h("span", { class: "text-muted text-s mono-soft" }, x.detail) : null));
  }));
  body.append(section(t("setup.plan.steps"), steps), note("info", t("setup.plan.safety")));
  if (p.purpose === "remove") {
    const keep = check("keep_data", t("setup.plan.keepData"), !!wiz.planChoices?.keep_data, t("setup.plan.keepDataHint"));
    keep.querySelector("input")?.addEventListener("change", async (e) => {
      const on = e.target instanceof HTMLInputElement && e.target.checked;
      wiz.planChoices = { ...(wiz.planChoices ?? {}), keep_data: on };
      wiz.plan = null;
      goStep("plan");
    });
    body.append(keep);
  }
  const kind = wiz.purpose;
  const apply = button(t(`setup.apply.${kind}`), "setup-apply", async () => {
    const text = kind === "remove" ? t("setup.confirm.removeText", { url: p.public_url }) : tn("setup.confirm.text", p.steps.length);
    const ok = await dialog(t(`setup.confirm.${kind}`, { host }), [h("p", null, text)],
      [{ label: t(`setup.apply.${kind}`), value: "yes", kind: kind === "remove" ? "danger" : "primary", action: "setup-confirm" }],
      { tone: kind === "remove" ? "danger" : undefined, focusCancel: kind === "remove" });
    if (!ok)
      return;
    await busy(apply, async () => goStep("run"));
  }, kind === "remove" ? "danger" : "primary", kind === "remove" ? "trash" : "check");
  body.append(h("div", { class: "form-actions" },
    button(t("common.back"), "setup-back", () => {
      wiz.plan = null;
      goStep(kind === "install" ? "store" : "check");
    }),
    apply));
}
