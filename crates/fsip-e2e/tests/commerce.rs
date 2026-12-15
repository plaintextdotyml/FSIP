//! End to end with country profiles (change 2027-01-I): client core → fsip-serverd with
//! `commerce` and a fake payment page. Purchase with button text from the profile, withdrawal in two
//! steps with acknowledgment of receipt, cancel a subscription, net prices with a tax line and
//! California license notice, "offered, not enforced", market rules.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;
#[path = "common/issuer.rs"]
mod issuer;

use std::sync::Arc;

use common::*;

use fsip_client_core::ClientError;
use fsip_client_core::clock::CoreClock;
use fsip_client_core::net::http::HttpTransport;
use fsip_client_core::testkit::test_core_with;
use fsip_protocol::ServerId;
use serde_json::json;

const TOOL: &str = "de.e2e.tool";
const CUSTOMER: &str = "customer-1";

fn offer(
    id: &str,
    amount: &str,
    currency: &str,
    price_type: &str,
    tax: &str,
    sub: bool,
) -> serde_json::Value {
    let mut o = json!({"offer": {"id": id, "item": TOOL, "name": {"en": format!("Offer {id}")},
        "price": {"amount": amount, "currency": currency, "price_type": price_type},
        "seller": {"name": "E2E GmbH", "address": "Weg 1, 12345 Stadt, DE", "email": "info@e2e.example", "role": "merchant"},
        "legal": [], "consumer": true},
        "tax_rate": tax, "grants": ["download"], "item_kind": "app"});
    if sub {
        o["offer"]["subscription"] = json!({"period": "P1M", "renewal": "auto"});
    }
    o
}

async fn pay(url: &str) {
    let c = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let r = c.post(format!("{url}/pay")).send().await.unwrap();
    assert!(
        r.status().is_success() || r.status().is_redirection(),
        "{}",
        r.status()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn buy_withdraw_cancel_with_country_profiles() {
    let tmp = tempfile::tempdir().unwrap();
    let (store_l, base) = listener().await;
    let (as_l, issuer) = listener().await;
    let mut dynsec = dynamic(&issuer);
    dynsec.profiles.insert("commerce".into(), 1);
    let p = new_project(tmp.path(), base.trim_start_matches("http://"), Some(dynsec));
    add_item(&p, TOOL, Some("purchase"));
    let mut item: serde_json::Value = serde_json::from_slice(
        &std::fs::read(p.item_path(&fsip_protocol::ItemId::new(TOOL))).unwrap(),
    )
    .unwrap();
    item["offers"] = json!(["tool-de", "plus", "tool-us"]);
    item["price_hint"] = json!({"amount": "9.99", "currency": "EUR", "price_type": "gross"});
    std::fs::write(
        p.item_path(&fsip_protocol::ItemId::new(TOOL)),
        serde_json::to_vec_pretty(&item).unwrap(),
    )
    .unwrap();
    // The store declares profile DE and names legal links.
    std::fs::write(
        p.legal_path(),
        serde_json::to_vec(&json!({"profiles": [{"code": "DE", "version": "2027-01-draft.1"}],
            "operator": {"name": "E2E GmbH", "address": "Weg 1, 12345 Stadt, DE", "email": "info@e2e.example"},
            "privacy_url": "https://e2e.example/privacy", "accessibility_statement_url": "https://e2e.example/a11y"}))
        .unwrap(),
    )
    .unwrap();
    // Japan: free items only.
    std::fs::write(
        p.markets_path(),
        serde_json::to_vec(&json!({"rules": [{"regions": ["JP"], "allow": {"price": "free"}}]}))
            .unwrap(),
    )
    .unwrap();
    let out = tmp.path().join("www");
    publish(&p, &out);
    let keys = export_keys(&p, tmp.path(), &[]);
    let mut us = offer("tool-us", "10.00", "USD", "net", "7.25", false);
    us["offer"]["item"] = json!("de.e2e.us");
    let seed = json!({"offers": [
        offer("tool-de", "9.99", "EUR", "gross", "19", false),
        offer("plus", "4.99", "EUR", "gross", "19", true),
        us]});
    let mut cfg = daemon_toml(tmp.path(), &base, &out, &issuer, &keys, Some(seed));
    cfg.profiles.commerce = true;
    let wh = tmp.path().join("wh");
    std::fs::write(&wh, "secret").unwrap();
    cfg.payments.kind = fsip_server::daemon::sections::PaymentKind::Fake;
    cfg.payments.webhook_secret_file = Some(wh);
    let srv = start(store_l, &base, &cfg).await;
    // Market rules loaded from the published manifest.
    assert!(srv.server.ctx.markets.get().block.is_some());
    let asrv = issuer::start(as_l, &issuer, &base, CUSTOMER);

    let policy =
        fsip_policy::Policy::from_json(br#"{"network": {"allow_http_private": true}}"#).unwrap();
    let transport = HttpTransport::new(Arc::new(policy.clone()), "fsip-e2e/0").unwrap();
    let (core, _runner) = test_core_with(
        &tmp.path().join("client"),
        transport,
        policy,
        CoreClock::System,
        Box::new(issuer::AutoLoginBrowser(asrv.clone())),
    )
    .unwrap();
    let set_country = |c: &str, region: Option<&str>, always: bool| {
        let mut u = core.ui_prefs().unwrap();
        u.country = Some(c.into());
        u.region = region.map(Into::into);
        u.apply_country_rules = always;
        core.set_ui_prefs(&u).unwrap();
    };
    let id: ServerId = core.add_server(&base).await.unwrap().id.parse().unwrap();
    core.sync(&id).await.unwrap();
    core.login(&id, false).await.unwrap();

    // ── Germany, profile declared by the store ────────────────────────────────
    set_country("DE", None, false);
    let pv = core.product(&id, TOOL).await.unwrap();
    let prof = pv.profile.clone().unwrap();
    assert!(prof.active && prof.declared_by_store, "{prof:?}");
    assert_eq!(
        pv.price.as_ref().unwrap().tax_note.as_ref().unwrap().text,
        "inkl. MwSt."
    );
    assert_eq!(pv.purchase_blocked, None);
    assert_eq!(pv.offers, ["tool-de", "plus", "tool-us"]);
    assert!(pv.legal_links.iter().any(|l| l.kind == "accessibility"));
    let legal = core.store_legal(&id).unwrap();
    assert!(legal.rows.iter().any(|r| r.key == "operator"));
    assert!(legal.profile.unwrap().active);

    let co = core.start_order(&id, "tool-de").await.unwrap();
    assert_eq!(
        co.confirm.text.as_deref(),
        Some("Zahlungspflichtig bestellen")
    );
    assert_eq!(co.gate.blocked, None);
    let waiver = co
        .consents
        .iter()
        .find(|c| c.kind.as_deref() == Some("digital_withdrawal_waiver"))
        .unwrap();
    let r = core
        .confirm_order(&id, &co.order_id, "psp", vec![waiver.id.clone()], None)
        .await
        .unwrap();
    assert_eq!(r.action, "hosted_url");
    pay(r.url.as_deref().unwrap()).await;

    // Take out a subscription (the right of withdrawal does not expire).
    let co = core.start_order(&id, "plus").await.unwrap();
    assert_eq!(
        co.confirm.text.as_deref(),
        Some("Kostenpflichtig abonnieren")
    );
    assert!(co.pre_contract.iter().any(|t| t.contains("P1M")));
    let ids: Vec<String> = co.consents.iter().map(|c| c.id.clone()).collect();
    let r = core
        .confirm_order(&id, &co.order_id, "psp", ids, None)
        .await
        .unwrap();
    pay(r.url.as_deref().unwrap()).await;

    // Orders: withdrawal only for the subscription (expired with consent for the purchase).
    let orders = core.orders(&id).await.unwrap();
    assert_eq!(orders.len(), 2);
    let sub = orders.iter().find(|o| o.order_id == co.order_id).unwrap();
    assert!(sub.withdrawal.available, "{sub:?}");
    assert_eq!(
        sub.withdrawal.label.text.as_deref(),
        Some("Vertrag widerrufen")
    );
    assert_eq!(
        sub.withdrawal.confirm_label.text.as_deref(),
        Some("Widerruf bestätigen")
    );
    let bought = orders.iter().find(|o| o.order_id != co.order_id).unwrap();
    assert!(!bought.withdrawal.available);

    // Cancel: button texts from the profile, confirmation with timestamps.
    let subs = core.subscriptions(&id).await.unwrap();
    assert_eq!(subs.len(), 1);
    assert_eq!(
        subs[0].cancel_label.text.as_deref(),
        Some("Verträge hier kündigen")
    );
    assert_eq!(
        subs[0].cancel_confirm_label.text.as_deref(),
        Some("jetzt kündigen")
    );
    assert!(subs[0].cancel_in_client);
    let rc = core.cancel_subscription(&id, &subs[0].id).await.unwrap();
    assert_eq!(rc.kind, "cancellation");
    assert!(rc.effective_at.unwrap() > rc.received_at);
    assert_eq!(core.subscriptions(&id).await.unwrap()[0].status, "canceled");

    // Withdrawal (second step): acknowledgment of receipt with timestamp, stored.
    let wr = core.withdraw(&id, &sub.order_id).await.unwrap();
    assert!(wr.received_at.ends_with('Z'));
    assert!(wr.text.contains(&sub.order_id));
    let again = core.orders(&id).await.unwrap();
    let sub2 = again.iter().find(|o| o.order_id == sub.order_id).unwrap();
    assert!(!sub2.withdrawal.available);
    assert_eq!(
        sub2.withdrawal.received_at.as_deref(),
        Some(wr.received_at.as_str())
    );
    assert_eq!(core.receipts().len(), 2);
    assert!(core.export_receipts().unwrap().contains("withdrawal"));

    // ── USA/California: profile not declared → display only, no mandatory flows ─
    set_country("US", Some("US-CA"), false);
    let co = core.start_order(&id, "tool-us").await.unwrap();
    assert!(co.net);
    assert_eq!(co.tax_lines[0].jurisdiction, "US-CA");
    assert_eq!(co.total_gross, "10.73");
    assert!(
        co.consents
            .iter()
            .any(|c| c.kind.as_deref() == Some("license_not_ownership"))
    );
    assert_eq!(co.confirm.text, None, "not declared: UI text");
    assert_eq!(co.gate.notes, ["not_declared"]);
    // "Always apply country rules": profile US active, button text from the profile.
    set_country("US", Some("US-CA"), true);
    let co = core.start_order(&id, "tool-us").await.unwrap();
    assert_eq!(co.confirm.text.as_deref(), Some("Place order and pay"));
    assert_eq!(co.gate.blocked, None);

    // ── Japan: market rule "free only" → the client hides, the server blocks ─
    set_country("JP", None, false);
    let pv = core.product(&id, TOOL).await.unwrap();
    assert_eq!(pv.not_in_country.as_deref(), Some("JP"));
    assert!(pv.offers.is_empty());
    let e = core.start_order(&id, "tool-de").await.unwrap_err();
    assert!(matches!(e, ClientError::Blocked(_)), "{e}");
    let view = core.store_view(&id, false).await.unwrap();
    assert!(
        !view
            .tabs
            .iter()
            .flat_map(|t| &t.blocks)
            .flat_map(|b| &b.items)
            .any(|c| c.item_id == TOOL)
    );
    drop(srv);
}
