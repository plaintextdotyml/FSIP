// FSIP links and codes (change 2027-01-J). A link is only a request to open
// something: the core checks it without network and queues it (one open, three
// waiting). Nothing is contacted before “Continue”, nothing is added before
// “Add store”, nothing is redeemed before “Redeem”. A link never signs in, buys,
// installs or starts anything. Codes stay in this dialog only.
import { api } from "./api.js";
import { explain } from "./errors.js";
import { h, svgIcon } from "./shared/dom.js";
import { t } from "./shared/i18n/index.js";
import { go } from "./shared/nav.js";
import { tip } from "./shared/tip.js";
import { dialog, toast } from "./ui.js";
import { identity, serverLabel } from "./widgets.js";

let running = false;

/** Error line inside a dialog: symbol and what happened (no banner). */
function errorLine(e) {
  const x = explain(e);
  const line = h("p", { class: "dlg-error", role: "alert" }, svgIcon("warning"), h("span", null, x.title));
  if (x.code === "redeem" && e?.params?.retry_after) {
    // Counts down until the server accepts the next attempt.
    let left = Number(e.params.retry_after);
    const timer = setInterval(() => {
      left -= 1;
      if (left <= 0 || !document.contains(line)) {
        clearInterval(timer);
        if (left <= 0)
          line.querySelector("span").textContent = t("redeem.tryNow");
        return;
      }
      line.querySelector("span").textContent = explain({ ...e, params: { ...e.params, retry_after: String(left) } }).title;
    }, 1000);
  }
  return line;
}

/** Opens what is waiting, one dialog at a time. Safe to call often. */
export async function showLinks() {
  if (running)
    return;
  running = true;
  try {
    let plan = await api.linkCurrent();
    while (plan) {
      await handle(plan).catch((e) => problem(e));
      plan = await api.linkClose(plan.id);
    }
  }
  finally {
    running = false;
  }
}

async function problem(e) {
  await dialog(t("link.notOpened"), [errorLine(e)], [], { cancelLabel: t("common.close") });
}

function intent(plan) {
  if (plan.action === "unlock")
    return t("link.wantsUnlock");
  if (plan.action === "item")
    return t("link.wantsItem");
  return t("link.wantsStore");
}

async function handle(plan) {
  let server = null;
  if (plan.known) {
    // Known store: the core still checks `sid`; nothing new is contacted.
    server = await api.linkAdd(plan.id);
  }
  else {
    const first = await dialog(t("link.title"), [
      h("p", { class: "link-host mono" }, plan.host),
      h("p", { class: "link-intent" }, intent(plan), " ", tip(t("link.trustTip"))),
      plan.waiting ? h("p", { class: "text-s text-muted" }, t("link.waiting", { n: plan.waiting })) : null,
    ], [{ label: t("link.continue"), value: "go", kind: "primary", action: "link-continue" }], { focusCancel: true, cls: "dialog-link" });
    if (first !== "go")
      return;
    const preview = await api.linkPreview(plan.id);
    const name = serverLabel(preview);
    const add = await dialog(t("link.addTitle", { name }), [
      identity(preview),
      plan.sid ? h("p", { class: "text-s text-muted link-sid" }, t("link.sidMatches")) : null,
    ], [{ label: t("servers.add"), value: "add", kind: "primary", action: "link-add" }], { cls: "dialog-link" });
    if (add !== "add")
      return;
    server = await api.linkAdd(plan.id);
    document.dispatchEvent(new Event("fsip-servers"));
  }
  if (plan.action === "item" && plan.item) {
    go({ page: "product", id: server.id, item: plan.item });
    return;
  }
  if (plan.action === "unlock" && plan.secret === "space") {
    go({ page: "store", id: server.id });
    await spaceDialog(plan, server);
    return;
  }
  if (plan.action === "unlock") {
    go({ page: "store", id: server.id });
    await redeemDialog(server, plan.code ?? "", true);
    return;
  }
  go({ page: "store", id: server.id });
}

/**
 * Link to a hidden area (spaces@1, link tier): the core opens the link file of the
 * store with the secret from the link, asks for the passphrase only when the area
 * needs one, and keeps the keys on this device. Nothing is sent to the store.
 */
async function spaceDialog(plan, server) {
  let passphrase = "";
  let needPass = false;
  let error = null;
  for (;;) {
    const passIn = h("input", { class: "input", type: "password", name: "passphrase", value: passphrase, autocomplete: "off", attrs: { "aria-label": t("space.passphrase") } });
    const show = h("button", { class: "btn btn-quiet btn-sm", type: "button", onClick: () => {
      passIn.type = passIn.type === "password" ? "text" : "password";
      show.textContent = passIn.type === "password" ? t("redeem.show") : t("redeem.hide");
    } }, t("redeem.show"));
    const body = [
      h("p", null, t("space.text"), " ", tip(t("space.tip"))),
      needPass ? h("label", { class: "field" }, h("span", { class: "field-label" }, t("space.passphrase")), h("span", { class: "input-row" }, passIn, show)) : null,
      error ? errorLine(error) : null,
    ];
    const r = await dialog(t("space.title", { store: serverLabel(server) }), body, [{ label: t("space.unlock"), value: "ok", kind: "primary", action: "space-unlock" }], {
      cls: "dialog-redeem",
      onOpen: () => (needPass ? passIn.focus() : null),
    });
    if (r !== "ok")
      return null;
    passphrase = passIn.value;
    try {
      const res = await api.linkUnlockSpace(plan.id, needPass ? passphrase : null);
      passphrase = "";
      toast(t("space.unlocked", { name: res.title }), "ok", t("space.unlockedHint"));
      if (res.open_item)
        go({ page: "product", id: server.id, item: res.open_item });
      else
        go({ page: "store", id: server.id });
      return res;
    }
    catch (e) {
      error = e;
      if (e?.params?.reason === "passphrase_required") {
        // First time: just ask; no error line before anything was typed.
        error = needPass ? e : null;
        needPass = true;
      }
      else if (e?.params?.reason === "link_invalid" && needPass) {
        error = { ...e, params: { ...e.params, reason: "passphrase_invalid_space" } };
      }
    }
  }
}

/**
 * “Redeem code…” (store menu, account popover) and the unlock step of a link.
 * A pasted `fsip:` link is handled like a clicked one.
 */
export async function redeemDialog(server, prefill = "", fromLink = false) {
  let code = prefill;
  let passphrase = "";
  let needPass = false;
  let error = null;
  // device@1: a code can also count only on this device (no account needed).
  const device = await api.deviceView(server.id).catch(() => ({ supported: false }));
  let target = null;
  for (;;) {
    const signedIn = server.session === "signed_in" || server.session === "offline";
    if (target === null)
      target = signedIn || !device.supported ? "account" : "device";
    const codeIn = h("input", { class: "input mono", name: "code", value: code, autocomplete: "off", spellcheck: false, attrs: { "aria-label": t("redeem.code") } });
    const passIn = h("input", { class: "input", type: "password", name: "passphrase", value: passphrase, autocomplete: "off", attrs: { "aria-label": t("redeem.passphrase") } });
    const show = h("button", { class: "btn btn-quiet btn-sm", type: "button", onClick: () => {
      passIn.type = passIn.type === "password" ? "text" : "password";
      show.textContent = passIn.type === "password" ? t("redeem.show") : t("redeem.hide");
    } }, t("redeem.show"));
    const radio = (v, label, hint) => {
      const r = h("input", { type: "radio", name: "redeem-to", value: v, checked: target === v });
      r.addEventListener("change", () => { target = v; });
      return h("label", { class: "check" }, r, h("span", { class: "check-box check-radio", attrs: { "aria-hidden": "true" } }), h("span", null, label), " ", tip(hint));
    };
    const where = device.supported
      ? h("fieldset", { class: "field plain-set redeem-where" }, h("legend", { class: "field-label" }, t("redeem.where")),
        radio("account", signedIn ? t("redeem.toAccount", { name: server.display_name || t("chip.signedIn") }) : t("redeem.toAccountSignIn"), t("redeem.accountTip", { host: server.auth_host ?? server.host })),
        radio("device", t("redeem.toDevice"), t("redeem.deviceTip")))
      : signedIn
        ? h("p", { class: "text-s text-muted redeem-to" }, t("redeem.toAccount", { name: server.display_name || t("chip.signedIn") }), " ", tip(t("redeem.accountTip", { host: server.auth_host ?? server.host })))
        : h("p", { class: "text-s text-muted redeem-to" }, t("redeem.signInFirst"), " ", tip(t("redeem.accountTip", { host: server.auth_host ?? server.host })));
    const body = [
      h("label", { class: "field" }, h("span", { class: "field-label" }, fromLink ? t("redeem.code") : t("redeem.codeOrLink")), codeIn),
      needPass ? h("label", { class: "field" }, h("span", { class: "field-label" }, t("redeem.passphrase")), h("span", { class: "input-row" }, passIn, show)) : null,
      where,
      error ? errorLine(error) : null,
    ];
    const title = fromLink ? t("redeem.unlockTitle", { store: serverLabel(server) }) : t("redeem.title", { store: serverLabel(server) });
    const r = await dialog(title, body, [{ label: signedIn || device.supported ? t("redeem.redeem") : t("redeem.signInAndRedeem"), value: "ok", kind: "primary", action: "redeem" }], {
      cls: "dialog-redeem",
      onOpen: () => (code ? (needPass ? passIn : codeIn) : codeIn).focus(),
    });
    if (r !== "ok")
      return null;
    code = codeIn.value.trim();
    passphrase = passIn.value;
    if (/^fsip:/i.test(code)) {
      // A pasted link is treated like a clicked one.
      try {
        await api.linkPush(code);
      }
      catch (e) {
        error = e;
        continue;
      }
      await showLinks();
      return null;
    }
    if (target === "device") {
      try {
        const items = await api.deviceRedeem(server.id, code, needPass ? passphrase : null);
        code = "";
        passphrase = "";
        toast(items.length ? t("redeem.onDevice") : t("redeem.nothingNew"), items.length ? "ok" : "info", items.length ? t("redeem.onDeviceHint") : "");
        document.dispatchEvent(new Event("fsip-servers"));
        if (items.length === 1)
          go({ page: "product", id: server.id, item: items[0] });
        return { unlocked: items.map((i) => ({ item: i, name: i })) };
      }
      catch (e) {
        error = e;
        if (e?.params?.reason === "passphrase_required" || e?.params?.reason === "passphrase_invalid")
          needPass = true;
        continue;
      }
    }
    try {
      if (!signedIn) {
        await api.login(server.id, false);
        server = (await api.servers()).find((x) => x.id === server.id) ?? server;
        document.dispatchEvent(new Event("fsip-servers"));
      }
      const res = await api.redeem(server.id, code, needPass ? passphrase : null);
      code = "";
      passphrase = "";
      if (!res.unlocked.length) {
        toast(t("redeem.nothingNew"), "info");
        return res;
      }
      toast(t("redeem.unlocked", { name: res.unlocked.map((u) => u.name).join(", ") }), "ok");
      if (res.unlocked.length === 1)
        go({ page: "product", id: server.id, item: res.unlocked[0].item });
      return res;
    }
    catch (e) {
      error = e;
      if (e?.params?.reason === "passphrase_required" || e?.params?.reason === "passphrase_invalid")
        needPass = true;
    }
  }
}
