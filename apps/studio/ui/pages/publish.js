// Publish: what changes, the checks (Studio and server inspector), then one click.
// Everything is signed here; the server only receives finished files.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { bytes } from "../shared/format.js";
import { t, tn, tOr } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { attention, busy, button, check, pageHead } from "../form.js";
import { tip } from "../shared/tip.js";
import { badge } from "../shared/tiles.js";
import { explain } from "../errors.js";
import { refreshProject } from "../main.js";
import { fail, toast } from "../ui.js";
import { onlineNote } from "../setup/diagnose.js";
import { syncBanner } from "../sync.js";

const FIX = {
  not_connected: ["store", "server"], legal_incomplete: ["store", "legal"], no_items: ["item", null],
  root_keys_on_computer: ["keys", "backup"], root_expiring: ["keys", "keys"], server_keys_pending: ["store", "server"],
  profile_rule: ["store", "markets"], profile_stale: ["store", "markets"], profile_unknown: ["store", "markets"],
  markets_invalid: ["store", "markets"], high_risk_unacknowledged: ["store", "markets"], no_demo_items: ["store", "markets"],
};

function issueRow(i) {
  const tone = i.level === "error" ? "danger" : i.level === "info" ? "info" : "warn";
  const target = FIX[i.code] ?? (i.item ? ["item", i.item] : null);
  const open = target ? button(t("check.fix"), `fix-${i.code}${i.item ? "-" + i.item : ""}`, () => {
    if (target[0] === "item")
      go({ page: "item", id: target[1] ?? i.item ?? null, tab: i.code === "no_age_rating" ? "age" : i.code === "no_release" ? "releases" : i.code === "placeholder_icon" ? "media" : i.code.includes("price") || i.code.includes("purchase") ? "access" : "page" });
    else
      go({ page: target[0], tab: target[1] });
  }, "quiet sm") : null;
  const hint = tOr(`check.${i.code}.hint`, "");
  return h("li", { class: `issue issue-${tone}` }, svgIcon(i.level === "error" ? "warning" : "info"),
    h("span", { class: "grow attn-text" }, tOr(`check.${i.code}`, i.code), i.detail ? h("span", { class: "issue-detail" }, i.detail) : null, hint ? tip(hint) : null), open);
}

/// Checks grouped: the store first, then one collapsible group per item. Groups
/// with an error start open.
function issueGroups(issues, names) {
  const order = { error: 0, warn: 1, info: 2 };
  const groups = new Map();
  for (const i of [...issues].sort((a, b) => order[a.level] - order[b.level]))
    groups.set(i.item ?? "", [...(groups.get(i.item ?? "") ?? []), i]);
  const out = [];
  for (const [item, list] of [...groups].sort((a, b) => (a[0] === "" ? -1 : b[0] === "" ? 1 : a[0].localeCompare(b[0])))) {
    const errors = list.some((i) => i.level === "error");
    const summary = h("summary", { class: "check-head" },
      svgIcon(errors ? "warning" : "info", `ico ${errors ? "text-danger" : "text-warn"}`),
      h("span", { class: item && !names.has(item) ? "check-name mono" : "check-name" }, item ? names.get(item) ?? item : t("pub.storeChecks")),
      item && names.has(item) ? h("span", { class: "attn-id" }, item) : null,
      h("span", { class: "check-count" }, String(list.length)));
    out.push(h("details", { class: "check-group", attrs: { open: errors ? "" : null, "data-item": item || "store" } }, summary, h("ul", { class: "issues" }, ...list.map(issueRow))));
  }
  return out;
}

function changeName(n) {
  const m = /^items\/(.+)$/.exec(n) ?? /^releases\/(.+)$/.exec(n);
  if (m)
    return t(n.startsWith("items/") ? "pub.chItem" : "pub.chRelease", { id: m[1] });
  if (n.startsWith("catalog/"))
    return t("pub.chCatalog");
  if (n.startsWith("strings/"))
    return t("pub.chStrings", { lang: n.slice(8) });
  if (n.startsWith("look/"))
    return t("pub.chLook");
  return tOr(`pub.ch.${n}`, n);
}

const STATE_TONE = { draft: "info", changed: "warn", removed: "danger", published: "ok" };

/** Badge for Draft, Published, Changed or Removed. */
export function stateBadge(state) {
  return badge(t(`state.${state}`), STATE_TONE[state] ?? "muted");
}

export function publishPage(root, app) {
  const body = h("div", { class: "publish" });
  const choose = h("section", { class: "section publish-select", attrs: { "aria-labelledby": "pub-select-title" } });
  /** @type {{ items: string[], store: boolean } | null} */
  let selection = null;
  const progress = h("div", { class: "progress", hidden: true }, h("div", { class: "progress-bar" }, h("span", { class: "progress-fill" })), h("p", { class: "text-s progress-text" }));
  const run = button(t("pub.run"), "publish-run", () => doRun(), "primary");
  run.disabled = true;
  const recheck = button(t("pub.recheck"), "publish-check", () => load(), "quiet", "refresh");
  /** Item names for the check groups (from the plan). */
  const names = new Map();
  const head = pageHead(t("pub.title"), null, recheck, run);
  const statusLine = h("p", { class: "page-sub publish-state", attrs: { "aria-live": "polite" } });
  head.querySelector(".page-title")?.append(statusLine);
  root.append(head, app.project.server ? syncBanner(() => go({ page: "publish" }), true) : "", progress, choose, body);

  const fill = progress.querySelector(".progress-fill");
  const text = progress.querySelector(".progress-text");
  let unlisten = null;
  api.onProgress((p) => {
    progress.hidden = false;
    const frac = p.total ? p.done / p.total : 0;
    fill.style.width = `${Math.round(frac * 100)}%`;
    text.textContent = p.phase === "uploading"
      ? t("pub.uploading", { done: p.done, total: p.total, newc: p.new_chunks, all: p.all_chunks, size: bytes(p.bytes) })
      : t(`pub.phase.${p.phase}`);
  }).then((u) => { unlisten = u; }, () => undefined);
  const stop = new MutationObserver(() => {
    if (!document.contains(root)) {
      unlisten?.();
      stop.disconnect();
    }
  });
  stop.observe(document.body, { childList: true, subtree: true });

  async function load() {
    clear(body);
    run.disabled = true;
    body.appendChild(h("p", { class: "text-muted" }, svgIcon("refresh", "ico spin"), t("pub.checking")));
    await busy(recheck, async () => {
      try {
        const c = await api.publishCheck(selection);
        progress.hidden = true;
        paint(c);
      }
      catch (e) {
        clear(body);
        fail(e);
      }
    });
  }

  function paint(c) {
    clear(body);
    const warns = c.issues.filter((i) => i.level !== "error");
    const s = c.server;
    run.disabled = !c.ready;
    const status = c.ready
      ? attention("ok", "check", warns.length ? tn("pub.readyWarn", warns.length) : t("pub.ready"))
      : attention("danger", "warning", t("pub.blocked"));
    statusLine.replaceChildren(...status.childNodes);
    statusLine.className = `page-sub publish-state ${c.ready ? "text-ok" : "text-danger"}`;
    if (c.server_error) {
      const x = explain(c.server_error);
      body.appendChild(h("ul", { class: "attn-list" }, attention("danger", "cloud-off", x.title, null, [x.fix, x.detail].filter(Boolean).join(" "))));
    }
    if (c.issues.length)
      body.appendChild(h("section", { class: "section" }, h("h2", { class: "section-title" }, t("pub.checks")), h("div", { class: "check-groups" }, ...issueGroups(c.issues, names))));
    if (s) {
      // Collapsed by default: the list is for checking, not for every publish.
      body.appendChild(h("details", { class: "section changes-box", attrs: { open: s.errors.length ? true : null } },
        h("summary", { class: "section-title" }, t("pub.changes"), tip(t("pub.inspector", { items: s.items, manifests: s.manifests, chunks: s.chunks }))),
        s.changed.length
          ? h("ul", { class: "changes" }, ...s.changed.map((n) => h("li", null, svgIcon("check"), changeName(n))))
          : h("p", { class: "text-muted" }, t("pub.noChanges")),
        h("p", { class: "text-s text-muted" }, t("pub.transfer", { newc: c.uploaded_chunks, all: c.all_chunks })),
        ...s.warnings.map((w) => h("p", { class: "text-s text-warn mono" }, w)),
        ...s.errors.map((w) => h("p", { class: "text-s text-danger mono" }, w))));
    }
  }

  async function doRun() {
    await busy(run, async () => {
      progress.hidden = false;
      try {
        const o = await api.publishRun(selection);
        fill.style.width = "100%";
        progress.hidden = true;
        toast(t("pub.doneToast"), "ok", t("pub.doneHint"));
        await refreshProject();
        clear(body);
        body.append(h("div", { class: "note note-ok published" }, svgIcon("check"), h("span", null, t("pub.done", { v: o.report.versions.snapshot }), o.uploaded_chunks ? ` ${t("pub.doneMore", { newc: o.uploaded_chunks, size: bytes(o.bytes) })}` : "")),
          h("p", { class: "text-muted" }, o.report.timestamp_by_server ? t("pub.tsServer") : t("pub.tsLocal")));
        run.disabled = true;
        selectList().catch(fail);
        // Check from the outside like a client: is exactly this version online?
        const online = h("div", { class: "diag-online-box" }, h("p", { class: "loading text-muted" }, h("span", { class: "spinner", attrs: { "aria-hidden": "true" } }), t("diag.checkingOnline")));
        body.append(online);
        api.publishVerify(o.report).then((d) => {
          clear(online);
          online.append(onlineNote(d));
        }, (e) => {
          clear(online);
          online.append(h("div", { class: "note note-warn" }, svgIcon("warning"), h("span", null, t("diag.verifyFailed"), " ", e?.message ?? "")));
        });
      }
      catch (e) {
        progress.hidden = true;
        fail(e);
        load();
      }
    });
  }

  /// List of changed items with a checkbox each; unchecked items keep their last
  /// published state on the server.
  async function selectList() {
    clear(choose);
    const plan = await api.publishPlan();
    const boxes = [];
    const rows = plan.items.map((i) => {
      names.set(i.id, i.name);
      const c = check(`sel-${i.id}`, i.name, true, "");
      c.classList.add("publish-pick");
      boxes.push([i.id, c.querySelector("input")]);
      const versions = i.state === "changed" && i.local_version !== i.published_version && i.published_version
        ? t("pub.versionChange", { from: i.published_version, to: i.local_version ?? "–" })
        : i.local_version ?? "";
      return h("li", { class: "publish-row", attrs: { "data-item": i.id } }, c, h("span", { class: "mono text-xs text-muted" }, i.id), h("span", { class: "text-s" }, versions), stateBadge(i.state));
    });
    let storeBox = null;
    if (plan.store !== "published") {
      const c = check("sel-store", t("pub.storeRow"), true, "");
      c.title = t("pub.storeRowHint");
      c.classList.add("publish-pick");
      storeBox = c.querySelector("input");
      if (plan.first_publish && storeBox) {
        storeBox.disabled = true;
        c.title = t("pub.storeFirst");
      }
      rows.push(h("li", { class: "publish-row publish-row-store", attrs: { "data-item": "store" } }, c, h("span"), h("span"), stateBadge(plan.store)));
    }
    choose.append(h("h2", { class: "section-title", attrs: { id: "pub-select-title" } }, t("pub.select"), tip(t("pub.selectHint"))));
    if (!rows.length) {
      choose.append(h("ul", { class: "attn-list" }, attention("ok", "check", t("pub.nothingChanged", { n: plan.unchanged }))));
      selection = null;
      return;
    }
    choose.append(h("ul", { class: "publish-list" }, ...rows),
      plan.unchanged ? h("p", { class: "text-s text-muted" }, tn("pub.unchanged", plan.unchanged)) : null);
    const update = () => {
      selection = { items: boxes.filter(([, b]) => b?.checked).map(([id]) => id), store: !storeBox || storeBox.checked };
      load();
    };
    for (const [, b] of boxes)
      b?.addEventListener("change", update);
    storeBox?.addEventListener("change", update);
    selection = { items: boxes.map(([id]) => id), store: true };
  }

  if (!app.project.server) {
    clear(body);
    body.appendChild(h("ul", { class: "attn-list" }, attention("warn", "cloud-off", t("check.not_connected"), button(t("overview.connect"), "go-connect", () => go({ page: "store", tab: "server" }), "sm"))));
    return;
  }
  selectList().then(load, (e) => {
    fail(e);
    load();
  });
}
