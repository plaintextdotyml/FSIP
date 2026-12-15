// Provider and legal (spec 4.2), buying with the country profile's wording (A8),
// withdrawal in two steps and cancelling a subscription with a receipt (2027-01-I).
// Mandatory button texts come from the core (the profile's language); everything
// else is an English string from i18n.
import { api } from "../api.js";
import { subpageBar } from "../frame.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { clock, date, money } from "../shared/format.js";
import { t, tOr } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { tip } from "../shared/tip.js";
import { confirmExternal, copyText, dialog, fail, toast } from "../ui.js";
import { badge, errorState, iconButton, spinner } from "../widgets.js";

/** Label of a mandatory button: the profile's wording (with its language) or the UI text. */
function clearRoot(root) {
  clear(root);
  return root;
}

function labelText(l, fallbackKey) {
  return l.text ?? t(fallbackKey);
}

function labelNode(l, fallbackKey) {
  return h("span", { lang: l.lang ?? null }, labelText(l, fallbackKey));
}

function when(v) {
  return v ? `${date(v)} ${clock(v)}` : "";
}

/// Checkout: the summary, the facts the law wants right above the button, each consent
/// as its own empty box, the button with the profile's wording.
export async function buyFlow(id, offer, name, reload) {
  let co;
  try {
    co = await api.startOrder(id, offer);
  }
  catch (e) {
    fail(e);
    return;
  }
  const rows = co.lines.map((l) => [l.quantity > 1 ? `${l.name} × ${l.quantity}` : l.name, money(l.line_total, co.currency)]);
  if (co.net) {
    rows.push([t("buy.subtotal"), money(co.total_net, co.currency)]);
    for (const x of co.tax_lines)
      rows.push([t("buy.taxLine", { name: x.name, where: x.jurisdiction }), money(x.amount, co.currency)]);
  }
  const sum = h("dl", { class: "kv buy-sum" },
    ...rows.flatMap(([k, v]) => [h("dt", null, k), h("dd", null, v)]),
    h("dt", { class: "buy-total" }, t("buy.total")), h("dd", { class: "buy-total" }, money(co.total_gross, co.currency)));
  const seller = h("p", { class: "text-muted text-s" }, t("buy.seller", { name: [co.seller.name, co.seller.address].filter(Boolean).join(", ") }));
  const boxes = co.consents.map((c) => {
    const input = h("input", { type: "checkbox", attrs: { "data-required": c.required ? "1" : null, "data-consent": c.id } });
    return h("label", { class: `check consent${c.kind ? " consent-" + c.kind : ""}` }, input,
      h("span", { class: "check-box", attrs: { "aria-hidden": "true" } }, svgIcon("check")), h("span", { class: "check-label" }, c.text));
  });
  const blocked = co.gate.blocked ? h("p", { class: "note note-warn" }, svgIcon("warning"), h("span", null, tOr(`prod.block.${co.gate.blocked}`, t("prod.block.profile_rule")))) : null;
  const undeclared = co.gate.notes.includes("not_declared")
    ? h("p", { class: "text-muted text-s buy-hint" }, t("buy.notDeclared"), tip(t("buy.notDeclaredTip")))
    : null;
  const stale = co.gate.notes.includes("stale_profile") ? h("p", { class: "text-muted text-s" }, t("buy.staleProfile")) : null;
  const differs = co.tax_country_differs ? h("p", { class: "text-muted text-s" }, t("buy.taxCountry", { country: co.tax_country_differs })) : null;
  const facts = co.pre_contract.length ? h("div", { class: "buy-facts" }, ...co.pre_contract.map((x) => h("p", { class: "text-s" }, x))) : null;
  const confirm = labelText(co.confirm, `buy.label.${co.confirm.key}`);
  const option = co.payment_options[0]?.id ?? "free";
  const choice = await dialog(name, [sum, seller, differs, undeclared, stale, ...boxes, blocked, facts].filter(Boolean),
    blocked ? [] : [{ label: confirm, value: "confirm", kind: "primary", action: "buy-confirm" }], {
      onOpen: () => {
        const btn = document.querySelector("[data-action=buy-confirm]");
        if (!btn)
          return;
        if (co.confirm.lang)
          btn.setAttribute("lang", co.confirm.lang);
        const required = boxes.map((b) => b.querySelector("input")).filter((i) => i?.dataset.required);
        const sync = () => { btn.disabled = required.some((i) => !i.checked); };
        required.forEach((i) => i.addEventListener("change", sync));
        sync();
      },
    });
  if (choice !== "confirm")
    return;
  const consents = boxes.map((b) => b.querySelector("input")).filter((i) => i?.checked).map((i) => i.dataset.consent);
  try {
    const r = await api.confirmOrder(id, co.order_id, option, consents);
    if (r.action === "hosted_url")
      toast(t("buy.paying", { host: r.host ?? "" }), "info", t("buy.payingHint"));
    else
      toast(t("buy.done", { name }), "ok");
    reload?.();
  }
  catch (e) {
    fail(e);
  }
}

function receiptDialog(title, r) {
  const facts = h("dl", { class: "kv" },
    h("dt", null, t("buy.received")), h("dd", null, when(r.received_at)),
    r.effective_at ? h("dt", null, t("buy.effective")) : null, r.effective_at ? h("dd", null, date(r.effective_at)) : null);
  return dialog(title, [facts, h("details", { class: "advanced receipt-text" }, h("summary", null, t("buy.fullText")), h("p", { class: "text-s" }, r.text))],
    [{ label: t("buy.copy"), value: "copy" }], { cancelLabel: t("common.close") }).then((v) => {
    if (v === "copy")
      copyText(`${r.text}\n${r.received_at}`);
  });
}

/// Withdrawal: first button, then a second step with the profile's confirm text. No
/// reason is asked. The receipt with the server's timestamp is kept on this device.
async function withdrawFlow(id, o, refresh) {
  const ok = await dialog(labelText(o.withdrawal.label, "buy.withdraw"), [
    h("dl", { class: "kv" },
      h("dt", null, t("buy.contract")), h("dd", null, o.name),
      h("dt", null, t("buy.ordered")), h("dd", null, o.created_at ? date(o.created_at) : "")),
  ], [{ label: labelText(o.withdrawal.confirm_label, "buy.withdrawConfirm"), value: "yes", kind: "primary", action: "withdraw-confirm" }]);
  if (!ok)
    return;
  try {
    const r = await api.withdraw(id, o.order_id);
    await receiptDialog(t("buy.withdrawReceived"), r);
  }
  catch (e) {
    fail(e);
  }
  refresh();
}

/// Cancelling: the button, one confirmation page (no offers to stay), the receipt.
async function cancelFlow(id, s, refresh) {
  const ok = await dialog(labelText(s.cancel_label, "buy.cancel"), [
    h("dl", { class: "kv" },
      h("dt", null, t("buy.contract")), h("dd", null, s.name),
      h("dt", null, t("buy.cancelKind")), h("dd", null, t("buy.cancelOrdinary")),
      h("dt", null, t("buy.effective")), h("dd", null, s.period_end ? date(s.period_end) : "")),
  ], [{ label: labelText(s.cancel_confirm_label, "buy.cancelConfirm"), value: "yes", kind: "primary", action: "cancel-confirm" }]);
  if (!ok)
    return;
  try {
    const r = await api.cancelSubscription(id, s.id);
    await receiptDialog(t("buy.cancelReceived"), r);
  }
  catch (e) {
    fail(e);
  }
  refresh();
}

function pageHead(title) {
  return h("header", { class: "page-head" }, h("div", { class: "page-title" }, h("h1", null, title)));
}



/// Purchases of one store: subscriptions (cancel) and orders (withdraw).
export function purchasesPage(root, id) {
  const body = h("div", { class: "purchases" }, spinner());
  root.classList.add("page-frame", "page-sub");
  root.append(subpageBar(id, () => purchasesPage(clearRoot(root), id)), pageHead(t("buy.purchases")), body);
  const load = () => Promise.all([api.subscriptions(id), api.orders(id)]).then(([subs, orders]) => {
    clear(body);
    const subRows = subs.map((s) => {
      const status = s.status === "active"
        ? (s.next_charge ? t("buy.renews", { date: date(s.next_charge[2]), price: money(s.next_charge[0], s.next_charge[1]) }) : "")
        : s.effective_at ? t("buy.ends", { date: date(s.effective_at) }) : t(`buy.status.${s.status === "ended" ? "ended" : "canceled"}`);
      const btn = s.cancel_in_client
        ? h("button", { class: "btn btn-sm", attrs: { "data-action": "cancel-subscription" }, onClick: () => cancelFlow(id, s, load) }, labelNode(s.cancel_label, "buy.cancel"))
        : s.cancel_url ? h("button", { class: "link-btn", onClick: () => confirmExternal(s.cancel_url) }, labelNode(s.cancel_label, "buy.cancel")) : null;
      return h("div", { class: "item-row purchase-row" },
        h("div", { class: "purchase-main" }, h("span", { class: "row-title" }, s.name), h("span", { class: "text-muted text-s" }, status)),
        btn);
    });
    const orderRows = orders.map((o) => {
      const w = o.withdrawal;
      const right = w.received_at
        ? h("span", { class: "text-muted text-s" }, t("buy.withdrawnAt", { when: when(w.received_at) }))
        : w.available ? h("button", { class: "btn btn-sm btn-quiet", attrs: { "data-action": "withdraw" }, onClick: () => withdrawFlow(id, o, load) }, labelNode(w.label, "buy.withdraw")) : null;
      return h("div", { class: "item-row purchase-row" },
        h("div", { class: "purchase-main" },
          h("span", { class: "row-title" }, o.name),
          h("span", { class: "text-muted text-s" }, [o.created_at ? date(o.created_at) : "", money(o.total, o.currency)].filter(Boolean).join(", "))),
        w.available && w.until && !w.received_at ? h("span", { class: "text-muted text-s purchase-until" }, t("buy.withdrawUntil", { date: date(w.until) })) : null,
        right);
    });
    body.append(
      h("section", { class: "section" }, h("h2", { class: "section-title" }, t("buy.subscriptions")),
        subRows.length ? h("div", { class: "rows" }, ...subRows) : h("p", { class: "text-muted" }, t("buy.noSubscriptions"))),
      h("section", { class: "section" }, h("h2", { class: "section-title" }, t("buy.orders")),
        orderRows.length ? h("div", { class: "rows" }, ...orderRows) : h("p", { class: "text-muted" }, t("buy.noOrders"))),
      h("div", { class: "form-actions" }, iconButton("downloads", t("buy.exportReceipts"), () => api.exportReceipts().then((p) => toast(t("buy.exported"), "ok", p), fail), "btn btn-quiet btn-sm")));
  }, (e) => {
    clear(body);
    body.appendChild(errorState(e, load, t("buy.loadFailed")));
  });
  load();
}

/// Provider and legal: everything the store states, links opened after showing the host,
/// and the country rules that apply (with “Not legal advice”).
export function legalPage(root, id) {
  const body = h("div", { class: "legal-page" }, spinner());
  root.classList.add("page-frame", "page-sub");
  root.append(subpageBar(id, () => legalPage(clearRoot(root), id)), pageHead(t("legal.title")), body);
  const load = () => api.storeLegal(id).then((v) => {
    clear(body);
    const rows = v.rows.map((r) => {
      const label = r.label ? h("span", { lang: r.label.lang }, r.label.text) : tOr(`legal.row.${r.key}`, r.key.startsWith("tax_id.") ? t("legal.row.tax_id") : r.key);
      const value = r.key === "dispute" && (r.value === "yes" || r.value === "no") ? t(`common.${r.value}`) : r.value;
      return [h("dt", null, label), h("dd", null, value)];
    });
    if (v.data_locations.length)
      rows.push([h("dt", null, t("legal.row.data_locations")), h("dd", null, v.data_locations.join(", "))]);
    const links = v.links.map((l) => h("button", { class: "link-btn", lang: l.label?.lang ?? null, onClick: () => confirmExternal(l.url) },
      l.label?.text ?? tOr(`legal.link.${l.kind}`, l.kind), svgIcon("external")));
    const p = v.profile;
    const profile = p ? h("section", { class: "section" },
      h("h2", { class: "section-title" }, t("legal.rules"), " ", tip(t("legal.rulesTip"))),
      h("dl", { class: "kv" },
        h("dt", null, t("legal.profile")), h("dd", null, `${p.name} (${p.code})`, " ", p.stale ? badge(t("legal.stale"), "warn") : null, p.status === "draft" ? badge(t("legal.draft"), "muted") : null),
        h("dt", null, t("legal.asOf")), h("dd", null, date(p.as_of)),
        h("dt", null, t("legal.applied")), h("dd", null, p.active ? t(`legal.by.${p.activation}`) : t("legal.notApplied"))),
      h("p", { class: "text-muted text-s" }, t("legal.notAdvice"))) : null;
    body.append(...[
      h("section", { class: "section" }, h("h2", { class: "section-title" }, v.store_name),
        v.operator_missing ? h("p", { class: "text-muted" }, t("legal.noOperator")) : null,
        rows.length ? h("dl", { class: "kv" }, ...rows.flat()) : null),
      links.length ? h("section", { class: "section" }, h("h2", { class: "section-title" }, t("legal.links")), h("div", { class: "legal-links" }, ...links)) : null,
      v.export_notice ? h("section", { class: "section" }, h("h2", { class: "section-title" }, t("legal.export")), h("p", { class: "text-s" }, v.export_notice)) : null,
      profile,
      v.profiles_error ? h("p", { class: "note note-warn" }, svgIcon("warning"), h("span", null, t("legal.profilesError"))) : null].filter(Boolean));
  }, (e) => {
    clear(body);
    body.appendChild(errorState(e, load, t("legal.loadFailed")));
  });
  load();
}
