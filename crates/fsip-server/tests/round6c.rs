//! Round 6.5/6.6/6.8 and realms@1: attack and conformance tests for device entitlements,
//! transfer, area keys, members area, feedback with text, reports,
//! decisions and notices.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use base64::Engine;
use fsip_server::conformance::client::{Client, Device, Raw};
use fsip_server::ratelimit::{Limit, Limits, Scope};
use fsip_server::store::Stores;
use serde_json::{Value, json};

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// Device proof without a token (RFC 9449 section 4.2).
fn device_proof(
    dev: &Device,
    method: &str,
    url: &str,
    nonce: Option<&str>,
    iat: i64,
    jti: &str,
) -> String {
    let mut c = json!({"jti": jti, "htm": method, "htu": url, "iat": iat});
    if let Some(n) = nonce {
        c["nonce"] = json!(n);
    }
    dev.dpop.sign("dpop+jwt", &c, true).unwrap()
}

async fn device_call(
    c: &Client,
    dev: &Device,
    method: &str,
    rel: &str,
    body: Option<Value>,
) -> Raw {
    let url = c.url(&format!("/fsip/device{rel}"));
    // First without a nonce: the server names it in `DPoP-Nonce`.
    let first = c
        .send(
            method,
            &url,
            &[(
                "dpop",
                device_proof(
                    dev,
                    method,
                    &url,
                    None,
                    now(),
                    &fsip_server::ids::random_id("j"),
                ),
            )],
            None,
        )
        .await
        .unwrap();
    assert_eq!(first.status, 401);
    let nonce = nonce_of(c, &url).await;
    let mut h = vec![(
        "dpop",
        device_proof(
            dev,
            method,
            &url,
            Some(&nonce),
            now(),
            &fsip_server::ids::random_id("j"),
        ),
    )];
    if body.is_some() {
        h.push(("idempotency-key", fsip_server::ids::random_id("k")));
    }
    c.send(
        method,
        &url,
        &h,
        body.map(|b| serde_json::to_vec(&b).unwrap()),
    )
    .await
    .unwrap()
}

async fn nonce_of(_c: &Client, url: &str) -> String {
    let r = reqwest::Client::new()
        .get(url)
        .header("FSIP-Version", "2027-01")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    r.headers()
        .get("dpop-nonce")
        .expect("DPoP-Nonce")
        .to_str()
        .unwrap()
        .to_owned()
}

async fn me(c: &Client, dev: &Device, method: &str, rel: &str, body: Option<Value>) -> Raw {
    c.me_call(
        dev,
        method,
        rel,
        body,
        Some(&fsip_server::ids::random_id("k")),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn device_proof_attacks() {
    let stores = Stores::in_memory();
    let h = common::start(stores.clone()).await;
    let c = h.client();
    let dev = Device::random().unwrap();
    let url = c.url("/fsip/device/entitlements");
    let nonce = nonce_of(&c, &url).await;
    // Without a nonce, old `iat`, foreign `htu`, wrong method → 401.
    for (proof, what) in [
        (
            device_proof(&dev, "GET", &url, None, now(), "a1"),
            "without nonce",
        ),
        (
            device_proof(&dev, "GET", &url, Some(&nonce), now() - 600, "a2"),
            "alter iat",
        ),
        (
            device_proof(
                &dev,
                "GET",
                &c.url("/fsip/device/keys/x"),
                Some(&nonce),
                now(),
                "a3",
            ),
            "foreign htu",
        ),
        (
            device_proof(&dev, "POST", &url, Some(&nonce), now(), "a4"),
            "htm",
        ),
        (
            device_proof(&dev, "GET", &url, Some("made-up"), now(), "a5"),
            "foreign nonce",
        ),
    ] {
        let r = c.send("GET", &url, &[("dpop", proof)], None).await.unwrap();
        assert_eq!(r.status, 401, "{what}");
    }
    // Valid, but no entitlement yet: 404 and no record (no signing oracle).
    let ok = device_proof(&dev, "GET", &url, Some(&nonce), now(), "b1");
    let r = c
        .send("GET", &url, &[("dpop", ok.clone())], None)
        .await
        .unwrap();
    assert_eq!(r.status, 404, "{}", r.describe());
    let holder = fsip_protocol::device::holder(&dev.jkt);
    assert_eq!(stores.entitlements.get(&holder).unwrap().revision, 0);
    // Repeated proof (same `jti`) → 401.
    let r = c.send("GET", &url, &[("dpop", ok)], None).await.unwrap();
    assert_eq!(r.status, 401);
    // A token to `{device}` is rejected (spec §5.11).
    let tok = c.token(&dev, &h.base, true).unwrap();
    let r = c
        .send(
            "GET",
            &url,
            &[
                ("authorization", format!("DPoP {tok}")),
                (
                    "dpop",
                    device_proof(&dev, "GET", &url, Some(&nonce), now(), "b2"),
                ),
            ],
            None,
        )
        .await
        .unwrap();
    assert_eq!(r.status, 401);
}

fn transfer_assertion(dev: &Device, aud: &str, to: &str, iat: i64, jti: &str) -> String {
    dev.dpop
        .sign(
            fsip_protocol::device::TRANSFER_TYP,
            &json!({"aud": aud, "sub": fsip_protocol::device::holder(&dev.jkt), "to": to, "iat": iat, "jti": jti}),
            true,
        )
        .unwrap()
}

#[tokio::test]
async fn device_redeem_transfer_delete() {
    let stores = Stores::in_memory();
    let mut limits = Limits::default();
    limits.set(Scope::Redeem, Limit::new(40, 40));
    limits.set(Scope::Me, Limit::new(1000, 1000));
    let h = common::start_full(stores.clone(), None, None, Some(limits)).await;
    common::code_batch(&stores, "rb_dev", &["GERAET-1", "GERAET-2"], |b| {
        b.holders = vec!["device".into(), "account".into()];
    });
    common::code_batch(&stores, "rb_fest", &["FEST-1"], |b| {
        b.holders = vec!["device".into()];
        b.transferable = false;
        b.items[0].item = fsip_protocol::ItemId::new(common::FREE_ITEM);
    });
    let c = h.client();
    let dev = Device::random().unwrap();
    let holder = fsip_protocol::device::holder(&dev.jkt);
    let r = device_call(
        &c,
        &dev,
        "POST",
        "/redeem",
        Some(json!({"code": "GERAET-1"})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.describe());
    let env: fsip_protocol::Envelope = serde_json::from_slice(&r.body).unwrap();
    let head: fsip_protocol::EntitlementsHead =
        serde_json::from_slice(&env.payload_bytes().unwrap()).unwrap();
    assert_eq!(head.sub, holder);
    assert_eq!(head.cnf.unwrap().jkt.as_deref(), Some(dev.jkt.as_str()));
    let r = device_call(&c, &dev, "POST", "/redeem", Some(json!({"code": "FEST-1"}))).await;
    assert_eq!(r.status, 200);
    assert_eq!(
        device_call(&c, &dev, "GET", "/entitlements", None)
            .await
            .status,
        200
    );
    let keys = device_call(
        &c,
        &dev,
        "GET",
        &format!("/keys/{}", common::PROTECTED),
        None,
    )
    .await;
    assert_eq!(keys.status, 200, "{}", keys.describe());

    // Transfer: attacks.
    let acct = Device::random().unwrap();
    let aud = h.kit.server_id.to_string();
    for (a, what) in [
        (
            transfer_assertion(&dev, &aud, "someone-else", now(), "t1"),
            "different account",
        ),
        (
            transfer_assertion(&dev, "sha256:00", &acct.sub, now(), "t2"),
            "different server",
        ),
        (
            transfer_assertion(&dev, &aud, &acct.sub, now() - 3600, "t3"),
            "alter iat",
        ),
    ] {
        let r = me(
            &c,
            &acct,
            "POST",
            "/device-transfer",
            Some(json!({"assertion": a})),
        )
        .await;
        assert!(matches!(r.status, 400 | 403), "{what}: {}", r.describe());
    }
    // A foreign key posing as this device.
    let thief = Device::random().unwrap();
    let forged = thief
        .dpop
        .sign(
            fsip_protocol::device::TRANSFER_TYP,
            &json!({"aud": aud, "sub": holder, "to": acct.sub, "iat": now(), "jti": "t4"}),
            true,
        )
        .unwrap();
    let r = me(
        &c,
        &acct,
        "POST",
        "/device-transfer",
        Some(json!({"assertion": forged})),
    )
    .await;
    assert_eq!(r.status, 400);
    // Success, idempotent with the same key.
    let a = transfer_assertion(&dev, &aud, &acct.sub, now(), "t5");
    let key = fsip_server::ids::random_id("idem");
    let r1 = c
        .me_call(
            &acct,
            "POST",
            "/device-transfer",
            Some(json!({"assertion": a})),
            Some(&key),
        )
        .await
        .unwrap();
    assert_eq!(r1.status, 200, "{}", r1.describe());
    let r2 = c
        .me_call(
            &acct,
            "POST",
            "/device-transfer",
            Some(json!({"assertion": a})),
            Some(&key),
        )
        .await
        .unwrap();
    assert_eq!(r2.body, r1.body, "idempotent");
    // Repeated `jti` with a new key → rejected.
    let r3 = me(
        &c,
        &acct,
        "POST",
        "/device-transfer",
        Some(json!({"assertion": a})),
    )
    .await;
    assert_eq!(r3.status, 400);
    let acct_set = stores.entitlements.get(&acct.sub).unwrap();
    assert!(
        acct_set
            .items
            .iter()
            .any(|e| e.item.as_str() == common::PROTECTED && e.is_active())
    );
    assert!(
        !acct_set
            .items
            .iter()
            .any(|e| e.item.as_str() == common::FREE_ITEM),
        "non-transferable stays on the device"
    );
    let dev_set = stores.entitlements.get(&holder).unwrap();
    let moved = dev_set
        .items
        .iter()
        .find(|e| e.item.as_str() == common::PROTECTED)
        .unwrap();
    assert_eq!(
        moved.ended_reason,
        Some(fsip_protocol::EndedReason::Transferred)
    );
    // After the transfer `{device}/keys` returns 403.
    let keys = device_call(
        &c,
        &dev,
        "GET",
        &format!("/keys/{}", common::PROTECTED),
        None,
    )
    .await;
    assert_eq!(keys.status, 403);
    assert_eq!(keys.fsip_code().as_deref(), Some("entitlement_revoked"));
    // Delete: everything gone.
    assert_eq!(device_call(&c, &dev, "DELETE", "", None).await.status, 204);
    assert_eq!(stores.entitlements.get(&holder).unwrap().revision, 0);
    assert_eq!(
        device_call(&c, &dev, "GET", "/entitlements", None)
            .await
            .status,
        404
    );
}

#[tokio::test]
async fn race_fifty_devices_one_code() {
    let stores = Stores::in_memory();
    let mut limits = Limits::default();
    limits.set(Scope::Redeem, Limit::new(50, 50));
    let h = common::start_full(stores.clone(), None, None, Some(limits)).await;
    common::code_batch(&stores, "rb_eins", &["EINMAL-1"], |b| {
        b.holders = vec!["device".into()];
    });
    let c = std::sync::Arc::new(h.client());
    let mut tasks = Vec::new();
    for _ in 0..50 {
        let c = c.clone();
        tasks.push(tokio::spawn(async move {
            let dev = Device::random().unwrap();
            device_call(
                &c,
                &dev,
                "POST",
                "/redeem",
                Some(json!({"code": "EINMAL-1"})),
            )
            .await
            .status
        }));
    }
    let mut ok = 0;
    for t in tasks {
        let s = t.await.unwrap();
        if s == 200 {
            ok += 1;
        } else {
            assert!(matches!(s, 410 | 429), "{s}");
        }
    }
    assert_eq!(ok, 1, "exactly one device wins");
}

#[tokio::test]
async fn area_keys_same_answer_and_revocation() {
    let stores = Stores::in_memory();
    let h = common::start(stores.clone()).await;
    let space = "s-5b0e9c41d07a3b4e55a0c1d2e3f4a5b6";
    fsip_server::spaces::put_keys(
        &h.server.ctx,
        space,
        &[fsip_trust::spaces::epoch_key(1, &[7; 32])],
    )
    .unwrap();
    let c = h.client();
    let dev = Device::random().unwrap();
    let unknown = me(
        &c,
        &dev,
        "GET",
        "/space-keys/s-00000000000000000000000000000000",
        None,
    )
    .await;
    let foreign = me(&c, &dev, "GET", &format!("/space-keys/{space}"), None).await;
    assert_eq!(unknown.status, 404);
    assert_eq!(
        (unknown.status, unknown.body.clone()),
        (foreign.status, foreign.body.clone())
    );
    common::code_batch(&stores, "rb_space", &["BEREICH-1"], |b| {
        b.items.clear();
        b.spaces = vec![space.into()];
    });
    let r = me(
        &c,
        &dev,
        "POST",
        "/redeem",
        Some(json!({"code": "BEREICH-1"})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.describe());
    let k = me(&c, &dev, "GET", &format!("/space-keys/{space}"), None).await;
    assert_eq!(k.status, 200);
    let env: fsip_protocol::Envelope = serde_json::from_slice(&k.body).unwrap();
    assert_eq!(env.payload_type, fsip_protocol::payload_type::SPACE_KEYS);
    // The list names the area under `spaces`, not under `items`.
    let head = me(&c, &dev, "GET", "/entitlements", None).await;
    let env: fsip_protocol::Envelope = serde_json::from_slice(&head.body).unwrap();
    let head: fsip_protocol::EntitlementsHead =
        serde_json::from_slice(&env.payload_bytes().unwrap()).unwrap();
    let list = me(
        &c,
        &dev,
        "GET",
        &format!("/entitlements/items/{}", head.items_hash),
        None,
    )
    .await;
    let list: fsip_protocol::EntitlementsItems = serde_json::from_slice(&list.body).unwrap();
    assert!(list.items.iter().all(|e| e.item.as_str() != space));
    assert_eq!(list.spaces.len(), 1);
    // Revocation → 403 `entitlement_revoked`.
    fsip_server::entitlements::end(
        &h.server.ctx,
        &dev.sub,
        &fsip_protocol::ItemId::new(space),
        fsip_protocol::EndedReason::Revoked,
    )
    .unwrap();
    let k = me(&c, &dev, "GET", &format!("/space-keys/{space}"), None).await;
    assert_eq!(k.status, 403);
    assert_eq!(k.fsip_code().as_deref(), Some("entitlement_revoked"));
    // Public files: no directory listing under `{pub}/sealed/`.
    let r = c
        .send("GET", &c.public("/sealed/"), &[], None)
        .await
        .unwrap();
    assert_eq!(r.status, 404);
}

#[tokio::test]
async fn members_area_only_with_sign_in() {
    let stores = Stores::in_memory();
    let h = common::start(stores.clone()).await;
    let members = h.dir().join("fsip/realms/members");
    std::fs::create_dir_all(members.join("catalog")).unwrap();
    let hex = "ab".repeat(32);
    std::fs::write(
        members.join(format!("catalog/{hex}.json")),
        b"{\"geheim\":1}",
    )
    .unwrap();
    std::fs::write(members.join("pointer.json"), b"{\"signed\":true}").unwrap();
    let c = h.client();
    let path = format!("/fsip/realms/members/catalog/{hex}.json");
    // Without a token: 401, also for unknown files and other areas.
    for p in [
        path.as_str(),
        "/fsip/realms/members/catalog/missing.json",
        "/fsip/realms/r-x/catalog/a.json",
        "/fsip/realms",
    ] {
        let r = c.send("GET", &c.url(p), &[], None).await.unwrap();
        assert_eq!(r.status, 401, "{p}");
    }
    let dev = Device::random().unwrap();
    let call = |p: String| {
        let c = &c;
        let dev = &dev;
        async move {
            let url = c.url(&p);
            let token = c.token(dev, &c.cfg.audience, true).unwrap();
            let proof = c.proof(dev, "GET", &url, &token).unwrap();
            let r = reqwest::Client::new()
                .get(&url)
                .header("authorization", format!("DPoP {token}"))
                .header("dpop", proof)
                .send()
                .await
                .unwrap();
            let cc = r
                .headers()
                .get("cache-control")
                .map(|v| v.to_str().unwrap().to_owned())
                .unwrap_or_default();
            (r.status().as_u16(), cc, r.bytes().await.unwrap().to_vec())
        }
    };
    let (s, cc, body) = call(path.clone()).await;
    assert_eq!(s, 200);
    assert!(
        cc.starts_with("private") && cc.contains("immutable"),
        "{cc}"
    );
    assert_eq!(body, b"{\"geheim\":1}");
    // Foreign area and unknown file: the same status.
    let (a, _, ab) = call("/fsip/realms/r-9f2c/catalog/x.json".into()).await;
    let (b, _, _) = call("/fsip/realms/members/catalog/missing.json".into()).await;
    assert_eq!((a, b), (404, 404));
    assert!(!String::from_utf8_lossy(&ab).contains("r-9f2c"));
    // Pointer via `{me}` and grant for the `grant` mode.
    let p = me(&c, &dev, "GET", "/realm-pointer", None).await;
    assert_eq!(p.status, 200);
    let g = me(&c, &dev, "POST", "/realm-grant", None).await;
    assert_eq!(g.status, 200, "{}", g.describe());
    let g: fsip_protocol::spaces::RealmGrant = serde_json::from_slice(&g.body).unwrap();
    g.validate().unwrap();
    let r = c
        .send("GET", &format!("{}?{}", c.url(&path), g.query), &[], None)
        .await
        .unwrap();
    assert_eq!(r.status, 200);
    // An area grant opens no chunks.
    let r = c
        .send(
            "GET",
            &format!("{}?{}", c.url(&format!("/fsip/chunks/{hex}")), g.query),
            &[],
            None,
        )
        .await
        .unwrap();
    assert_eq!(r.status, 403);
}

fn feedback_manifest(v: Value) -> fsip_protocol::feedback::FeedbackManifest {
    serde_json::from_value(v).unwrap()
}

#[tokio::test]
async fn reviews_comments_moderation_and_attacks() {
    let stores = Stores::in_memory();
    let mut limits = Limits::default();
    limits.set(Scope::Feedback, Limit::new(50, 50));
    limits.set(Scope::Reports, Limit::new(50, 50));
    let h = common::start_full(stores.clone(), None, None, Some(limits)).await;
    h.server.ctx.feedback.set(Some(feedback_manifest(json!({
        "rating": {"scale": "stars"}, "review_text": "optional", "post_comments": true,
        "replies": "publisher", "helpful": true, "verification": {"method": "accounts"},
    }))));
    h.server.ctx.feedback.set_public_items(Some(
        [common::PROTECTED.to_owned(), "de.indie.news".to_owned()]
            .into_iter()
            .collect(),
    ));
    let c = h.client();
    let anna = Device::random().unwrap();
    let ben = Device::random().unwrap();
    let item = common::PROTECTED;
    // Spoofing via user text: direction override, control characters, markup stay text.
    let evil = "Great\u{202E}gnp.exe <img src=x onerror=alert(1)> [click](javascript:alert(1)) https://evil.example \u{0007}";
    let r = me(&c, &anna, "PUT", &format!("/feedback/items/{item}/mine"),
        Some(json!({"rating": {"value": 4}, "title": "FSIP\u{200B} Security", "text": evil, "lang": "en"}))).await;
    assert_eq!(r.status, 200, "{}", r.describe());
    let mine: fsip_protocol::feedback::MyRating = serde_json::from_slice(&r.body).unwrap();
    let text = mine.text.unwrap();
    assert!(!text.contains('\u{202E}') && !text.contains('\u{0007}'));
    assert!(
        text.contains("<img"),
        "markup stays text (the client interprets nothing)"
    );
    assert_eq!(mine.title.as_deref(), Some("FSIP Security"));
    // Public list: no `sub`, no author key, no voters.
    let list = c
        .send(
            "GET",
            &c.public(&format!("/feedback/items/{item}/entries")),
            &[],
            None,
        )
        .await
        .unwrap();
    assert_eq!(list.status, 200, "{}", list.describe());
    let body = String::from_utf8_lossy(&list.body).into_owned();
    assert!(!body.contains(&anna.sub));
    let author_key = fsip_server::feedback::author_key(&h.server.ctx, &anna.sub).unwrap();
    assert!(!body.contains(&author_key));
    let l: fsip_protocol::feedback::EntryList = serde_json::from_slice(&list.body).unwrap();
    let entry = l.entries[0].clone();
    assert!(entry.author.as_ref().unwrap().name.starts_with("Player-"));
    // Other stores yield a different public ID (different secret): here only
    // that the ID does not consist of the `sub`.
    assert!(!entry.author.unwrap().id.contains(&anna.sub));
    // An item outside the public tree: like unknown.
    let hidden = c
        .send(
            "GET",
            &c.public("/feedback/items/de.indie.secret/entries"),
            &[],
            None,
        )
        .await
        .unwrap();
    let unknown = c
        .send(
            "GET",
            &c.public("/feedback/items/de.does.not.exist/entries"),
            &[],
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        (hidden.status, hidden.body.clone()),
        (unknown.status, unknown.body.clone())
    );
    // Extremely long text → 400 (never silently truncated), body > 16 KiB → 413, multipart → 415.
    let long = me(
        &c,
        &ben,
        "PUT",
        &format!("/feedback/items/{item}/mine"),
        Some(json!({"rating": {"value": 3}, "text": "x".repeat(4001)})),
    )
    .await;
    assert_eq!(long.status, 400);
    let big = me(
        &c,
        &ben,
        "PUT",
        &format!("/feedback/items/{item}/mine"),
        Some(json!({"rating": {"value": 3}, "text": "x".repeat(20_000)})),
    )
    .await;
    assert_eq!(big.status, 413);
    let url = c.me(&format!("/feedback/items/{item}/mine"));
    let tok = c.token(&ben, &c.cfg.audience, true).unwrap();
    let r = reqwest::Client::new()
        .put(&url)
        .header("FSIP-Version", "2027-01")
        .header("authorization", format!("DPoP {tok}"))
        .header("dpop", c.proof(&ben, "PUT", &url, &tok).unwrap())
        .header("content-type", "multipart/form-data; boundary=x")
        .body("--x\r\n\r\n--x--")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 415);
    // Writing without a token → 401.
    let r = c
        .send(
            "POST",
            &c.me("/feedback/posts/de.indie.news/p1/entries"),
            &[],
            Some(b"{\"text\":\"x\"}".to_vec()),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 401);
    // Comment and replies: `replies: publisher` → users may not reply.
    let r = me(
        &c,
        &ben,
        "POST",
        "/feedback/posts/de.indie.news/p1/entries",
        Some(json!({"text": "Nice devlog"})),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.describe());
    let comment: fsip_protocol::feedback::Entry = serde_json::from_slice(&r.body).unwrap();
    let r = me(
        &c,
        &anna,
        "POST",
        &format!("/feedback/entries/{}/replies", comment.id),
        Some(json!({"text": "me too"})),
    )
    .await;
    assert_eq!(r.status, 403);
    // The same text twice → rejected (spam without captcha).
    let r = me(
        &c,
        &ben,
        "POST",
        "/feedback/posts/de.indie.news/p1/entries",
        Some(json!({"text": "Nice devlog"})),
    )
    .await;
    assert_eq!(r.status, 400);
    // "Helpful": not one's own posts, others' once.
    let r = me(
        &c,
        &anna,
        "PUT",
        &format!("/feedback/entries/{}/helpful", entry.id),
        None,
    )
    .await;
    assert_eq!(r.status, 403);
    let r = me(
        &c,
        &ben,
        "PUT",
        &format!("/feedback/entries/{}/helpful", entry.id),
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    let r = me(
        &c,
        &ben,
        "PUT",
        &format!("/feedback/entries/{}/helpful", entry.id),
        None,
    )
    .await;
    assert_eq!(r.json().unwrap()["helpful"], 1);
    // The store's reply → notice without text to Anna.
    fsip_server::community::publisher_reply(
        &h.server.ctx,
        &entry.id,
        "Thanks, fixed in 1.2.1.",
        "Indie",
    )
    .unwrap();
    let n = me(&c, &anna, "GET", "/notices", None).await;
    assert_eq!(n.status, 200);
    let notices: Value = n.json().unwrap();
    let first = &notices["notices"][0];
    assert_eq!(first["type"], "feedback.publisher_reply");
    let keys: Vec<&String> = first.as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 4, "only id, type, created_at, ref: {keys:?}");
    // Decision without facts → rejected; with all fields → notice and list.
    let bad = fsip_protocol::feedback::DecisionRequest {
        action: "removed".into(),
        ground: "terms".into(),
        reference: "Rules §3".into(),
        facts: "  ".into(),
        source: None,
        until: None,
        automated_detection: false,
    };
    assert!(fsip_server::community::decide(&h.server.ctx, &entry.id, &bad).is_err());
    let good = fsip_protocol::feedback::DecisionRequest {
        facts: "Links to malware.".into(),
        ..bad
    };
    let d = fsip_server::community::decide(&h.server.ctx, &entry.id, &good).unwrap();
    let list = c
        .send(
            "GET",
            &c.public(&format!("/feedback/items/{item}/entries")),
            &[],
            None,
        )
        .await
        .unwrap();
    let l: fsip_protocol::feedback::EntryList = serde_json::from_slice(&list.body).unwrap();
    assert!(l.entries.iter().all(|e| e.id != entry.id), "removed");
    let decisions = me(&c, &anna, "GET", "/feedback/decisions", None).await;
    let dl: fsip_protocol::feedback::DecisionList =
        serde_json::from_slice(&decisions.body).unwrap();
    assert_eq!(dl.decisions[0].id, d.id);
    let r = me(
        &c,
        &anna,
        "POST",
        &format!("/feedback/decisions/{}/appeal", d.id),
        Some(json!({"text": "This was a joke."})),
    )
    .await;
    assert_eq!(r.status, 200);
    let back = fsip_server::community::resolve_appeal(
        &h.server.ctx,
        &d.id,
        "reversed",
        "Context makes it clear.",
    )
    .unwrap();
    assert_eq!(back.appeal.unwrap().state, "reversed");
    // Reports: unknown post → the same response shape as an existing one.
    let rep = |entry: &str| json!({"target": {"type": "entry", "entry": entry}, "reason": "spam", "explanation": "spam links"});
    let a = c
        .send(
            "POST",
            &c.public("/reports"),
            &[],
            Some(serde_json::to_vec(&rep(&entry.id)).unwrap()),
        )
        .await
        .unwrap();
    let b = c
        .send(
            "POST",
            &c.public("/reports"),
            &[],
            Some(serde_json::to_vec(&rep("e_gibtsnicht")).unwrap()),
        )
        .await
        .unwrap();
    assert_eq!(a.status, b.status);
    let ka: Vec<String> = a
        .json()
        .unwrap()
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let kb: Vec<String> = b
        .json()
        .unwrap()
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(ka, kb);
    // Erase removes everything.
    let r = me(&c, &anna, "POST", "/feedback/erase", None).await;
    assert_eq!(r.status, 200);
    let mine = me(&c, &anna, "GET", "/feedback/mine", None).await;
    let mine: fsip_protocol::feedback::MyFeedback = serde_json::from_slice(&mine.body).unwrap();
    assert!(mine.entries.is_empty());
}

#[tokio::test]
async fn flood_six_reviews_in_one_hour() {
    let stores = Stores::in_memory();
    let mut limits = Limits::default();
    limits.set(Scope::Feedback, Limit::new(50, 50));
    let h = common::start_full(stores.clone(), None, None, Some(limits)).await;
    h.server.ctx.feedback.set(Some(feedback_manifest(json!({
        "rating": {"scale": "binary"}, "review_text": "optional", "verification": {"method": "accounts"},
    }))));
    let c = h.client();
    let dev = Device::random().unwrap();
    let mut last = None;
    for i in 0..6 {
        let r = me(
            &c,
            &dev,
            "PUT",
            &format!("/feedback/items/de.item.n{i}/mine"),
            Some(json!({"rating": {"value": 1}, "text": format!("review number {i}")})),
        )
        .await;
        last = Some(r);
    }
    let r = last.unwrap();
    assert_eq!(r.status, 429, "{}", r.describe());
    let _ = base64::engine::general_purpose::STANDARD.encode(b"");
}
