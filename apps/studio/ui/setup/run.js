// Step 5: apply the plan step by step with live progress; on failure the core
// undoes the changes of this session and the list shows it.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { bytes } from "../shared/format.js";
import { refreshProject } from "../main.js";
import { fail } from "../ui.js";
import { note } from "./common.js";
import { stepText } from "./steps.js";
import { goStep, setupHead, wiz } from "./state.js";

const ICON = { pending: "clock", running: "refresh", done: "check", unchanged: "check", failed: "warning", undone: "undo", undo_failed: "warning", skipped: "clock" };

function stateRow(label, detail, id) {
  return h("li", { class: "run-step", attrs: { "data-state": "pending", "data-id": id } },
    h("span", { class: "run-icon" }, svgIcon("clock")),
    h("div", { class: "run-text" }, h("span", { class: "run-title" }, label), detail ? h("span", { class: "text-muted text-s mono-soft run-detail" }, detail) : null),
    h("span", { class: "run-state text-s" }, t("setup.run.state.pending")));
}

function setState(row, state, detail = "") {
  if (!row)
    return;
  row.dataset.state = state;
  const icon = row.querySelector(".run-icon");
  if (icon) {
    clear(icon);
    icon.append(state === "running" ? h("span", { class: "spinner", attrs: { "aria-hidden": "true" } }) : svgIcon(ICON[state] ?? "clock"));
  }
  const st = row.querySelector(".run-state");
  if (st)
    st.textContent = t(`setup.run.state.${state}`);
  if (detail && state === "failed") {
    row.querySelector(".run-error")?.remove();
    row.querySelector(".run-text")?.append(h("pre", { class: "run-error mono" }, detail));
  }
}

export async function runStep(root) {
  root.append(...setupHead("run"));
  const body = h("div", { class: "wizard-body" });
  root.appendChild(body);
  const p = wiz.plan;
  if (!p) {
    goStep("connect");
    return;
  }
  const list = h("ol", { class: "run-list", attrs: { "aria-live": "polite" } });
  const upload = stateRow(t("setup.run.upload", { name: "fsip-serverd", size: "" }), "", "upload");
  if (p.purpose !== "remove")
    list.append(upload);
  const rows = new Map();
  for (const s of p.steps) {
    const x = stepText(s);
    const r = stateRow(x.title, x.detail, String(s.n));
    rows.set(s.n, r);
    list.append(r);
  }
  const verify = stateRow(t("setup.run.verify"), p.admin_url, "verify");
  if (p.purpose === "install" || p.purpose === "repair")
    list.append(verify);
  const banner = h("div", { attrs: { "aria-live": "assertive" } }, note("info", t("setup.run.wait")));
  body.append(h("h2", { class: "section-title" }, t(`setup.run.title.${wiz.purpose}`)), banner, list);
  let uploading = false;
  const off = await api.onSetupProgress((e) => {
    switch (e.event) {
      case "upload":
        if (e.name === "fsip-serverd") {
          uploading = true;
          upload.querySelector(".run-title").textContent = t("setup.run.upload", { name: e.name, size: bytes(e.bytes) });
          setState(upload, "running");
        }
        break;
      case "step":
        if (uploading) {
          setState(upload, "done");
          uploading = false;
        }
        setState(rows.get(e.n), e.state, e.detail);
        break;
      case "rollback_start":
        clear(banner);
        banner.append(note("warn", t("setup.run.rollback")));
        break;
      case "verify":
        setState(verify, e.state === "running" ? "running" : e.state === "done" ? "done" : "failed");
        break;
      default:
        break;
    }
  });
  try {
    wiz.outcome = await api.setupRun();
  }
  catch (e) {
    fail(e);
    wiz.outcome = { ok: false, purpose: p.purpose, steps: [], undo: [], rolled_back: false, error: e, public_url: p.public_url, admin_url: p.admin_url, server_id: "", log_path: "", locations: [], server: null, domain: p.domain };
  }
  finally {
    if (typeof off === "function")
      off();
  }
  await refreshProject();
  wiz.lastPlan = wiz.plan;
  wiz.plan = null;
  wiz.survey = null;
  goStep("done");
}
