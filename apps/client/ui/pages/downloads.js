// Downloads (D.1): a slim list. Active jobs with a thin bar, size, speed and Pause on
// top; below the
// queue (drag, buttons or Alt+Arrow), waiting jobs with reason and matching action,
// ready, failed and recently finished jobs. Updates in place while only progress
// and times change.
import { api } from "../api.js";
import { clear, h, setAccent, svgIcon } from "../shared/dom.js";
import { openMenu } from "../shared/menu.js";
import { go } from "../shared/nav.js";
import { dialog, fail, toast } from "../ui.js";
import { meter } from "../shared/meter.js";
import { badge, empty, errorState, iconButton, itemTile, spinner } from "../widgets.js";
import { launchFlow } from "./product.js";
import { explainCode } from "../errors.js";
import { bytes, clock, countdown, duration, rate } from "../shared/format.js";
import { t } from "../shared/i18n/index.js";
import { openFlow } from "./library.js";

const CLASS = { user: ["dl.class.user", "plain"], required: ["dl.class.required", "warn"], auto: ["dl.class.auto", "muted"], preload: ["dl.class.preload", "muted"] };

/// Time left: “3 min left”.
function eta(s) {
  return s === null || s === undefined ? "" : t("dl.left", { time: duration(s) });
}

function kindText(j) {
  if (j.kind === "install")
    return t("dl.kind.install");
  if (j.kind === "preload")
    return t("dl.kind.preload", { version: j.version_to ?? "" }).trim();
  return j.version_from && j.version_to ? t("dl.kind.updateFromTo", { from: j.version_from, to: j.version_to }) : t("dl.kind.update");
}

/// Text and action for each wait reason (table D.1).
function waitInfo(j) {
  const now = Date.now() / 1000;
  const r = j.wait_reason;
  if (j.state === "paused")
    return { text: t("dl.wait.paused"), action: [t("dl.act.resume"), "resume"] };
  switch (r) {
    case "needs_login":
      return { text: t("dl.wait.needs_login", { server: j.server_name }), action: [t("dl.act.login"), "login"] };
    case "disk_space":
      return { text: t("dl.wait.disk_space"), action: [t("dl.act.recheck"), "now"] };
    case "metered":
      return { text: t("dl.wait.metered"), action: [t("dl.act.now"), "now"] };
    case "battery":
      return { text: t("dl.wait.battery"), action: [t("dl.act.now"), "now"] };
    case "window":
      return { text: j.retry_at ? t("dl.wait.window", { time: clock(j.retry_at) }) : t("dl.wait.windowClosed"), action: [t("dl.act.now"), "now"] };
    case "running_app":
      return { text: t("dl.wait.running_app"), action: [t("dl.act.now"), "now"] };
    case "rate_limited":
    case "backoff":
      return { text: t("dl.wait.busy", { time: countdown((j.retry_at ?? now) - now) }), action: j.retry_after_server ? null : [t("dl.act.tryNow"), "now"], countdown: true };
    case "maintenance":
      return { text: j.retry_at ? t("dl.wait.maintenanceUntil", { server: j.server_name, time: clock(j.retry_at) }) : t("dl.wait.maintenance", { server: j.server_name }), action: null };
    case "offline":
      return { text: t("dl.wait.offline"), action: [t("dl.act.retry"), "now"] };
    default:
      return { text: j.retry_at && j.retry_at > now ? t("dl.wait.startsIn", { time: countdown(j.retry_at - now) }) : t("dl.wait.generic"), action: [t("dl.act.now"), "now"], countdown: !!j.retry_at };
  }
}

/// Cancel removes the job and everything downloaded for it; ask first only when a
/// lot is already there.
async function cancelFlow(j) {
  const much = j.bytes_done >= 50_000_000 || (j.bytes_total > 0 && j.bytes_done / j.bytes_total >= 0.25);
  if (much) {
    const ok = await dialog(t("dl.cancelTitle", { name: j.name }), [h("p", null, t("dl.cancelText", { size: bytes(j.bytes_done) }))], [{ label: t("dl.cancelConfirm"), value: "yes", kind: "danger", action: "cancel-confirm" }], { tone: "danger", focusCancel: true, cancelLabel: t("dl.keepDownloading") });
    if (!ok)
      return;
  }
  await act(j, "cancel");
}


async function act(j, action) {
  if (action === "login") {
    go({ page: "servers" });
    return;
  }
  try {
    await api.downloadAction(j.job_id, action);
  }
  catch (e) {
    fail(e);
  }
}

function art(j, size = "m") {
  return itemTile({ serverId: j.server_id, hash: j.icon, name: j.name, color: j.accent?.color ?? null, size });
}

/// Row of an active job: icon, name, thin bar, size and time on the right, pause.
/// `update` sets values in place.
function activeRow(j) {
  const m = meter(t("dl.progress", { name: j.name }));
  const size = h("span", { class: "dl-size num" });
  const speed = h("span", { class: "dl-speed num" });
  const pause = iconButton("pause", t("dl.pause"), () => act(j, "pause"), "btn btn-quiet btn-sm", true);
  pause.dataset.action = "pause";
  const cancel = iconButton("close", t("dl.cancel"), () => cancelFlow(j), "btn btn-quiet btn-sm", true);
  const el = h("li", { class: "dl-item dl-active", ariaLabel: j.name, attrs: { "data-job": j.job_id } },
    art(j, "s"),
    h("div", { class: "dl-body" },
      h("div", { class: "dl-title-line" },
        h("span", { class: "dl-name ellipsis", title: j.name }, j.name),
        j.kind === "install" ? null : h("span", { class: "dl-kind" }, kindText(j)),
        h("span", { class: "grow" }),
        size,
        speed),
      m.el),
    h("div", { class: "dl-actions" }, pause, cancel));
  setAccent(el, j.accent);
  const update = (x) => {
    const exact = x.bytes_total ? Math.min(100, (x.bytes_done / x.bytes_total) * 100) : null;
    m.set(exact, x.bytes_total ? Math.min(100, (x.reused_bytes / x.bytes_total) * 100) : 0);
    size.textContent = x.bytes_total ? t("dl.of", { done: bytes(x.bytes_done), total: bytes(x.bytes_total) }) : t("dl.preparing");
    size.title = x.reused_bytes ? t("dl.reused", { size: bytes(x.reused_bytes) }) : "";
    if (x.stopping)
      speed.textContent = t(x.stopping === "cancel" ? "dl.cancelling" : "dl.pausing");
    else if (x.speed_calculating)
      speed.textContent = t("dl.calculating");
    else
      speed.textContent = [x.speed_bps ? rate(x.speed_bps) : "", x.eta_seconds !== null && x.eta_seconds !== undefined ? eta(x.eta_seconds) : ""].filter(Boolean).join(t("sep"));
    pause.disabled = cancel.disabled = !!x.stopping;
    el.classList.toggle("is-stopping", !!x.stopping);
  };
  update(j);
  return { el, update };
}

/// Queue row: drag handle, position, name, server, size, class, menu;
/// Alt+Arrow Up/Down moves it.
function queueRow(j, index, count, announce) {
  const [cKey, cKind] = CLASS[j.class] ?? [j.class, "muted"];
  const cText = t(cKey);
  const more = h("button", { class: "btn btn-quiet btn-icon btn-more", title: t("dl.more"), ariaLabel: t("dl.actionsFor", { name: j.name }), attrs: { "aria-haspopup": "menu", "aria-expanded": "false" } }, svgIcon("more"));
  more.addEventListener("click", () => openMenu({
    label: t("dl.actionsFor", { name: j.name }),
    anchor: more,
    items: [
      { label: t("dl.next"), icon: "bolt", disabled: index === 0, onSelect: () => act(j, "next") },
      { label: t("dl.up"), icon: "up", disabled: index === 0, onSelect: () => act(j, "up") },
      { label: t("dl.down"), icon: "down", disabled: index === count - 1, onSelect: () => act(j, "down") },
      "separator",
      { label: t("dl.pause"), icon: "pause", onSelect: () => act(j, "pause") },
      { label: t("dl.cancel"), icon: "close", danger: true, onSelect: () => cancelFlow(j) },
    ],
  }));
  const el = h("li", {
    class: "dl-queue-row",
    ariaLabel: t("dl.queueAria", { pos: index + 1, name: j.name, class: cText }),
    attrs: { tabindex: "0", draggable: "true", "data-job": j.job_id },
    on: {
      keydown: async (e) => {
        if (e.target !== el || !e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown"))
          return;
        e.preventDefault();
        const up = e.key === "ArrowUp";
        if ((up && index === 0) || (!up && index === count - 1))
          return;
        await api.downloadMove(j.job_id, up ? -1 : 1).catch(fail);
        announce(t("dl.moved", { name: j.name, dir: t(up ? "dl.dir.up" : "dl.dir.down"), pos: index + (up ? 0 : 2) }), j.job_id);
      },
      dragstart: (e) => {
        e.dataTransfer?.setData("text/plain", String(index));
        el.classList.add("is-dragging");
      },
      dragend: () => el.classList.remove("is-dragging"),
      dragover: (e) => {
        e.preventDefault();
        el.classList.add("is-drop");
      },
      dragleave: () => el.classList.remove("is-drop"),
      drop: async (e) => {
        e.preventDefault();
        el.classList.remove("is-drop");
        const from = Number(e.dataTransfer?.getData("text/plain"));
        if (Number.isFinite(from) && from !== index) {
          const moved = document.querySelector(`.dl-queue-row:nth-child(${from + 1})`);
          await api.downloadMove(Number(moved?.getAttribute("data-job")), index - from).catch(fail);
        }
      },
    },
  },
  h("span", { class: "dl-grip", title: t("dl.drag"), attrs: { "aria-hidden": "true" } }, svgIcon("grip")),
  h("span", { class: "dl-pos num", attrs: { "aria-hidden": "true" } }, String(index + 1)),
  art(j, "s"),
  h("span", { class: "dl-name ellipsis", title: `${j.name}, ${j.server_name}` }, j.name),
  j.class === "user" ? h("span") : badge(cText, cKind),
  h("span", { class: "dl-size num" }, j.bytes_total ? bytes(j.bytes_total) : kindText(j)),
  more);
  setAccent(el, j.accent);
  return el;
}

function waitRow(j) {
  const info = waitInfo(j);
  const text = h("span", { class: "dl-reason text-s" }, info.text);
  const el = h("li", { class: "dl-row", attrs: { "data-job": j.job_id } },
    art(j, "s"),
    h("div", { class: "dl-row-main" }, h("span", { class: "dl-name ellipsis", title: t("dl.kindAt", { kind: kindText(j), server: j.server_name }) }, j.name), text),
    j.bytes_total ? h("span", { class: "text-s text-muted num" }, t("dl.of", { done: bytes(j.bytes_done), total: bytes(j.bytes_total) })) : h("span"),
    h("span", { class: "dl-row-actions" },
      info.action ? iconButton(info.action[1] === "resume" ? "play" : info.action[1] === "login" ? "user" : "refresh", info.action[0], () => act(j, info.action[1]), "btn btn-sm") : null,
      iconButton("close", t("dl.cancel"), () => cancelFlow(j), "btn btn-quiet btn-sm", true)));
  setAccent(el, j.accent);
  return { el, update: (x) => { text.textContent = waitInfo(x).text; } };
}

function failedRow(j) {
  const x = explainCode(j.error_code, j.error ?? t("dl.failed"));
  return h("li", { class: "dl-row dl-row-failed" },
    art(j, "s"),
    h("div", { class: "dl-row-main" },
      h("span", { class: "dl-name ellipsis" }, j.name),
      h("span", { class: "dl-error text-s" }, x.title),
      x.fix ? h("span", { class: "text-s text-muted" }, x.fix) : null,
      j.error_detail ? h("details", { class: "details" }, h("summary", null, t("common.details")), h("code", { class: "code-line" }, j.error_detail)) : null),
    h("span"),
    h("span", { class: "dl-row-actions" }, iconButton("refresh", t("dl.retry"), () => act(j, "resume"), "btn btn-sm")));
}

function doneRow(j) {
  return h("li", { class: "dl-row" },
    art(j, "s"),
    h("div", { class: "dl-row-main" }, h("span", { class: "dl-name ellipsis" }, j.name), h("span", { class: "text-s text-muted" }, j.state === "canceled" ? t("dl.canceled") : t("dl.finished", { kind: kindText(j) }))),
    h("span", { class: "text-s text-muted num" }, j.finished_at ? clock(j.finished_at) : ""),
    h("span", { class: "dl-row-actions" }, j.state === "done"
      ? h("button", { class: "act act-sm", onClick: () => (j.launchable ? launchFlow(j.server_id, j.item_id, j.name) : openFlow(j.server_id, j.item_id, j.name)) }, h("span", { class: "act-label" }, j.launchable && j.game ? t("act.play") : t("act.open")))
      : null));
}

function section(title, tools, ...body) {
  return h("section", { class: "dl-section" }, h("div", { class: "dl-section-head" }, h("h2", { class: "dl-section-title" }, title), tools), ...body);
}

const GLOBAL = { metered: "dl.global.metered", battery: "dl.global.battery" };

/** State of a shown page. */
const pages = new WeakMap();

function signature(v) {
  return `${v.all_paused}|${v.global_wait}|` + v.jobs.map((j) => `${j.job_id}:${j.state}:${j.position}:${j.wait_reason}:${j.class}:${j.stopping ?? ""}`).join(",");
}

/// Redraws the page or updates progress and times in place.
export function renderDownloads(root, v) {
  const st = pages.get(root) ?? { sig: "", rows: new Map(), head: null, live: null, focusJob: null, tools: null, sub: null };
  pages.set(root, st);
  if (st.sig === signature(v)) {
    for (const j of v.jobs)
      st.rows.get(j.job_id)?.update(j);
    st.head?.(v);
    return;
  }
  const focused = document.activeElement instanceof HTMLElement ? document.activeElement.closest("[data-job]")?.getAttribute("data-job") : null;
  st.sig = signature(v);
  st.rows = new Map();
  clear(root);
  const live = h("div", { class: "sr-only", attrs: { "aria-live": "polite" } });
  st.live = live;
  const announce = (text, job) => {
    live.textContent = text;
    st.focusJob = String(job);
  };
  // Header line: total speed and time left; Pause all and settings sit in the page head.
  const total = st.sub ?? h("p", { class: "dl-total num" });
  st.head = (x) => {
    const parts = [x.speed_bps ? rate(x.speed_bps) : x.speed_calculating ? t("dl.calculating") : "", x.eta_seconds !== null && x.eta_seconds !== undefined ? eta(x.eta_seconds) : ""].filter(Boolean);
    total.textContent = parts.join(t("sep"));
  };
  st.head(v);
  const open = v.jobs.filter((j) => !["done", "canceled", "failed"].includes(j.state));
  const tools = pages.get(root)?.tools;
  if (tools)
    tools.replaceChildren(
      open.length ? iconButton(v.all_paused ? "play" : "pause", v.all_paused ? t("dl.resumeAll") : t("dl.pauseAll"), () => api.downloadsPauseAll(!v.all_paused).catch(fail), "btn btn-sm") : null,
      iconButton("settings", t("dl.settings"), () => go({ page: "settings", section: "downloads" }), "btn btn-quiet btn-sm", true));
  root.append(live);
  total.hidden = !open.length;
  if (v.global_wait && GLOBAL[v.global_wait])
    root.append(h("div", { class: "note note-warn dl-band" }, svgIcon("warning"), h("span", null, t(GLOBAL[v.global_wait]))));
  const by = (s) => v.jobs.filter((j) => s.includes(j.state));
  const active = by(["active", "verifying", "applying"]);
  const queued = by(["queued"]);
  const waiting = by(["waiting", "paused"]);
  const ready = by(["ready"]);
  const failed = by(["failed"]);
  const done = by(["done", "canceled"]);
  if (!v.jobs.length) {
    root.append(empty(t("dl.empty.title"), t("dl.empty.text"), null, "downloads"));
    return;
  }
  if (active.length) {
    const rows = active.map((j) => {
      const r = activeRow(j);
      st.rows.set(j.job_id, r);
      return r.el;
    });
    root.append(h("ul", { class: "dl-list dl-list-active", ariaLabel: t("dl.sec.active") }, ...rows));
  }
  if (queued.length) {
    const list = h("ol", { class: "dl-queue", ariaLabel: t("dl.sec.next") }, ...queued.map((j, i) => queueRow(j, i, queued.length, announce)));
    root.append(section(t("dl.sec.next"), null, list));
  }
  if (waiting.length) {
    const list = h("ul", { class: "dl-rows" }, ...waiting.map((j) => {
      const r = waitRow(j);
      st.rows.set(j.job_id, r);
      return r.el;
    }));
    root.append(section(t("dl.sec.waiting"), null, list));
  }
  if (ready.length)
    root.append(section(t("dl.sec.ready"), null, h("ul", { class: "dl-rows" }, ...ready.map((j) => h("li", { class: "dl-row" }, art(j, "s"), h("div", { class: "dl-row-main" }, h("span", { class: "dl-name ellipsis" }, j.name), h("span", { class: "text-s text-muted" }, t("dl.ready.text", { name: j.name }))), h("span"), h("span"))))));
  if (failed.length)
    root.append(section(t("dl.sec.failed"), null, h("ul", { class: "dl-rows" }, ...failed.map(failedRow))));
  if (done.length)
    root.append(section(t("dl.sec.done"), h("button", { class: "btn btn-quiet btn-sm", onClick: () => api.downloadsClear().then(() => toast(t("dl.cleared"), "ok"), fail) }, t("dl.clear")), h("ul", { class: "dl-rows" }, ...done.map(doneRow))));
  const want = st.focusJob ?? focused;
  if (want) {
    const n = root.querySelector(`.dl-queue-row[data-job="${CSS.escape(want)}"]`);
    if (n instanceof HTMLElement)
      n.focus();
    st.focusJob = null;
  }
}

export function downloadsPage(root) {
  const body = h("div", { class: "dl-page" }, spinner());
  const tools = h("div", { class: "page-actions" });
  const sub = h("p", { class: "page-sub dl-total num", attrs: { hidden: true } });
  pages.set(body, { sig: "", rows: new Map(), head: null, live: null, focusJob: null, tools, sub });
  root.append(h("header", { class: "page-head" }, h("div", { class: "page-title" }, h("h1", null, t("nav.downloads")), sub), tools), body);
  const load = () => api.downloads().then((v) => renderDownloads(body, v), (e) => {
    clear(body);
    body.appendChild(errorState(e, load, t("dl.loadFailed")));
  });
  load();
  return body;
}
