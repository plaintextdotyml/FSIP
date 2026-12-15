// Frame bar of store pages (look@1, draft 5.1): belongs to the client, never styled
// by a store. Store name as text in the client font, the fingerprint of the Server ID,
// search, the trust symbol, “Pause motion” while something runs by itself, refresh
// and the store menu. The stage below is the store's.
import { api } from "./api.js";
import { h, svgEl, svgIcon } from "./shared/dom.js";
import { t } from "./shared/i18n/index.js";
import { justClosedBy, openMenu } from "./shared/menu.js";
import { back as goBack, canGoBack, go } from "./shared/nav.js";
import { confirmExternal, dialog, fail, toast } from "./ui.js";
import { decisionsDialog } from "./community.js";
import { details, iconButton, serverLabel, shortId, sourceHint, trustMark } from "./widgets.js";
import { confirmId } from "./pages/servers.js";
import { signOutFlow } from "./pages/account.js";
import { redeemDialog } from "./links.js";
import { date } from "./shared/format.js";
import { tip } from "./shared/tip.js";

/** Account names are untrusted text: one line, no control or direction marks, short. */
export function cleanName(n, max = 24) {
  const s = String(n ?? "").replace(/[\u0000-\u001f\u007f-\u009f\u200b-\u200f\u202a-\u202e\u2066-\u2069\ufeff]/g, "").replace(/\s+/g, " ").trim();
  return s.length > max ? `${s.slice(0, max - 1)}…` : s;
}

/**
 * Account chip of the frame (change 2027-01-J1): who is signed in at this store.
 * Signed out: “Sign in” (only with `auth`). Signed in: person symbol and name; the
 * popover names store and issuer from the checked manifest, the session end,
 * “Manage account” (the store's web page), “Purchases” and “Sign out…”. Never a
 * picture from the identity provider.
 */
export function accountChip(s, reload) {
  if (!s || !s.has_auth || s.session === "blocked")
    return null;
  const signedIn = s.session === "signed_in" || s.session === "offline";
  const issuer = s.auth_host ?? s.host;
  if (!signedIn) {
    const expired = s.session === "expired";
    return h("button", {
      class: `acct-chip acct-out${expired ? " acct-expired" : ""}`,
      title: expired ? t("chip.expiredTip", { host: issuer }) : t("chip.signInTip", { host: issuer }),
      attrs: { "data-action": "sign-in" },
      onClick: () => api.login(s.id, false).then(() => {
        document.dispatchEvent(new Event("fsip-servers"));
        reload();
      }, fail),
    }, svgIcon("user"), h("span", null, expired ? t("chip.signInAgain") : t("acc.signIn")));
  }
  const name = h("span", { class: "acct-name ellipsis" });
  const chip = h("button", { class: "acct-chip", attrs: { "aria-haspopup": "menu", "aria-expanded": "false", "data-action": "account" } }, svgIcon("user"), name);
  let hide = false;
  const shown = () => (hide ? t("chip.signedIn") : cleanName(s.display_name) || t("chip.signedIn"));
  const paint = () => {
    name.textContent = shown();
    chip.setAttribute("aria-label", t("chip.aria", { name: shown(), store: s.name }));
    chip.title = t("chip.aria", { name: shown(), store: s.name });
  };
  paint();
  api.uiPrefs().then((p) => {
    hide = !!p.hide_account_names;
    paint();
  }, () => undefined);
  // Fetched once per chip: device rights and whether the store has texts from users.
  let extra = null;
  const loadExtra = async () => {
    if (!extra) {
      const [dev, cfg] = await Promise.all([api.deviceView(s.id).catch(() => null), api.communityConfig(s.id).catch(() => null)]);
      extra = { dev, texts: !!cfg && (cfg.review_text !== "none" || cfg.post_comments) };
    }
    return extra;
  };
  chip.addEventListener("click", async () => {
    if (justClosedBy(chip))
      return;
    const x = await loadExtra();
    const head = h("div", { class: "acct-head" },
      h("strong", { class: "acct-head-name ellipsis" }, hide ? t("chip.signedIn") : cleanName(s.display_name, 64) || t("chip.signedIn")),
      h("span", { class: "acct-head-line ellipsis" }, t("chip.at", { store: s.name })),
      h("span", { class: "acct-head-line ellipsis", title: issuer }, t("chip.via", { host: issuer })),
      s.session_expires ? h("span", { class: "acct-head-line" }, t("chip.until", { date: date(s.session_expires) })) : null);
    const items = [];
    if (s.account_url)
      items.push({ label: t("acc.manage"), icon: "external", onSelect: () => confirmExternal(s.account_url) });
    items.push({ label: t("buy.purchases"), icon: "library", onSelect: () => go({ page: "purchases", id: s.id }) });
    if (s.has_redeem)
      items.push({ label: t("redeem.menu"), icon: "ticket", onSelect: () => redeemDialog(s) });
    if (x.dev?.count)
      items.push({ label: t("device.menu", { n: String(x.dev.count) }), icon: "monitor", onSelect: () => deviceDialog(s, x.dev, () => { extra = null; reload(); }) });
    if (x.texts)
      items.push({ label: t("cx.decisionsMenu"), icon: "info", onSelect: () => decisionsDialog(s) });
    items.push("separator", { label: t("chip.switch"), icon: "user", onSelect: () => switchAccount(s, reload) });
    items.push({ label: t("chip.signOut"), icon: "logout", onSelect: () => signOutFlow(s, () => {
      document.dispatchEvent(new Event("fsip-servers"));
      reload();
    }, false) });
    openMenu({ items, label: t("chip.menu"), anchor: chip, alignEnd: true, header: head, cls: "menu-account" });
  });
  return chip;
}

/**
 * “Switch account…”: one account per store. Switching signs out here and opens the
 * sign-in page of the store's issuer for the other account.
 */
async function switchAccount(s, reload) {
  const ok = await dialog(t("chip.switchTitle", { store: s.name }), [h("p", null, t("chip.switchText"), " ", tip(t("chip.switchTip", { host: s.auth_host ?? s.host })))],
    [{ label: t("chip.switchGo"), value: "yes", kind: "primary", action: "switch-account" }]);
  if (ok !== "yes")
    return;
  try {
    await api.logout(s.id);
    document.dispatchEvent(new Event("fsip-servers"));
    await api.login(s.id, false);
  }
  catch (e) {
    fail(e);
  }
  document.dispatchEvent(new Event("fsip-servers"));
  reload();
}

/**
 * Access that counts only on this device (device@1): move it to the signed-in account
 * or delete it. Deleting cannot be undone; installed items keep working until their
 * access is checked again.
 */
export async function deviceDialog(s, dev, done) {
  const signedIn = s.session === "signed_in";
  const r = await dialog(t("device.title", { store: s.name }), [
    h("p", null, t("device.text", { n: String(dev.count) }), " ", tip(t("device.tip"))),
    signedIn ? null : h("p", { class: "text-s text-muted" }, t("device.signInToMove")),
  ], [
    { label: t("device.delete"), value: "delete", kind: "quiet", action: "device-delete" },
    ...(signedIn ? [{ label: t("device.move"), value: "move", kind: "primary", action: "device-move" }] : []),
  ], { cls: "dialog-wide" });
  try {
    if (r === "move") {
      const n = await api.deviceTransfer(s.id);
      toast(t("device.moved", { n: String(n) }), "ok");
      done?.();
    }
    else if (r === "delete") {
      const sure = await dialog(t("device.deleteTitle"), [h("p", null, t("device.deleteText"))], [{ label: t("device.delete"), value: "yes", kind: "danger", action: "device-delete-confirm" }], { tone: "danger", focusCancel: true });
      if (sure !== "yes")
        return;
      await api.deviceDelete(s.id);
      toast(t("device.deleted"), "ok");
      done?.();
    }
  }
  catch (e) {
    fail(e);
  }
}

/** Fingerprint (the visual): a symmetric 5 × 5 pattern from the Server ID plus its short form. */
export function fingerprint(id) {
  const hex = String(id).replace(/^sha256:/, "").replace(/[^0-9a-f]/g, "").padEnd(32, "0");
  const bits = [];
  for (const ch of hex.slice(0, 16))
    for (let b = 3; b >= 0; b--)
      bits.push((parseInt(ch, 16) >> b) & 1);
  const hue = (parseInt(hex.slice(16, 20), 16) % 360);
  const svg = svgEl("svg", { viewBox: "0 0 5 5", "aria-hidden": "true", focusable: "false" });
  svg.appendChild(svgEl("rect", { x: 0, y: 0, width: 5, height: 5, fill: `hsl(${hue} 30% 92%)` }));
  for (let y = 0; y < 5; y++)
    for (let x = 0; x < 3; x++)
      if (bits[y * 3 + x])
        for (const xx of x === 2 ? [2] : [x, 4 - x])
          svg.appendChild(svgEl("rect", { x: xx, y, width: 1, height: 1, fill: `hsl(${hue} 55% 38%)` }));
  const groups = hex.match(/.{4}/g) ?? [];
  return h("span", { class: "fprint", title: t("id.full", { id }) }, svg, h("span", null, `${groups[0] ?? ""} ${groups[1] ?? ""}`));
}

/** Text of “Design not shown” by reason. */
function lookStateText(look) {
  if (!look)
    return null;
  if (look.reason === "rejected")
    return t("look.notShown");
  if (look.reason === "locked")
    return t("look.offLocked");
  if (look.reason === "policy")
    return t("look.policy");
  if (look.reason === "unverified")
    return t("look.unverified");
  return null;
}

/**
 * @param {{ server: any, name: string, back?: Node | null, search?: Node | null,
 *   toggle?: Node | null, trust?: Node | null, source: any, reload: () => unknown,
 *   look: any, onDesign: (on: boolean) => unknown, onPause: (on: boolean) => unknown,
 *   allItems?: (() => unknown) | null }} o
 */
export function framebar(o) {
  const s = o.server;
  const pause = h("button", { class: "btn btn-quiet btn-sm btn-icon motion-toggle", attrs: { "aria-pressed": "false", hidden: true, "data-action": "motion-pause" } }, svgIcon("motion-pause"));
  const paintPause = (running, paused) => {
    pause.hidden = !running && !paused;
    pause.setAttribute("aria-pressed", String(!!paused));
    pause.replaceChildren(svgIcon(paused ? "motion-play" : "motion-pause"));
    const label = paused ? t("look.resumeMotion") : t("look.pauseMotion");
    pause.title = label;
    pause.setAttribute("aria-label", label);
  };
  let paused = !!o.look?.paused;
  pause.addEventListener("click", () => {
    paused = !paused;
    paintPause(true, paused);
    o.onPause(paused);
  });
  let trust = o.trust ?? null;
  if (!trust && s) {
    if (s.badge === "unconfirmed" && !s.alarm)
      trust = trustMark(t("store.unverifiedTip", { host: s.host, id: shortId(s.id) }), "warn", () => confirmId(s, o.reload));
    else
      trust = trustMark(t("store.verifiedTip", { host: s.host, id: shortId(s.id) }));
  }
  const more = h("button", { class: "btn btn-quiet btn-sm btn-icon", title: t("look.storeMenu"), ariaLabel: t("look.storeMenu"), attrs: { "aria-haspopup": "menu", "aria-expanded": "false", "data-action": "store-menu" } }, svgIcon("more"));
  more.addEventListener("click", () => {
    if (justClosedBy(more))
      return;
    const look = o.look;
    const items = [];
    if (look && look.state !== "default") {
      items.push({ label: t("look.useDesign"), checked: look.store_design !== false, disabled: look.user_can_change === false, onSelect: () => o.onDesign(look.store_design === false) });
      const why = lookStateText(look);
      if (why)
        items.push({ label: t("look.why"), icon: "info", onSelect: () => dialog(t("look.whyTitle"), [h("p", null, why), look.code ? details(look.code) : null].filter(Boolean), []) });
      items.push("separator");
    }
    if (s && s.badge === "unconfirmed" && !s.alarm)
      items.push({ label: t("look.verify"), icon: "shield", onSelect: () => confirmId(s, o.reload) });
    if (s) {
      if (o.allItems)
        items.push({ label: t("frame.allItems"), icon: "store", onSelect: o.allItems });
      if (s.session === "signed_in" || s.session === "offline")
        items.push({ label: t("buy.purchases"), icon: "library", onSelect: () => go({ page: "purchases", id: s.id }) });
      if (s.has_redeem)
        items.push({ label: t("redeem.menu"), icon: "ticket", onSelect: () => redeemDialog(s) });
      items.push({ label: t("ntf.storeMenu"), icon: "bell", onSelect: () => storeNotifyDialog(s) });
      items.push({ label: t("legal.title"), icon: "info", onSelect: () => go({ page: "legal", id: s.id }) });
    }
    items.push({ label: t("nav.servers"), icon: "servers", onSelect: () => go({ page: "servers" }) });
    openMenu({ items, label: t("look.storeMenu"), anchor: more });
  });
  const bar = h("header", { class: "framebar", attrs: { "data-frame": "bar" } },
    o.back ?? null,
    h("div", { class: "framebar-id" },
      h("span", { class: "framebar-name", title: o.name }, o.name),
      s ? fingerprint(s.id) : null),
    h("div", { class: "framebar-tools" },
      o.search ?? null,
      o.toggle ?? null,
      pause,
      trust,
      o.source ? sourceHint(s?.id ?? "", o.source, o.reload) : null,
      o.allItems ? h("button", { class: "btn btn-quiet btn-sm", onClick: o.allItems, attrs: { "data-action": "all-items" } }, t("frame.allItems")) : null,
      accountChip(s, o.reload),
      more));
  return { el: bar, paintPause };
}

/** Saves “Use this store's design” and reloads. */
export async function setDesign(id, on, reload) {
  await api.setStoreLook(id, on, null).catch(fail);
  await reload();
}

/** Legal line at the end of a store page (client, opaque). */
export function legalLine(s) {
  if (!s)
    return null;
  const links = [];
  if (s.terms_url)
    links.push(h("button", { class: "link-btn", onClick: () => confirmExternal(s.terms_url) }, t("look.terms")));
  if (s.privacy_url)
    links.push(h("button", { class: "link-btn", onClick: () => confirmExternal(s.privacy_url) }, t("look.privacy")));
  links.push(h("button", { class: "link-btn", onClick: () => go({ page: "legal", id: s.id }) }, t("legal.title")));
  return h("footer", { class: "stage-legal", attrs: { "data-frame": "legal" } },
    h("span", null, t("look.offeredBy", { name: s.publisher || s.name })), ...links);
}

/** Store menu → Notifications…: what news of this store may do (C6). */
async function storeNotifyDialog(s) {
  const n = await api.storeNotify(s.id).catch(() => null);
  if (!n)
    return;
  const radios = [["off", "ntf.news.off"], ["list", "ntf.news.list"], ["os", "ntf.news.os"]].map(([v, k]) =>
    h("label", { class: "check channel-option" }, h("input", { type: "radio", name: "store-news", value: v, checked: n.news === v }),
      h("span", { class: "check-box check-radio", attrs: { "aria-hidden": "true" } }), h("span", { class: "check-label" }, t(k))));
  const offers = h("input", { type: "checkbox", checked: !!n.offers });
  const r = await dialog(t("ntf.storeTitle", { store: s.name }), [
    h("fieldset", { class: "channel-list" }, h("legend", { class: "sr-only" }, t("ntf.class.news")), ...radios),
    h("label", { class: "check" }, offers, h("span", { class: "check-box", attrs: { "aria-hidden": "true" } }, svgIcon("check")), h("span", { class: "check-label" }, t("ntf.offers"), " ", tip(t("ntf.offersTip")))),
  ], [{ label: t("ntf.saveStore"), value: "save", kind: "primary" }]);
  if (r !== "save")
    return;
  const news = radios.map((l) => l.querySelector("input")).find((i) => i?.checked)?.value ?? n.news;
  await api.setStoreNotify(s.id, { ...n, news, offers: offers.checked }).catch(fail);
}

/**
 * Frame bar for a store's sub-pages (provider and legal, purchases, news, post):
 * the same bar as on the store page, with Back in the same place. Put in at once
 * (name filled in when the server list arrives), so the layout does not jump.
 * @param {string} id
 * @param {() => unknown} reload
 */
export function subpageBar(id, reload) {
  const back = iconButton("back", t("common.back"), () => (canGoBack() ? goBack() : go({ page: "store", id })), "btn btn-quiet back", true);
  const slot = h("div", { class: "framebar-slot" },
    framebar({ server: null, name: "", back, source: null, reload, look: null, onDesign: () => undefined, onPause: () => undefined }).el);
  api.servers().then((all) => {
    const s = all.find((x) => x.id === id) ?? null;
    if (!s || !slot.isConnected)
      return;
    slot.replaceChildren(framebar({ server: s, name: serverLabel(s), back, source: null, reload, look: null, onDesign: () => undefined, onPause: () => undefined }).el);
  }, () => undefined);
  return slot;
}
