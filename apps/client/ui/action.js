// The one main action of an item (product page and store tiles): one button that
// follows the item through Install → progress (click pauses or resumes) → Launch /
// Open, and Update when an update is there. Everything else lives in the “…” menu.
import { actionButton } from "./shared/action.js";
import { api } from "./api.js";
import { jobFor, jobPercent, onJobs, phase, setJobs } from "./jobs.js";
import { percent } from "./shared/format.js";
import { t } from "./shared/i18n/index.js";
import { fail, toast } from "./ui.js";
import { h, svgIcon } from "./shared/dom.js";
import { go } from "./shared/nav.js";
import { justClosedBy, openMenu } from "./shared/menu.js";
import { installFlow, launchFlow } from "./pages/product.js";
import { openFlow } from "./pages/library.js";
import { updateAndLaunch } from "./pages/access.js";

/** Start button: games “Play”, everything else “Open” (docs/ui-copy.md). */
export function startLabel(x) {
  return x?.game ? t("act.play") : t("act.open");
}

/**
 * @param {{ card: any, lib: any, size?: "l" | "s", installable: boolean,
 *   license?: () => string | null, onView?: () => unknown, onChanged?: () => unknown }} o
 *   `installable`: Install is offered here; otherwise the compact form opens the
 *   product page (`onView`) and the large form shows nothing.
 */
export function itemAction(o) {
  const c = o.card;
  let lib = o.lib;
  let installed = c.installed;
  let hadJob = false;
  const a = actionButton({ size: o.size ?? "l", progressLabel: t("dl.progress", { name: c.name }) });
  // Split main button (“Play ▾”): only with more than one start entry and only in the
  // large form. Left starts the first available entry, the arrow lists all of them in
  // the store's words; an entry whose component is missing leads to “Manage…”.
  const arrow = h("button", { class: "act-split", title: t("act.launchOptions"), ariaLabel: t("act.launchOptionsFor", { name: c.name }), attrs: { hidden: true, "aria-haspopup": "menu", "aria-expanded": "false", "data-action": "launch-options" } }, svgIcon("chevron-down"));
  if ((o.size ?? "l") === "l")
    a.el.insertBefore(arrow, a.button.nextSibling);
  arrow.addEventListener("click", (e) => {
    e.stopPropagation();
    if (justClosedBy(arrow) || !lib)
      return;
    const items = (lib.launches ?? []).map((x) => x.available
      ? { label: x.label ?? startLabel(c), icon: "play", onSelect: () => launchFlow(c.server_id, c.item_id, c.name, x.id) }
      : { label: x.label ?? startLabel(c), icon: "plus", hint: t("act.installComponent"), onSelect: () => go({ page: "manage", id: c.server_id, item: c.item_id, tab: "components" }) });
    openMenu({ items, label: t("act.launchOptionsFor", { name: c.name }), anchor: arrow, alignEnd: true });
  });
  const splitOn = (on) => {
    const show = on && (o.size ?? "l") === "l";
    arrow.hidden = !show;
    a.el.classList.toggle("act-wrap-split", show);
  };
  const job = (j, action) => api.downloadAction(j.job_id, action).catch(fail);
  const paint = () => {
    splitOn(false);
    const j = jobFor(c.server_id, c.item_id);
    if (j) {
      hadJob = true;
      const ph = phase(j);
      const p = jobPercent(j);
      switch (ph) {
        case "downloading":
          a.set({ mode: "progress", percent: p, label: p === null ? t("job.downloading") : percent(Math.floor(p)), aria: t("act.pauseAria", { name: c.name, pct: p === null ? "" : percent(Math.floor(p)) }), onClick: () => job(j, "pause"), action: "pause" });
          return;
        case "paused":
          a.set({ mode: "progress", percent: p, paused: true, label: t("job.resume"), aria: t("act.resumeAria", { name: c.name }), onClick: () => job(j, "resume"), action: "resume" });
          return;
        case "queued":
        case "waiting":
          a.set({ mode: "waiting", label: t("job.waiting"), aria: t("act.waitingAria", { name: c.name }), onClick: () => job(j, "pause"), action: "pause" });
          return;
        default:
          // pausing, cancelling, installing: the button waits.
          a.set({ mode: ph === "installing" ? "waiting" : "progress", percent: p, paused: ph !== "installing", label: t(`job.${ph}`), disabled: true });
          return;
      }
    }
    if (hadJob) {
      // The job ended: look up the library entry once and show its action.
      hadJob = false;
      api.library().then((all) => {
        lib = all.find((l) => l.server_id === c.server_id && l.item_id === c.item_id) ?? null;
        installed = !!lib;
        paint();
        o.onChanged?.();
      }, () => undefined);
    }
    if (installed) {
      const l = lib;
      if (l && l.state === "update_required")
        a.set({ label: t("act.update"), filled: true, onClick: () => updateAndLaunch(l, () => o.onChanged?.()), action: "update" });
      else if (l && l.update && l.access.state !== "ended" && (l.state === "update_available" || l.state === "update_ready"))
        a.set({ label: t("act.update"), filled: true, onClick: () => api.update(c.server_id, c.item_id).then(async () => {
          toast(t("lib.queued", { name: c.name }), "info");
          setJobs(await api.downloads());
        }, fail), action: "update" });
      else if (l && l.state === "running")
        a.set({ label: t("lib.state.running"), quiet: true, disabled: true });
      else if (l && l.state === "damaged")
        a.set({ label: t("act.repair"), filled: true, onClick: () => api.repair(c.server_id, c.item_id).then(() => o.onChanged?.(), fail), action: "repair" });
      else if (!l || l.launchable) {
        const first = (l?.launches ?? []).find((x) => x.available);
        const many = (l?.launches ?? []).length > 1;
        a.set({ label: many && first?.label ? first.label : startLabel(c), filled: true, onClick: () => launchFlow(c.server_id, c.item_id, c.name, first?.id ?? null), action: "launch" });
        splitOn(many);
      }
      else
        a.set({ label: t("act.open"), filled: true, onClick: () => openFlow(c.server_id, c.item_id, c.name), action: "open" });
      return;
    }
    if (!o.installable) {
      a.set({ label: t("act.view"), aria: t("act.viewAria", { name: c.name }), onClick: () => o.onView?.(), action: "view" });
      return;
    }
    a.set({ label: t("act.install"), aria: t("act.installAria", { name: c.name }), filled: (o.size ?? "l") === "l", onClick: install, action: "install" });
  };
  const install = async () => {
    a.set({ mode: "waiting", label: t("job.waiting"), disabled: true });
    try {
      const queued = await installFlow(c.server_id, c.item_id, c.name, o.license?.() ?? null, paint);
      if (queued) {
        setJobs(await api.downloads());
        return;
      }
    }
    catch (e) {
      fail(e);
    }
    paint();
  };
  paint();
  onJobs(a.el, paint);
  return a;
}
