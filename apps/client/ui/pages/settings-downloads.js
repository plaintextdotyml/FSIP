// Settings → Downloads (D.1) and Privacy (D.3). Values set by policy are disabled and
// marked “Set by your organization”.
import { api } from "../api.js";
import { h, svgIcon } from "../shared/dom.js";
import { relative } from "../shared/format.js";
import { t } from "../shared/i18n/index.js";
import { fail, toast } from "../ui.js";
import { settingsGroup as group } from "../widgets.js";
import { tip } from "../shared/tip.js";

function field(label, control, locked) {
  return h("label", { class: "field" }, h("span", { class: "field-label" }, label), control, locked ? h("span", { class: "text-muted text-s locked" }, svgIcon("shield"), t("dls.locked")) : null);
}

function check(label, checked, locked) {
  const input = h("input", { type: "checkbox", checked });
  input.disabled = !!locked;
  return [input, h("label", { class: "switch" }, input, h("span", { class: "switch-track", attrs: { "aria-hidden": "true" } }), h("span", null, h("span", { class: "switch-label" }, label), locked ? h("span", { class: "switch-hint" }, t("dls.locked")) : null))];
}

function num(value, locked) {
  const i = h("input", { class: "input input-num", type: "number", placeholder: t("dls.noLimit"), value: value === null || value === undefined ? "" : String(value), attrs: { min: "1", step: "1" } });
  i.disabled = !!locked;
  return i;
}

function time(value) {
  const i = h("input", { class: "input input-time", type: "time", value: value ?? "" });
  return i;
}

/// Panel “Downloads”.
export function downloadsPanel() {
  const body = h("div", { class: "settings-form" });
  const panel = group(t("dls.title"), "downloads-settings", body);
  api.downloadSettings().then((view) => {
    const s = view.settings;
    const lock = (k) => view.locked.includes(k);
    const active = h("select", { class: "input select" }, ...[1, 2, 3].map((n) => {
      const o = h("option", null, String(n));
      o.value = String(n);
      o.selected = n === s.max_active;
      return o;
    }));
    active.disabled = lock("max_active");
    const limit = num(s.max_kbps, lock("max_kbps"));
    const limitRun = num(s.max_kbps_while_running, false);
    const [pauseRun, pauseRunRow] = check(t("dls.pauseRunning"), s.pause_auto_while_running, false);
    const [winOn, winRow] = check(t("dls.window"), !!s.window, lock("window"));
    const from = time(s.window?.from ?? "22:00");
    const to = time(s.window?.to ?? "06:00");
    from.disabled = to.disabled = lock("window");
    const metered = h("select", { class: "input select" }, ...["defer", "ask", "allow"].map((m) => {
      const o = h("option", null, t(`dls.metered.${m}`));
      o.value = m;
      o.selected = m === s.metered;
      return o;
    }));
    metered.disabled = lock("metered");
    const [battery, batteryRow] = check(t("dls.battery"), s.battery_guard, false);
    const save = h("button", { class: "btn btn-primary", onClick: () => {
      const n = (i) => (i.value.trim() ? Math.max(1, Math.round(Number(i.value))) : null);
      api.setDownloadSettings({
        ...s,
        max_active: Number(active.value),
        max_kbps: n(limit),
        max_kbps_while_running: n(limitRun),
        pause_auto_while_running: pauseRun.checked,
        window: winOn.checked ? { from: from.value || "22:00", to: to.value || "06:00" } : null,
        utc_offset_minutes: -new Date().getTimezoneOffset(),
        metered: metered.value,
        battery_guard: battery.checked,
      }).then(() => toast(t("dls.saved"), "ok"), fail);
    } }, t("dls.save"));
    body.append(
      h("div", { class: "settings-grid" },
        field(t("dls.maxActive"), active, lock("max_active")),
        field(t("dls.limit"), limit, lock("max_kbps")),
        field(t("dls.limitRunning"), limitRun, false),
        field(t("dls.metered"), metered, lock("metered"))),
      pauseRunRow,
      winRow,
      h("div", { class: "settings-row" }, field(t("dls.windowFrom"), from, false), field(t("dls.windowTo"), to, false)),
      batteryRow,
      h("div", { class: "actions" }, save));
  }, fail);
  return panel;
}

/// Panel “Privacy”: main switch for background activity, per-server switches with
/// the time of the last contact, provider rating images.
export function privacyPanel(prefs) {
  const body = h("div", { class: "settings-form" });
  const [main, mainRow] = check(t("priv.background"), prefs.background_activity, false);
  main.addEventListener("change", () => api.uiPrefs().then((p) => api.setUiPrefs({ ...p, background_activity: main.checked })).catch(fail));
  const [badges, badgesRow] = check(t("priv.badges"), prefs.rating_badges, false);
  badges.addEventListener("change", () => api.uiPrefs().then((p) => api.setUiPrefs({ ...p, rating_badges: badges.checked })).catch(fail));
  const [names, namesRow] = check(t("priv.hideNames"), !!prefs.hide_account_names, false);
  names.addEventListener("change", () => api.uiPrefs().then((p) => api.setUiPrefs({ ...p, hide_account_names: names.checked })).catch(fail));
  namesRow.querySelector(".switch-label")?.append(" ", tip(t("priv.hideNamesTip")));
  const list = h("ul", { class: "priv-servers" });
  mainRow.querySelector(".switch-label")?.append(" ", tip(t("priv.backgroundText")));
  // Ratings (feedback@1): On / Read only / Off; the stricter of policy and setting wins.
  const fb = h("select", { class: "input select", name: "feedback", attrs: { "aria-labelledby": "priv-feedback" } },
    ...[["on", "priv.fb.on"], ["read_only", "priv.fb.readOnly"], ["off", "priv.fb.off"]].map(([v, k]) => h("option", { value: v }, t(k))));
  fb.value = prefs.feedback ?? "on";
  fb.addEventListener("change", () => api.uiPrefs().then((p) => api.setUiPrefs({ ...p, feedback: fb.value })).catch(fail));
  const fbRow = h("div", { class: "setting-row" }, h("span", { class: "setting-title", attrs: { id: "priv-feedback" } }, t("priv.fb"), tip(t("priv.fbTip"))), fb);
  body.append(mainRow, list, badgesRow, namesRow, fbRow);
  api.servers().then((all) => {
    for (const s of all) {
      const [on, row] = check(s.name, s.background_updates, false);
      on.addEventListener("change", () => api.setBackgroundUpdates(s.id, on.checked).catch(fail));
      list.appendChild(h("li", null, row, h("span", { class: "text-muted text-s" }, s.background.last_check ? t("priv.lastContact", { time: relative(s.background.last_check) }) : t("priv.never"))));
    }
  }, fail);
  return group(t("priv.title"), "privacy", body);
}

/**
 * Settings → Notifications (C6): system notifications behind one switch (off by
 * default), a switch per class, and per store what news may do. Security entries
 * always stay in the list.
 */
export function notificationsPanel() {
  const body = h("div", { class: "settings-form" });
  const classes = [["security", "ntf.class.security"], ["updates", "ntf.class.updates"], ["downloads", "ntf.class.downloads"], ["access", "ntf.class.access"], ["news", "ntf.class.news"]];
  api.notifySettings().then((s) => {
    const save = (patch) => api.setNotifySettings({ ...s, ...patch }).then((n) => Object.assign(s, n), fail);
    const [main, mainRow] = check(t("ntf.os"), s.os, s.locked);
    mainRow.querySelector(".switch-label")?.append(" ", tip(t("ntf.osTip")));
    const rows = classes.map(([c, key]) => {
      const [on, row] = check(t(key), s.os_classes.includes(c), s.locked);
      on.disabled = s.locked || !s.os;
      on.addEventListener("change", () => save({ os_classes: on.checked ? [...new Set([...s.os_classes, c])] : s.os_classes.filter((x) => x !== c) }));
      return [on, row];
    });
    main.addEventListener("change", () => {
      save({ os: main.checked });
      rows.forEach(([on]) => { on.disabled = !main.checked; });
    });
    const perStore = h("ul", { class: "priv-servers" });
    body.append(mainRow, h("div", { class: "ntf-classes" }, ...rows.map(([, r]) => r)),
      s.locked ? h("p", { class: "text-muted text-s" }, t("set.look.managed")) : null,
      h("h3", { class: "settings-sub" }, t("ntf.perStore")), perStore);
    api.servers().then((all) => {
      for (const srv of all) {
        const sel = h("select", { class: "input select select-s", attrs: { "aria-label": t("ntf.newsFor", { store: srv.name }) } },
          ...[["off", "ntf.news.off"], ["list", "ntf.news.list"], ["os", "ntf.news.os"]].map(([v, k]) => h("option", { value: v }, t(k))));
        api.storeNotify(srv.id).then((n) => {
          sel.value = n.news;
          sel.addEventListener("change", () => api.setStoreNotify(srv.id, { ...n, news: sel.value }).then((x) => Object.assign(n, x), fail));
        }, () => undefined);
        perStore.appendChild(h("li", { class: "ntf-store" }, h("span", { class: "ellipsis" }, srv.name), sel));
      }
    }, fail);
  }, fail);
  return group(t("ntf.title"), "notifications", body);
}
