// Account and background checks per server (D.3): cards “Account” and “Background checks”.
import { api } from "../api.js";
import { h, svgIcon } from "../shared/dom.js";
import { date, duration, relative } from "../shared/format.js";
import { t, tn } from "../shared/i18n/index.js";
import { confirmExternal, dialog, fail, toast } from "../ui.js";
import { badge, iconButton } from "../widgets.js";
import { tip } from "../shared/tip.js";

function link(label, url) {
  return h("button", { class: "link-btn", onClick: () => confirmExternal(url) }, label);
}

/// Sign-out (or switch) dialog: what stays, what pauses, what is canceled.
export async function signOutFlow(s, refresh, switchAccount) {
  const [lib, dl] = await Promise.all([api.library().catch(() => []), api.downloads().catch(() => ({ jobs: [] }))]);
  const mine = lib.filter((l) => l.server_id === s.id);
  const protectedN = mine.filter((l) => l.access.state !== "ended" && l.owner_account).length;
  const running = dl.jobs.filter((j) => j.server_id === s.id && !["done", "failed", "canceled"].includes(j.state)).length;
  const body = [h("p", null, tn("acc.out.keep", mine.length))];
  if (protectedN)
    body.push(h("p", null, tn("acc.out.paused", protectedN)));
  if (running)
    body.push(h("p", null, tn("acc.out.cancel", running)));
  const ok = await dialog(t(switchAccount ? "acc.switch.title" : "acc.out.title", { server: s.name }), body,
    [{ label: t(switchAccount ? "acc.switch" : "acc.signOut"), value: "yes", kind: "primary" }], { focusCancel: true });
  if (!ok)
    return;
  try {
    await api.logout(s.id);
    toast(t("acc.out.done", { server: s.name }), "ok");
    if (switchAccount)
      await api.login(s.id, false);
  }
  catch (e) {
    fail(e);
  }
  refresh();
}

function cardShell(icon, title, ...body) {
  return h("section", { class: "subcard" }, h("h3", { class: "subcard-title" }, svgIcon(icon), title), ...body);
}

/// Card “Account”: signed out, signed in, expired or blocked by policy.
export function accountCard(s, refresh) {
  if (!s.has_auth)
    return null;
  const rows = [];
  const actions = [];
  if (s.session === "blocked") {
    rows.push(h("p", null, badge(t("acc.blocked"), "danger")), h("p", { class: "text-muted text-s" }, t("acc.blocked.text")));
  }
  else if (s.session === "signed_in" || s.session === "offline") {
    rows.push(h("p", { class: "acc-name" }, h("strong", null, s.display_name ?? t("acc.unnamed"))));
    rows.push(h("p", { class: "text-muted text-s" }, s.session_expires ? t("acc.signedInUntil", { date: date(s.session_expires) }) : t("acc.signedIn")));
    if (s.account_url)
      actions.push(iconButton("external", t("acc.manage"), () => confirmExternal(s.account_url), "btn btn-sm"));
    actions.push(iconButton("logout", t("acc.signOut"), () => signOutFlow(s, refresh, false), "btn btn-sm"));
    actions.push(h("button", { class: "btn btn-quiet btn-sm", onClick: () => signOutFlow(s, refresh, true) }, t("acc.switch")));
  }
  else if (s.session === "expired") {
    rows.push(h("p", null, badge(t("acc.expired"), "warn")), h("p", { class: "text-muted text-s" }, tn("acc.expired.text", s.background.protected)));
    actions.push(iconButton("user", t("acc.signInAgain"), () => api.login(s.id, false).then(refresh, fail), "btn btn-primary btn-sm"));
  }
  else {
    rows.push(h("p", null, t("acc.signedOut")));
    actions.push(iconButton("user", t("acc.signIn"), () => api.login(s.id, false).then(refresh, fail), "btn btn-primary btn-sm"));
    if (s.registration)
      actions.push(h("button", { class: "btn btn-sm", onClick: () => api.login(s.id, true).then(refresh, fail) }, t("acc.create")));
  }
  const facts = h("dl", { class: "facts-inline" },
    h("dt", null, t("acc.via")), h("dd", null, s.auth_host ?? s.host));
  return cardShell("user", t("acc.title"),
    ...rows,
    actions.length ? h("div", { class: "actions" }, ...actions) : null,
    facts,
    s.terms_url || s.privacy_url ? h("p", { class: "subcard-links" }, s.terms_url ? link(t("acc.terms"), s.terms_url) : null, s.privacy_url ? link(t("acc.privacy"), s.privacy_url) : null) : null);
}

/// Card “Background checks”: switch, explanation, last/next check, Check now.
export function backgroundCard(s, refresh) {
  const b = s.background;
  const input = h("input", { type: "checkbox", checked: s.background_updates });
  input.addEventListener("change", () => api.setBackgroundUpdates(s.id, input.checked).then(refresh, fail));
  const sw = h("label", { class: "switch" }, input, h("span", { class: "switch-track", attrs: { "aria-hidden": "true" } }), h("span", { class: "switch-label" }, t("bg.switch"), " ", tip(t("bg.text", { hours }))));
  const hours = Math.round(b.interval_seconds / 3600);
  let state;
  if (!b.installed)
    state = t("bg.none");
  else if (!s.background_updates)
    state = t("bg.off");
  else if (b.last_check)
    state = b.next_check ? t("bg.last", { when: relative(b.last_check), next: duration(b.next_check - Date.now() / 1000) }) : t("bg.lastOnly", { when: relative(b.last_check) });
  else
    state = t("bg.never");
  const check = iconButton("refresh", t("bg.checkNow"), async () => {
    check.disabled = true;
    try {
      const n = await api.checkNow(s.id);
      toast(n ? tn("bg.checked", n) : t("bg.upToDate"), "ok");
    }
    catch (e) {
      fail(e);
    }
    refresh();
  }, "btn btn-sm");
  return cardShell("clock", t("bg.title"),
    sw,
    h("p", { class: "text-s" }, state),
    h("div", { class: "actions" }, check));
}
