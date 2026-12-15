// “Set up a server”, “Update server program” and “Remove FSIP from server”: one
// wizard over SSH, steps in ui/setup/.
import { connectStep } from "../setup/connect.js";
import { checkStep } from "../setup/check.js";
import { detailsStep } from "../setup/details.js";
import { planStep } from "../setup/plan.js";
import { runStep } from "../setup/run.js";
import { doneStep } from "../setup/done.js";
import { resetWizard, wiz } from "../setup/state.js";
import { fail } from "../ui.js";

export function setupPage(root, app, r) {
  const purpose = ["install", "update", "remove", "diagnose"].includes(r.purpose) ? r.purpose : "install";
  if (purpose !== wiz.purpose)
    resetWizard(purpose, r.from ?? "");
  wiz.from = r.from ?? wiz.from;
  const step = r.step ?? "connect";
  const steps = { connect: connectStep, check: checkStep, store: detailsStep, plan: planStep, run: runStep, done: doneStep };
  Promise.resolve((steps[step] ?? connectStep)(root, app)).catch(fail);
}
