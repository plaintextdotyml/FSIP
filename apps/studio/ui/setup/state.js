// State of the “Set up a server” wizard while it runs (one wizard at a time),
// its steps per purpose and the stepper. Passwords never live here: they go from
// the form straight to the core and the fields are cleared.
import { h, svgIcon } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { pageHead } from "../form.js";

/** Steps per purpose. */
export const STEPS = {
  install: ["connect", "check", "store", "plan", "run", "done"],
  update: ["connect", "check", "plan", "run", "done"],
  remove: ["connect", "check", "plan", "run", "done"],
  diagnose: ["connect", "check"],
};

export const wiz = {
  purpose: "install",
  from: "",
  form: {},
  localAuth: null,
  hostKey: null,
  hostConfirmed: false,
  survey: null,
  dns: null,
  choices: null,
  plan: null,
  planChoices: null,
  lastPlan: null,
  events: [],
  outcome: null,
  sshReport: null,
};

/** Starts a fresh wizard (the core forgets any open session). */
export function resetWizard(purpose, from = "") {
  Object.assign(wiz, { purpose, from, hostKey: null, hostConfirmed: false, survey: null, dns: null, choices: null, plan: null, planChoices: null, lastPlan: null, events: [], outcome: null });
}

/** Shows another step of the wizard. */
export function goStep(step) {
  go({ page: "setup", purpose: wiz.purpose, step, from: wiz.from });
}

/** Page head and stepper for a step. */
export function setupHead(step) {
  const steps = STEPS[wiz.purpose] ?? STEPS.install;
  const at = steps.indexOf(step);
  return [
    pageHead(t(`setup.title.${wiz.purpose}`), t(`setup.sub.${wiz.purpose}`)),
    h("ol", { class: "stepper" }, ...steps.map((k, i) =>
      h("li", { class: i < at ? "done" : i === at ? "current" : "", attrs: { "aria-current": i === at ? "step" : null } },
        h("span", { class: "stepper-n" }, i < at ? svgIcon("check") : String(i + 1)), h("span", null, t(`setup.s.${k}`))))),
  ];
}
