//! Ratings (`feedback@1`, level 1, change 2027-01-J): scales, summary,
//! own rating, `who: owners`, rate limiting, privacy, body limits.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use fsip_protocol::feedback::FeedbackManifest;
use fsip_server::conformance::client::{Client, Device};
use fsip_server::store::Stores;
use serde_json::{Value, json};

fn manifest(v: Value) -> FeedbackManifest {
    serde_json::from_value(v).unwrap()
}

async fn put(
    c: &Client,
    d: &Device,
    item: &str,
    value: Value,
) -> fsip_server::conformance::client::Raw {
    c.me_call(
        d,
        "PUT",
        &format!("/feedback/items/{item}/mine"),
        Some(json!({"rating": {"value": value}})),
        Some(&fsip_server::ids::random_id("k")),
    )
    .await
    .unwrap()
}

async fn summary(c: &Client, items: &str) -> fsip_server::conformance::client::Raw {
    c.send(
        "GET",
        &c.public(&format!("/feedback/summary?items={items}")),
        &[],
        None,
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn stars_summary_and_own_rating() {
    let stores = Stores::in_memory();
    let h = common::start(stores.clone()).await;
    let c = h.client();
    // Without a declaration in the manifest there are no ratings.
    assert_eq!(summary(&c, "de.x.a").await.status, 404);
    h.server.ctx.feedback.set(Some(manifest(json!({
        "rating": {"scale": "stars"}, "verification": {"method": "accounts"}
    }))));
    let devs: Vec<Device> = (0..3).map(|_| Device::random().unwrap()).collect();
    assert_eq!(put(&c, &devs[0], "de.x.a", json!(5)).await.status, 200);
    // Two votes: only the count.
    assert_eq!(put(&c, &devs[1], "de.x.a", json!(3)).await.status, 200);
    let s: Value = summary(&c, "de.x.a").await.json().unwrap();
    assert_eq!(s["scale"], "stars");
    assert_eq!(s["summaries"][0]["count"], 2);
    assert!(s["summaries"][0].get("mean").is_none());
    // A second rating by the same account replaces the first.
    assert_eq!(put(&c, &devs[1], "de.x.a", json!(4)).await.status, 200);
    assert_eq!(put(&c, &devs[2], "de.x.a", json!(4)).await.status, 200);
    let r = summary(&c, "de.x.a,de.x.b").await;
    assert!(r.content_type.starts_with("application/json"));
    let s: Value = r.json().unwrap();
    assert_eq!(s["summaries"][0]["count"], 3);
    assert_eq!(s["summaries"][0]["mean"], "4.3");
    assert_eq!(s["summaries"][0]["dist"], json!([0, 0, 0, 2, 1]));
    assert_eq!(s["summaries"][1]["count"], 0);
    // The public response names neither accounts nor author IDs.
    let text = String::from_utf8_lossy(&r.body).to_string();
    for d in &devs {
        assert!(!text.contains(&d.sub));
        let key = fsip_server::feedback::author_key(&h.server.ctx, &d.sub).unwrap();
        assert!(!text.contains(&key));
        assert_ne!(key, d.sub);
    }
    // Read and delete one's own rating.
    let mine = c
        .me_call(&devs[0], "GET", "/feedback/items/de.x.a/mine", None, None)
        .await
        .unwrap();
    assert_eq!(mine.json().unwrap()["rating"]["value"], 5);
    let del = c
        .me_call(
            &devs[0],
            "DELETE",
            "/feedback/items/de.x.a/mine",
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(del.status, 204);
    let mine = c
        .me_call(&devs[0], "GET", "/feedback/items/de.x.a/mine", None, None)
        .await
        .unwrap();
    assert_eq!(mine.status, 404);
    // Delete everything of one's own.
    let e = c
        .me_call(&devs[2], "POST", "/feedback/erase", Some(json!({})), None)
        .await
        .unwrap();
    assert_eq!(e.json().unwrap()["erased"], 1);
    let s: Value = summary(&c, "de.x.a").await.json().unwrap();
    assert_eq!(s["summaries"][0]["count"], 1);
}

#[tokio::test]
async fn scales_limits_and_attacks() {
    let stores = Stores::in_memory();
    let mut limits = fsip_server::ratelimit::Limits::default();
    limits.set(
        fsip_server::ratelimit::Scope::Feedback,
        fsip_server::ratelimit::Limit::new(50, 10),
    );
    let h = common::start_full(stores.clone(), None, None, Some(limits)).await;
    let c = h.client();
    let d = Device::random().unwrap();
    for (scale, bad, good) in [
        (json!({"scale": "binary"}), json!(2), json!(1)),
        (json!({"scale": "stars"}), json!(0), json!(5)),
        (json!({"scale": "points"}), json!(11), json!(10)),
        (
            json!({"scale": "points", "decimals": 1}),
            json!(101),
            json!(84),
        ),
    ] {
        h.server.ctx.feedback.set(Some(manifest(json!({
            "rating": scale, "verification": {"method": "none"}
        }))));
        let item = format!("de.x.{}", fsip_server::ids::random_id("").get(..6).unwrap());
        assert_eq!(put(&c, &d, &item, bad).await.status, 400);
        assert_eq!(put(&c, &d, &item, json!("5")).await.status, 400);
        assert_eq!(put(&c, &d, &item, good).await.status, 200);
    }
    // Without a token: 401.
    let r = c
        .send(
            "PUT",
            &c.me("/feedback/items/de.x.a/mine"),
            &[],
            Some(br#"{"rating":{"value":1}}"#.to_vec()),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 401);
    // A file instead of JSON: 415; a body that is too large: 413.
    let url = c.me("/feedback/items/de.x.a/mine");
    let token = c.token(&d, &h.conformance().audience, true).unwrap();
    let proof = c.proof(&d, "PUT", &url, &token).unwrap();
    let r = c
        .send(
            "PUT",
            &url,
            &[
                ("authorization", format!("DPoP {token}")),
                ("dpop", proof),
                ("content-type", "multipart/form-data; boundary=x".into()),
            ],
            Some(b"--x\r\n\r\nGIF89a\r\n--x--".to_vec()),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 415);
    let big = c
        .me_call(
            &d,
            "PUT",
            "/feedback/items/de.x.a/mine",
            Some(json!({"rating": {"value": 1}, "installed": {"pad": "x".repeat(17 * 1024)}})),
            None,
        )
        .await
        .unwrap();
    assert!(matches!(big.status, 413 | 429), "{}", big.describe());
    // Path attack and unknown items.
    assert_eq!(put(&c, &d, "..%2Fx", json!(1)).await.status, 404);
    let r = summary(&c, "a,../b").await;
    assert_eq!(r.status, 400);
    let many = (0..51)
        .map(|i| format!("a{i}"))
        .collect::<Vec<_>>()
        .join(",");
    assert_eq!(summary(&c, &many).await.status, 400);
}

#[tokio::test]
async fn owners_only_and_limits() {
    let stores = Stores::in_memory();
    let h = common::start(stores.clone()).await;
    let c = h.client();
    h.server.ctx.feedback.set(Some(manifest(json!({
        "rating": {"scale": "binary"}, "who": "owners", "verification": {"method": "owners"}
    }))));
    let stranger = Device::random().unwrap();
    assert_eq!(
        put(&c, &stranger, common::PROTECTED, json!(1)).await.status,
        403
    );
    let owner = Device::random().unwrap();
    stores
        .entitlements
        .upsert(
            &owner.sub,
            serde_json::from_value(json!({
                "item": common::PROTECTED, "grant": ["download"], "source": "purchase"
            }))
            .unwrap(),
        )
        .unwrap();
    let mut statuses = Vec::new();
    for _ in 0..6 {
        let r = put(&c, &owner, common::PROTECTED, json!(1)).await;
        statuses.push(r.status);
        if r.status == 429 {
            assert_eq!(r.fsip_code().as_deref(), Some("rate_limited"));
        }
    }
    // At most five per account and address; the rejected stranger counts at the same address too.
    assert_eq!(statuses[0], 200);
    assert!(
        statuses.contains(&429),
        "six ratings in quick succession: {statuses:?}"
    );
    let s: Value = summary(&c, common::PROTECTED).await.json().unwrap();
    assert_eq!(s["summaries"][0]["count"], 1);
    assert!(
        s["summaries"][0].get("up").is_none(),
        "below three votes only the count"
    );
}
