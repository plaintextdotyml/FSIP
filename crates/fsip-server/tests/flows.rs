//! Flows beyond the conformance tests: a real price change, payment via the
//! fake payment page, webhook replay, keys with `release_at`, redeeming,
//! rate limiting, static delivery, chunk access grants.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use axum::http::{HeaderMap, HeaderValue};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use fsip_protocol::{Cnf, ItemId};
use fsip_server::commerce::payment::{FAKE_SIGNATURE_HEADER, sign_webhook};
use fsip_server::conformance::client::{Client, Device};
use fsip_server::store::Stores;
use fsip_trust::TrustedRoot;
use fsip_trust::verify::{EntitlementBinding, verify_keys_file};
use serde_json::{Value, json};

async fn order(c: &Client, dev: &Device, offer: &str) -> Value {
    let r = c
        .me_call(
            dev,
            "POST",
            "/orders",
            Some(json!({"lines": [{"offer": offer, "quantity": 1}]})),
            Some(&fsip_server::ids::random_id("k")),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 201, "{}", r.describe());
    r.json().unwrap()
}

async fn confirm(c: &Client, dev: &Device, o: &Value) -> fsip_server::conformance::client::Raw {
    let id = o["order_id"].as_str().unwrap();
    c.me_call(
        dev,
        "POST",
        &format!("/orders/{id}/confirm"),
        Some(json!({"payment_option": o["payment_options"][0]["id"],
                    "consents": ["withdrawal_waiver"], "summary_digest": o["summary_digest"],
                    "return_to": "http://127.0.0.1:4711/done"})),
        Some(&fsip_server::ids::random_id("k")),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn price_actually_changed_yields_409() {
    let h = common::start(Stores::in_memory()).await;
    let c = h.client();
    let dev = Device::random().unwrap();
    let o = order(&c, &dev, "game-std").await;
    let mut rec = h.stores.offers.get("game-std").unwrap().unwrap();
    rec.offer.price.amount = "24.99".into();
    h.stores.offers.put(rec).unwrap();
    let r = confirm(&c, &dev, &o).await;
    assert_eq!(r.status, 409);
    assert_eq!(r.fsip_code().as_deref(), Some("price_changed"));
}

#[tokio::test]
async fn missing_consent_yields_400() {
    let h = common::start(Stores::in_memory()).await;
    let c = h.client();
    let dev = Device::random().unwrap();
    let o = order(&c, &dev, "game-std").await;
    let id = o["order_id"].as_str().unwrap();
    let r = c
        .me_call(
            &dev,
            "POST",
            &format!("/orders/{id}/confirm"),
            Some(json!({"payment_option": "psp", "consents": [], "summary_digest": o["summary_digest"]})),
            Some("k-1"),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 400);
    assert_eq!(r.fsip_code().as_deref(), Some("invalid_request"));
}

#[tokio::test]
async fn payment_via_fake_page_unlocks_and_keys_are_verifiable() {
    let h = common::start(Stores::in_memory()).await;
    let c = h.client();
    let dev = Device::random().unwrap();
    // before: no keys
    let r = c
        .me_call(&dev, "GET", "/keys/de.indie.game", None, None)
        .await
        .unwrap();
    assert_eq!(r.status, 403);
    let o = order(&c, &dev, "game-std").await;
    let r = confirm(&c, &dev, &o).await;
    assert_eq!(r.status, 200, "{}", r.describe());
    let resp = r.json().unwrap();
    assert_eq!(resp["action"], "hosted_url");
    let url = resp["url"].as_str().unwrap().to_owned();
    // The redirect alone unlocks nothing.
    let id = o["order_id"].as_str().unwrap();
    let st = c
        .me_call(&dev, "GET", &format!("/orders/{id}"), None, None)
        .await
        .unwrap();
    assert_eq!(st.json().unwrap()["status"], "pending_payment");
    // Pay on the fake page (system browser).
    let page = c.send("GET", &url, &[], None).await.unwrap();
    assert_eq!(page.status, 200);
    let paid = c
        .send("POST", &format!("{url}/pay"), &[], None)
        .await
        .unwrap();
    assert_eq!(paid.status, 303, "{}", paid.describe());
    let st = c
        .me_call(&dev, "GET", &format!("/orders/{id}"), None, None)
        .await
        .unwrap();
    assert_eq!(st.json().unwrap()["status"], "fulfilled");
    // Keys: k1 immediately, k2 only from release_at.
    let r = c
        .me_call(&dev, "GET", "/keys/de.indie.game", None, None)
        .await
        .unwrap();
    assert_eq!(r.status, 200, "{}", r.describe());
    let root = TrustedRoot::bootstrap(&h.kit.root1.file, &h.kit.server_id).unwrap();
    let keys = verify_keys_file(
        &root,
        &r.body,
        &ItemId::new("de.indie.game"),
        &EntitlementBinding {
            server_id: h.kit.server_id,
            sub: Some(dev.sub.clone()),
            cnf: Some(Cnf {
                jkt: Some(dev.jkt.clone()),
                x5t_s256: None,
            }),
        },
    )
    .unwrap();
    assert_eq!(keys.keys.len(), 1);
    assert_eq!(keys.keys[0].key_id, "k1");
    assert_eq!(STANDARD.decode(&keys.keys[0].key).unwrap(), vec![7; 32]);
    // List, order history, withdrawal.
    let list = c.me_call(&dev, "GET", "/orders", None, None).await.unwrap();
    assert_eq!(list.json().unwrap()["orders"].as_array().unwrap().len(), 1);
    let w = c
        .me_call(
            &dev,
            "POST",
            &format!("/orders/{id}/withdraw"),
            Some(json!({})),
            Some("w1"),
        )
        .await
        .unwrap();
    assert_eq!(w.status, 202, "{}", w.describe());
    // Buying an item already owned → 409 already_owned.
    let r = c
        .me_call(
            &dev,
            "POST",
            "/orders",
            Some(json!({"lines": [{"offer": "game-std", "quantity": 1}]})),
            Some("again"),
        )
        .await
        .unwrap();
    assert_eq!(r.fsip_code().as_deref(), Some("already_owned"));

    // Refund (spec §8 "End of an entitlement"): the entry stays with its reason,
    // keys are no longer available (403 entitlement_revoked with reason).
    h.stores
        .entitlements
        .revoke(
            &dev.sub,
            &ItemId::new("de.indie.game"),
            fsip_protocol::EndedReason::Refunded,
            fsip_protocol::UtcTime::now_system(),
        )
        .unwrap();
    let r = c
        .me_call(&dev, "GET", "/keys/de.indie.game", None, None)
        .await
        .unwrap();
    assert_eq!(r.status, 403);
    assert_eq!(r.fsip_code().as_deref(), Some("entitlement_revoked"));
    assert_eq!(r.json().unwrap()["ended_reason"], "refunded");
    let set = h.stores.entitlements.get(&dev.sub).unwrap();
    let e = set
        .items
        .iter()
        .find(|e| e.item.as_str() == "de.indie.game")
        .unwrap();
    assert!(!e.is_active() && e.grant.is_empty());
    let raw = serde_json::to_string(&set.items).unwrap();
    assert!(!raw.contains("\"run\""), "no more `run`: {raw}");
}

#[tokio::test]
async fn webhook_with_valid_signature_is_idempotent() {
    let h = common::start(Stores::in_memory()).await;
    let c = h.client();
    let dev = Device::random().unwrap();
    let o = order(&c, &dev, "game-std").await;
    let r = confirm(&c, &dev, &o).await;
    let url = r.json().unwrap()["url"].as_str().unwrap().to_owned();
    let pay_ref = url.rsplit('/').next().unwrap().to_owned();
    let body =
        json!({"id": "evt_1", "type": "payment.succeeded", "payment_ref": pay_ref}).to_string();
    let now = fsip_protocol::UtcTime::now_system().unix();
    let sig = sign_webhook(common::WEBHOOK_SECRET, now, body.as_bytes());
    for _ in 0..2 {
        let r = c
            .send(
                "POST",
                &c.url("/webhooks/payment"),
                &[(FAKE_SIGNATURE_HEADER, sig.clone())],
                Some(body.clone().into_bytes()),
            )
            .await
            .unwrap();
        assert_eq!(r.status, 200, "{}", r.describe());
    }
    let set = h.stores.entitlements.get(&dev.sub).unwrap();
    assert_eq!(set.revision, 1, "a replay must not grant anything again");
    // Tampered body with an old signature → rejected.
    let forged = body.replace("evt_1", "evt_2");
    let r = c
        .send(
            "POST",
            &c.url("/webhooks/payment"),
            &[(FAKE_SIGNATURE_HEADER, sig)],
            Some(forged.into_bytes()),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 401);
    // Directly via the library: wrong secret.
    let mut hm = HeaderMap::new();
    hm.insert(
        FAKE_SIGNATURE_HEADER,
        HeaderValue::from_str(&sign_webhook(b"wrong", now, b"{}")).unwrap(),
    );
    assert!(fsip_server::commerce::webhook::process(&h.server.ctx, &hm, b"{}").is_err());
}

#[tokio::test]
async fn bundle_grants_single_rights_and_refund_ends_all() {
    let h = common::start(Stores::in_memory()).await;
    let c = h.client();
    let dev = Device::random().unwrap();
    let o = order(&c, &dev, "deluxe").await;
    let r = confirm(&c, &dev, &o).await;
    let url = r.json().unwrap()["url"].as_str().unwrap().to_owned();
    let pay_ref = url.rsplit('/').next().unwrap().to_owned();
    let now = fsip_protocol::UtcTime::now_system().unix();
    let send = |id: &str, kind: &str| {
        let body = json!({"id": id, "type": kind, "payment_ref": pay_ref}).to_string();
        let sig = sign_webhook(common::WEBHOOK_SECRET, now, body.as_bytes());
        (body, sig)
    };
    for (id, kind) in [
        ("evt_b1", "payment.succeeded"),
        ("evt_b2", "payment.refunded"),
    ] {
        let (body, sig) = send(id, kind);
        let r = c
            .send(
                "POST",
                &c.url("/webhooks/payment"),
                &[(FAKE_SIGNATURE_HEADER, sig)],
                Some(body.into_bytes()),
            )
            .await
            .unwrap();
        assert_eq!(r.status, 200, "{}", r.describe());
        let set = h.stores.entitlements.get(&dev.sub).unwrap();
        let items: Vec<String> = set.items.iter().map(|e| e.item.to_string()).collect();
        for want in ["de.indie.deluxe", common::PROTECTED, "de.indie.ost"] {
            assert!(
                items.iter().any(|i| i == want),
                "{kind}: {want} missing in {items:?}"
            );
        }
        let ended = set.items.iter().filter(|e| e.ended_at.is_some()).count();
        if kind == "payment.refunded" {
            assert_eq!(ended, 3, "a refund ends all entitlements of the bundle");
        } else {
            assert_eq!(ended, 0);
        }
    }
}

#[tokio::test]
async fn redeem_codes_and_limits() {
    let h = common::start(Stores::in_memory()).await;
    let c = h.client();
    let dev = Device::random().unwrap();
    let r = c
        .me_call(
            &dev,
            "POST",
            "/redeem",
            Some(json!({"code": "CODE-1"})),
            Some("r1"),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 200, "{}", r.describe());
    let again = c
        .me_call(
            &dev,
            "POST",
            "/redeem",
            Some(json!({"code": "CODE-1"})),
            Some("r1"),
        )
        .await
        .unwrap();
    assert_eq!(again.body, r.body, "same Idempotency-Key → same response");
    let other = Device::random().unwrap();
    let r = c
        .me_call(
            &other,
            "POST",
            "/redeem",
            Some(json!({"code": "CODE-1"})),
            Some("r2"),
        )
        .await
        .unwrap();
    assert_eq!(r.fsip_code().as_deref(), Some("code_exhausted"));
    assert_eq!(r.status, 410);
    let r = c
        .me_call(
            &other,
            "POST",
            "/redeem",
            Some(json!({"code": "NIX"})),
            Some("r3"),
        )
        .await
        .unwrap();
    assert_eq!(r.fsip_code().as_deref(), Some("not_found"));
    let r = c
        .me_call(
            &other,
            "POST",
            "/redeem",
            Some(json!({"code": "NIX"})),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        r.fsip_code().as_deref(),
        Some("invalid_request"),
        "without Idempotency-Key"
    );
    let mut limited = false;
    for i in 0..10 {
        let r = c
            .me_call(
                &other,
                "POST",
                "/redeem",
                Some(json!({"code": "X"})),
                Some(&format!("x{i}")),
            )
            .await
            .unwrap();
        if r.status == 429 {
            limited = r.fsip_code().as_deref() == Some("rate_limited");
            break;
        }
    }
    assert!(limited, "redeeming must be rate-limited");
}

#[tokio::test]
async fn static_safe_and_chunks_only_with_grant() {
    let h = common::start(Stores::in_memory()).await;
    let c = h.client();
    let r = c
        .send("GET", &c.url("/.well-known/fsip.json"), &[], None)
        .await
        .unwrap();
    assert_eq!(r.status, 200);
    let r = c
        .send("GET", &c.public("/root/1.json"), &[], None)
        .await
        .unwrap();
    assert_eq!(r.body, h.kit.root1.file);
    let r = c
        .send("GET", &c.public("/evil.html"), &[], None)
        .await
        .unwrap();
    assert_eq!(r.status, 404, "no HTML (spec §1)");
    let r = c
        .send("GET", &c.url("/fsip/chunks/abcd"), &[], None)
        .await
        .unwrap();
    assert_eq!(r.status, 403, "without fsip_grant");
    // With an entitlement: fetch and use an access grant.
    let dev = Device::random().unwrap();
    c.me_call(
        &dev,
        "POST",
        "/redeem",
        Some(json!({"code": "CODE-2"})),
        Some("g"),
    )
    .await
    .unwrap();
    let g = c
        .me_call(
            &dev,
            "POST",
            "/chunk-grant",
            Some(json!({"item": "de.indie.game", "seq": 1})),
            None,
        )
        .await
        .unwrap();
    assert_eq!(g.status, 200, "{}", g.describe());
    let grant = g.json().unwrap()["grant"].as_str().unwrap().to_owned();
    let r = c
        .send(
            "GET",
            &c.url(&format!("/fsip/chunks/abcd?fsip_grant={grant}")),
            &[],
            None,
        )
        .await
        .unwrap();
    assert_eq!(r.status, 200);
    assert_eq!(r.body, b"verschluesselt");
    let r = c
        .send("GET", &c.public("/health"), &[], None)
        .await
        .unwrap();
    assert_eq!(r.json().unwrap()["status"], "ok");
    let r = c
        .send(
            "GET",
            &c.me("/session"),
            &[("fsip-version", "1999-01".into())],
            None,
        )
        .await
        .unwrap();
    // The version check applies before authentication.
    assert!(r.status == 400 || r.status == 401);
}

#[tokio::test]
async fn reports_and_session() {
    let h = common::start(Stores::in_memory()).await;
    let c = h.client();
    let body = json!({"item": "de.indie.game", "reason": "copyright", "explanation": "copy"});
    let r = c
        .send(
            "POST",
            &c.public("/reports"),
            &[],
            Some(body.to_string().into_bytes()),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 201, "{}", r.describe());
    let id = r.json().unwrap()["report_id"].as_str().unwrap().to_owned();
    let r = c
        .send("GET", &c.public(&format!("/reports/{id}")), &[], None)
        .await
        .unwrap();
    assert_eq!(r.json().unwrap()["status"], "received");
    let dev = Device::random().unwrap();
    let s = c
        .me_call(&dev, "GET", "/session", None, None)
        .await
        .unwrap();
    assert_eq!(s.json().unwrap()["sub"], Value::String(dev.sub.clone()));
    let nf = c
        .me_call(&dev, "GET", "/unknown", None, None)
        .await
        .unwrap();
    assert_eq!(nf.status, 404);
}

// ── Country profiles and market rules (change 2027-01-I) ───────────────────────

async fn order_in(
    c: &Client,
    dev: &Device,
    offer: &str,
    country: &str,
    region: Option<&str>,
) -> fsip_server::conformance::client::Raw {
    let mut body = json!({"lines": [{"offer": offer, "quantity": 1}], "country": country});
    if let Some(r) = region {
        body["region"] = json!(r);
    }
    c.me_call(
        dev,
        "POST",
        "/orders",
        Some(body),
        Some(&fsip_server::ids::random_id("k")),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn russia_locked_by_default_and_market_rules_at_server() {
    let h = common::start(Stores::in_memory()).await;
    let c = h.client();
    let dev = Device::random().unwrap();
    // High-risk country without an unlock: blocked, even for free items.
    let r = order_in(&c, &dev, "demo-free", "RU", None).await;
    assert_eq!(r.status, 403);
    assert_eq!(r.fsip_code().as_deref(), Some("region_blocked"));
    // Japan free items only, France display only, Russia unlocked.
    h.server
        .ctx
        .markets
        .set(fsip_server::markets::MarketPolicy {
            block: Some(
                serde_json::from_value(json!({
            "rules": [{"regions": ["JP"], "allow": {"price": "free"}},
                      {"regions": ["FR"], "sell": false},
                      {"regions": ["IT"], "allow": {"kinds": ["document"]}}],
            "unlocked": ["RU"]}))
                .unwrap(),
            ),
            exclude: vec!["CH".into()],
        });
    assert_eq!(order_in(&c, &dev, "game-std", "JP", None).await.status, 403);
    assert_eq!(
        order_in(&c, &dev, "demo-free", "JP", None).await.status,
        201
    );
    assert_eq!(order_in(&c, &dev, "game-std", "FR", None).await.status, 403);
    assert_eq!(order_in(&c, &dev, "game-std", "IT", None).await.status, 403);
    assert_eq!(order_in(&c, &dev, "game-std", "CH", None).await.status, 403);
    assert_eq!(order_in(&c, &dev, "game-std", "RU", None).await.status, 201);
    assert_eq!(order_in(&c, &dev, "game-std", "DE", None).await.status, 201);
    // Invalid details.
    assert_eq!(
        order_in(&c, &dev, "game-std", "Germany", None).await.status,
        400
    );
    assert_eq!(
        order_in(&c, &dev, "game-std", "US", Some("DE-BY"))
            .await
            .status,
        400
    );
}

#[tokio::test]
async fn usa_net_with_tax_line_and_california_license_notice() {
    let h = common::start(Stores::in_memory()).await;
    let c = h.client();
    let dev = Device::random().unwrap();
    let r = order_in(&c, &dev, "tool-us", "US", Some("US-CA")).await;
    assert_eq!(r.status, 201, "{}", r.describe());
    let o = r.json().unwrap();
    assert_eq!(o["summary"]["price_type"], "net");
    assert_eq!(
        o["summary"]["totals"]["tax_lines"][0]["jurisdiction"],
        "US-CA"
    );
    assert_eq!(o["summary"]["tax_country"], "US");
    let types: Vec<&str> = o["consents"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["type"].as_str())
        .collect();
    assert!(types.contains(&"license_not_ownership"), "{types:?}");
    assert!(
        !types.contains(&"digital_withdrawal_waiver"),
        "no right of withdrawal in the USA"
    );
    assert!(o["pre_contract"].as_array().is_some_and(|a| !a.is_empty()));
    // The digest stays the same on confirmation (tax line deterministic).
    let id = o["order_id"].as_str().unwrap();
    let ok = c
        .me_call(
            &dev,
            "POST",
            &format!("/orders/{id}/confirm"),
            Some(
                json!({"payment_option": "psp", "consents": ["license_not_ownership"],
                    "summary_digest": o["summary_digest"]}),
            ),
            Some("c1"),
        )
        .await
        .unwrap();
    assert_eq!(ok.status, 200, "{}", ok.describe());
    // Without California no license notice.
    let o2 = order_in(&c, &dev, "tool-us", "US", Some("US-NY"))
        .await
        .json()
        .unwrap();
    assert!(
        !o2["consents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["type"] == "license_not_ownership")
    );
}

async fn buy_free_flow(
    c: &Client,
    dev: &Device,
    offer: &str,
    country: &str,
    consents: Value,
) -> String {
    let o = order_in(c, dev, offer, country, None).await.json().unwrap();
    let id = o["order_id"].as_str().unwrap().to_owned();
    let r = c
        .me_call(
            dev,
            "POST",
            &format!("/orders/{id}/confirm"),
            Some(
                json!({"payment_option": o["payment_options"][0]["id"], "consents": consents,
                    "summary_digest": o["summary_digest"]}),
            ),
            Some(&fsip_server::ids::random_id("k")),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 200, "{}", r.describe());
    if let Some(url) = r.json().unwrap()["url"].as_str() {
        let paid = c
            .send("POST", &format!("{url}/pay"), &[], None)
            .await
            .unwrap();
        assert!(matches!(paid.status, 200 | 303), "{}", paid.describe());
    }
    id
}

#[tokio::test]
async fn cancel_and_withdraw_subscription_with_timestamp() {
    let h = common::start(Stores::in_memory()).await;
    let c = h.client();
    let dev = Device::random().unwrap();
    let id = buy_free_flow(&c, &dev, "plus-monthly", "DE", json!(["auto_renewal"])).await;
    // Order: right of withdrawal exists (subscription, no consent to its expiry).
    let o = c
        .me_call(&dev, "GET", &format!("/orders/{id}"), None, None)
        .await
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(o["withdrawal"]["right"], true);
    assert_eq!(o["withdrawal"]["lost"], false);
    // Subscription list with the next charge.
    let list = c
        .me_call(&dev, "GET", "/subscriptions", None, None)
        .await
        .unwrap()
        .json()
        .unwrap();
    let s = &list["subscriptions"][0];
    assert_eq!(s["status"], "active");
    assert_eq!(s["next_charge"]["amount"], "4.99");
    assert_eq!(s["cancel"]["method"], "in_client");
    // Extraordinary without a reason: rejected.
    let bad = c
        .me_call(
            &dev,
            "POST",
            &format!("/subscriptions/{id}/cancel"),
            Some(json!({"effective": "immediate"})),
            Some("x1"),
        )
        .await
        .unwrap();
    assert_eq!(bad.status, 400);
    // Cancel at the end of the period: acknowledgment of receipt with timestamps.
    let r = c
        .me_call(
            &dev,
            "POST",
            &format!("/subscriptions/{id}/cancel"),
            Some(json!({"effective": "period_end"})),
            Some("x2"),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 200, "{}", r.describe());
    let rc = r.json().unwrap();
    assert_eq!(rc["status"], "canceled");
    assert!(rc["received_at"].as_str().unwrap().ends_with('Z'));
    assert!(rc["effective_at"].as_str().unwrap() > rc["received_at"].as_str().unwrap());
    assert!(rc["confirmation"].as_str().unwrap().contains(&id));
    // Repetition with the same key: the same response.
    let again = c
        .me_call(
            &dev,
            "POST",
            &format!("/subscriptions/{id}/cancel"),
            Some(json!({"effective": "period_end"})),
            Some("x2"),
        )
        .await
        .unwrap();
    assert_eq!(again.json().unwrap(), rc);
    // Withdrawal: acknowledgment of receipt with timestamp and text.
    let w = c
        .me_call(
            &dev,
            "POST",
            &format!("/orders/{id}/withdraw"),
            Some(json!({})),
            Some("w1"),
        )
        .await
        .unwrap();
    assert_eq!(w.status, 202, "{}", w.describe());
    let wr = w.json().unwrap();
    assert!(wr["received_at"].as_str().unwrap().ends_with('Z'));
    assert!(wr["receipt"].as_str().unwrap().contains("received"));
    let o = c
        .me_call(&dev, "GET", &format!("/orders/{id}"), None, None)
        .await
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(o["withdrawal"]["received_at"], wr["received_at"]);
}
