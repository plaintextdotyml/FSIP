//! Only for screenshots (not part of the normal tests): data from the real
//! client core against fsip-serverd with `commerce` for the country profile pages.
//! `FSIP_UI_FIXTURES=/tmp/fx5 cargo test -p fsip-e2e --test ui_fixtures_r5 -- --ignored`
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;
#[path = "common/issuer.rs"]
mod issuer;

use std::sync::Arc;

use common::*;

use fsip_client_core::clock::CoreClock;
use fsip_client_core::net::http::HttpTransport;
use fsip_client_core::testkit::test_core_with;
use fsip_protocol::{ItemId, ServerId};
use serde_json::json;

fn put(dir: &std::path::Path, name: &str, v: &impl serde::Serialize) {
    std::fs::write(
        dir.join(format!("{name}.json")),
        serde_json::to_vec_pretty(v).unwrap(),
    )
    .unwrap();
}

fn offer(
    id: &str,
    item: &str,
    name: &str,
    price: (&str, &str, &str),
    tax: &str,
    sub: bool,
) -> serde_json::Value {
    let mut o = json!({"offer": {"id": id, "item": item, "name": {"en": name},
        "price": {"amount": price.0, "currency": price.1, "price_type": price.2},
        "seller": {"name": "Lantern Games GmbH", "address": "Hafenstraße 4, 20457 Hamburg, DE", "email": "shop@lantern.example", "role": "merchant"},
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
    c.post(format!("{url}/pay")).send().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "generates data for screenshots"]
async fn r5_client_fixtures() {
    let Ok(out_dir) = std::env::var("FSIP_UI_FIXTURES") else {
        return;
    };
    let fx = std::path::PathBuf::from(out_dir);
    std::fs::create_dir_all(&fx).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let (store_l, base) = listener().await;
    let (as_l, issuer) = listener().await;
    let mut d = dynamic(&issuer);
    d.profiles.insert("commerce".into(), 1);
    let p = new_project(tmp.path(), base.trim_start_matches("http://"), Some(d));
    let items = [
        (
            "example.lantern.snake",
            "FSIP Snake",
            "The classic snake game. Eat, grow, do not bite yourself.",
            json!(["snake-us", "snake-de"]),
            json!({"amount": "9.99", "currency": "USD", "price_type": "net"}),
        ),
        (
            "example.lantern.tetra",
            "Tetra Blocks",
            "Falling blocks, clean lines, calm music.",
            json!(["tetra-jp"]),
            json!({"amount": "1200", "currency": "JPY", "price_type": "gross"}),
        ),
        (
            "example.lantern.plus",
            "Lantern Plus",
            "All games, every month.",
            json!(["plus-de"]),
            json!({"amount": "4.99", "currency": "EUR", "price_type": "gross"}),
        ),
    ];
    for (id, name, summary, offers, price) in &items {
        add_item(&p, id, Some("purchase"));
        let path = p.item_path(&ItemId::new(*id));
        let mut v: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        v["name"] = json!(name);
        v["summary"] = json!(summary);
        v["publisher"] = json!("Lantern Games");
        v["developer"] = json!("Lantern Games");
        v["description"] = json!([{"type": "paragraph", "text": format!("{summary} Plays offline, keyboard or controller.")}]);
        v["offers"] = offers.clone();
        v["price_hint"] = price.clone();
        v["platforms"] = json!([{"os": "linux", "arch": "x64"}, {"os": "windows", "arch": "x64"}]);
        std::fs::write(&path, serde_json::to_vec_pretty(&v).unwrap()).unwrap();
    }
    std::fs::write(p.legal_path(), serde_json::to_vec(&json!({
        "profiles": [{"code": "DE", "version": "2027-01-draft.1"}, {"code": "JP", "version": "2027-01-draft.1"}],
        "operator": {"name": "Lantern Games GmbH", "form": "GmbH", "legal_representatives": ["Anna Beispiel"],
            "address": "Hafenstraße 4, 20457 Hamburg, DE", "email": "hallo@lantern.example", "phone": "+49 40 1234567",
            "register": "HRB 123456, AG Hamburg", "tax_ids": [{"scheme": "eu_vat", "value": "DE123456789"}, {"scheme": "jp_invoice", "value": "T1234567890123"}]},
        "country": "DE",
        "contact_points": [{"for": "users", "email": "support@lantern.example"}],
        "terms_url": "https://lantern.example/terms", "privacy_url": "https://lantern.example/privacy",
        "privacy_requests_url": "https://lantern.example/my-data",
        "accessibility_statement_url": "https://lantern.example/accessibility",
        "commerce_disclosure_url": "https://lantern.example/ja/tokushoho",
        "refund_policy_url": "https://lantern.example/refunds",
        "data_locations": ["DE"],
        "dispute_resolution": {"participates": false},
        "markets_exclude": ["RU", "BY", "CU", "IR", "KP", "SY"]}))
    .unwrap()).unwrap();
    std::fs::write(
        p.markets_path(),
        serde_json::to_vec(
            &json!({"rules": [{"regions": ["BR"], "allow": {"kinds": ["document"]}}]}),
        )
        .unwrap(),
    )
    .unwrap();
    let out = tmp.path().join("www");
    publish(&p, &out);
    let keys = export_keys(&p, tmp.path(), &[]);
    let seed = json!({"offers": [
        offer("snake-us", "example.lantern.snake", "FSIP Snake", ("9.99", "USD", "net"), "7.25", false),
        offer("snake-de", "example.lantern.snake", "FSIP Snake", ("9.99", "EUR", "gross"), "19", false),
        offer("tetra-jp", "example.lantern.tetra", "Tetra Blocks", ("1200", "JPY", "gross"), "10", false),
        offer("plus-de", "example.lantern.plus", "Lantern Plus", ("4.99", "EUR", "gross"), "19", true)]});
    let mut cfg = daemon_toml(tmp.path(), &base, &out, &issuer, &keys, Some(seed));
    cfg.profiles.commerce = true;
    let wh = tmp.path().join("wh");
    std::fs::write(&wh, "secret").unwrap();
    cfg.payments.kind = fsip_server::daemon::sections::PaymentKind::Fake;
    cfg.payments.webhook_secret_file = Some(wh);
    let _srv = start(store_l, &base, &cfg).await;
    let asrv = issuer::start(as_l, &issuer, &base, "anna");
    let policy =
        fsip_policy::Policy::from_json(br#"{"network": {"allow_http_private": true}}"#).unwrap();
    let transport = HttpTransport::new(Arc::new(policy.clone()), "fsip-e2e/0").unwrap();
    let (core, _r) = test_core_with(
        &tmp.path().join("client"),
        transport,
        policy,
        CoreClock::System,
        Box::new(issuer::AutoLoginBrowser(asrv.clone())),
    )
    .unwrap();
    let id: ServerId = core.add_server(&base).await.unwrap().id.parse().unwrap();
    core.sync(&id).await.unwrap();
    core.login(&id, false).await.unwrap();
    let set = |c: &str, r: Option<&str>| {
        let mut u = core.ui_prefs().unwrap();
        u.country = Some(c.into());
        u.region = r.map(Into::into);
        u.content_language = Some("en".into());
        core.set_ui_prefs(&u).unwrap();
    };
    put(&fx, "servers", &core.servers().unwrap());
    set("US", Some("US-CA"));
    put(
        &fx,
        "product-us",
        &core.product(&id, "example.lantern.snake").await.unwrap(),
    );
    put(
        &fx,
        "checkout-us",
        &core.start_order(&id, "snake-us").await.unwrap(),
    );
    set("JP", None);
    put(
        &fx,
        "product-jp",
        &core.product(&id, "example.lantern.tetra").await.unwrap(),
    );
    put(&fx, "legal-jp", &core.store_legal(&id).unwrap());
    set("BR", None);
    put(
        &fx,
        "product-br",
        &core.product(&id, "example.lantern.snake").await.unwrap(),
    );
    set("DE", None);
    put(
        &fx,
        "checkout-de",
        &core.start_order(&id, "plus-de").await.unwrap(),
    );
    // Purchases in DE: subscription (withdrawal possible) and game (right of withdrawal expired).
    for (offer_id, waiver) in [("plus-de", false), ("snake-de", true)] {
        let co = core.start_order(&id, offer_id).await.unwrap();
        let consents = co
            .consents
            .iter()
            .filter(|c| waiver || c.kind.as_deref() != Some("digital_withdrawal_waiver"))
            .map(|c| c.id.clone())
            .collect();
        let r = core
            .confirm_order(&id, &co.order_id, "psp", consents, None)
            .await
            .unwrap();
        pay(r.url.as_deref().unwrap()).await;
    }
    put(&fx, "orders-de", &core.orders(&id).await.unwrap());
    put(
        &fx,
        "subscriptions-de",
        &core.subscriptions(&id).await.unwrap(),
    );
    put(&fx, "legal-de", &core.store_legal(&id).unwrap());
    let subs = core.subscriptions(&id).await.unwrap();
    put(
        &fx,
        "receipt-cancel",
        &core.cancel_subscription(&id, &subs[0].id).await.unwrap(),
    );
    let orders = core.orders(&id).await.unwrap();
    let o = orders.iter().find(|o| o.withdrawal.available).unwrap();
    put(
        &fx,
        "receipt-withdraw",
        &core.withdraw(&id, &o.order_id).await.unwrap(),
    );
    put(&fx, "orders-de-after", &core.orders(&id).await.unwrap());
    put(
        &fx,
        "subscriptions-de-after",
        &core.subscriptions(&id).await.unwrap(),
    );
}
