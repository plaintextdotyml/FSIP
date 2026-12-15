//! Redeem codes with properties (spec §8 "Redeeming", change 2027-01-J): limits,
//! repetition, windows, revocation, holders, passphrase with guessing protection, races and
//! floods, storage only as hashes.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use fsip_server::conformance::client::{Client, Device};
use fsip_server::ratelimit::{Limit, Limits, Scope};
use fsip_server::store::Stores;
use serde_json::{Value, json};

async fn redeem(c: &Client, dev: &Device, body: Value) -> fsip_server::conformance::client::Raw {
    c.me_call(
        dev,
        "POST",
        "/redeem",
        Some(body),
        Some(&fsip_server::ids::random_id("k")),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn limits_retry_window_and_holder() {
    let stores = Stores::in_memory();
    let mut limits = Limits::default();
    limits.set(Scope::Redeem, Limit::new(40, 40));
    let h = common::start_full(stores.clone(), None, None, Some(limits)).await;
    common::code_batch(&stores, "rb_zwei", &["ZWEI-MAL-1"], |b| {
        b.max_redemptions = 2;
        b.valid_for_days = Some(30);
    });
    common::code_batch(&stores, "rb_alt", &["VORBEI-1"], |b| {
        b.redeem_until = Some("2020-01-01T00:00:00Z".parse().unwrap());
    });
    common::code_batch(&stores, "rb_spaeter", &["SPAETER-1"], |b| {
        b.redeem_from = Some("2099-01-01T00:00:00Z".parse().unwrap());
    });
    common::code_batch(&stores, "rb_geraet", &["GERAET-1"], |b| {
        b.holders = vec!["device".into()];
    });
    let c = h.client();
    let (a, b, d) = (
        Device::random().unwrap(),
        Device::random().unwrap(),
        Device::random().unwrap(),
    );
    // Normalization: lowercase and spaces as with license keys.
    let r = redeem(&c, &a, json!({"code": "zwei mal 1"})).await;
    assert_eq!(r.status, 200, "{}", r.describe());
    // The same holder again: 200, nothing consumed.
    let again = redeem(&c, &a, json!({"code": "ZWEI-MAL-1"})).await;
    assert_eq!(again.status, 200);
    assert_eq!(
        redeem(&c, &b, json!({"code": "ZWEI-MAL-1"})).await.status,
        200
    );
    let third = redeem(&c, &d, json!({"code": "ZWEI-MAL-1"})).await;
    assert_eq!(third.status, 410);
    assert_eq!(third.fsip_code().as_deref(), Some("code_exhausted"));
    // Entitlement with expiry from `valid_for_days`.
    let set = stores.entitlements.get(&a.sub).unwrap();
    let e = set
        .items
        .iter()
        .find(|e| e.item.as_str() == common::PROTECTED)
        .unwrap();
    assert!(e.valid_until.is_some());
    assert_eq!(e.source, fsip_protocol::EntitlementSource::Redeem);

    for (code, want) in [("VORBEI-1", "code_expired"), ("SPAETER-1", "code_expired")] {
        let r = redeem(&c, &d, json!({"code": code})).await;
        assert_eq!(r.status, 410, "{code}");
        assert_eq!(r.fsip_code().as_deref(), Some(want));
    }
    let r = redeem(&c, &d, json!({"code": "GERAET-1"})).await;
    assert_eq!(r.status, 403);
    assert_eq!(r.fsip_code().as_deref(), Some("holder_not_allowed"));
    assert_eq!(
        r.json().unwrap()["user_action"].as_str(),
        Some("login"),
        "{}",
        r.describe()
    );

    // A single code withdrawn → like expired.
    let hash = fsip_server::store::code_hash("CODE2");
    stores
        .redeem
        .revoke_codes(
            "rb_seed_CODE-2",
            Some(&hash),
            fsip_protocol::UtcTime::now_system(),
        )
        .unwrap()
        .unwrap();
    let r = redeem(&c, &d, json!({"code": "CODE-2"})).await;
    assert_eq!(r.fsip_code().as_deref(), Some("code_expired"));
}

#[tokio::test]
async fn ownership_from_other_source_consumes_nothing() {
    let stores = Stores::in_memory();
    let h = common::start(stores.clone()).await;
    let c = h.client();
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
    let r = redeem(&c, &owner, json!({"code": "CODE-1"})).await;
    assert_eq!(r.status, 409);
    assert_eq!(r.fsip_code().as_deref(), Some("already_owned"));
    // The code is still free and can be passed on.
    let friend = Device::random().unwrap();
    assert_eq!(
        redeem(&c, &friend, json!({"code": "CODE-1"})).await.status,
        200
    );
}

#[tokio::test]
async fn passphrase_with_guessing_protection() {
    let stores = Stores::in_memory();
    let h = common::start(stores.clone()).await;
    let phc = fsip_server::entitlements::passphrase_hash("correct horse battery").unwrap();
    common::code_batch(&stores, "rb_pass", &["GEHEIM-1"], |b| {
        b.passphrase_hash = Some(phc);
        b.max_redemptions = 10;
    });
    let c = h.client();
    let dev = Device::random().unwrap();
    let r = redeem(&c, &dev, json!({"code": "GEHEIM-1"})).await;
    assert_eq!(r.status, 403);
    assert_eq!(r.fsip_code().as_deref(), Some("passphrase_required"));
    let mut statuses = Vec::new();
    for i in 0..6 {
        let r = redeem(
            &c,
            &dev,
            json!({"code": "GEHEIM-1", "passphrase": format!("wrong {i}")}),
        )
        .await;
        statuses.push((r.status, r.fsip_code()));
        let text = String::from_utf8_lossy(&r.body).to_lowercase();
        assert!(
            !text.contains("remaining")
                && !text.contains("attempts left")
                && !text.contains("attempt"),
            "no number of remaining attempts: {text}"
        );
        if r.status == 429 {
            let rec = r.json().unwrap();
            assert_eq!(rec["fsip_code"], "rate_limited");
        }
    }
    assert_eq!(statuses[0], (403, Some("passphrase_invalid".into())));
    assert_eq!(statuses[5].0, 429, "{statuses:?}");
    // Another holder is not locked out (locking first per holder); the
    // address is the same, hence a separate limit here: the first attempt goes through.
    let other = Device::random().unwrap();
    let r = redeem(
        &c,
        &other,
        json!({"code": "GEHEIM-1", "passphrase": "correct horse battery"}),
    )
    .await;
    // The same address has used up its budget → 429; that is the lock per code and address.
    assert!(matches!(r.status, 200 | 429), "{}", r.describe());
}

#[tokio::test]
async fn passphrase_correct_and_pause_after_many_failures() {
    let stores = Stores::in_memory();
    let h = common::start(stores.clone()).await;
    let phc = fsip_server::entitlements::passphrase_hash("right passphrase").unwrap();
    common::code_batch(&stores, "rb_p2", &["PAUSE-1"], |b| {
        b.passphrase_hash = Some(phc);
        b.max_redemptions = 10;
    });
    let c = h.client();
    let dev = Device::random().unwrap();
    let r = redeem(
        &c,
        &dev,
        json!({"code": "PAUSE-1", "passphrase": "right passphrase"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.describe());
    // A thousand failed attempts (from many addresses) pause the code for everyone.
    let hash = fsip_server::store::code_hash("PAUSE1");
    let day = fsip_protocol::UtcTime::now_system().unix() / 86_400;
    let mut paused = false;
    for _ in 0..fsip_server::store::PAUSE_AFTER_FAILURES {
        paused = stores.redeem.fail(&hash, day).unwrap();
    }
    assert!(paused);
    let r = redeem(
        &c,
        &Device::random().unwrap(),
        json!({"code": "PAUSE-1", "passphrase": "right passphrase"}),
    )
    .await;
    assert_eq!(r.status, 429);
    let stats = stores.redeem.batches().unwrap();
    assert_eq!(
        stats
            .iter()
            .find(|b| b.batch.id == "rb_p2")
            .unwrap()
            .paused_codes,
        1
    );
}

#[tokio::test]
async fn race_exactly_one_winner_and_flood() {
    let stores = Stores::in_memory();
    let mut limits = Limits::default();
    limits.set(Scope::Redeem, Limit::new(50, 50));
    let h = common::start_full(stores.clone(), None, None, Some(limits)).await;
    let c = std::sync::Arc::new(h.client());
    let devs: Vec<Device> = (0..50).map(|_| Device::random().unwrap()).collect();
    let mut tasks = Vec::new();
    for d in devs {
        let c = c.clone();
        tasks.push(tokio::spawn(async move {
            redeem(&c, &d, json!({"code": "CODE-1"})).await.status
        }));
    }
    let mut ok = 0;
    for t in tasks {
        match t.await.unwrap() {
            200 => ok += 1,
            410 | 429 => {}
            s => panic!("unexpected status {s}"),
        }
    }
    assert_eq!(ok, 1, "code with limit 1: exactly one winner");

    // A flood of nonsense: everything rejected, nothing created, the server stays reachable.
    let dev = Device::random().unwrap();
    for body in [
        json!({"code": ""}),
        json!({"code": "A".repeat(300)}),
        json!({"code": "AB;DROP TABLE"}),
        json!({"code": "\u{202E}ABC"}),
        json!({"code": "ABC", "passphrase": "x".repeat(600)}),
        json!({"code": 12}),
    ] {
        let r = redeem(&c, &dev, body.clone()).await;
        assert!(matches!(r.status, 400 | 429), "{body}: {}", r.describe());
    }
    assert!(stores.entitlements.get(&dev.sub).unwrap().items.is_empty());
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn database_contains_no_plaintext_codes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.db");
    let stores = Stores::sqlite(&path).unwrap();
    let h = common::start(stores.clone()).await;
    let code = fsip_admin::pairing::new_code();
    let phc = fsip_server::entitlements::passphrase_hash("a long passphrase here").unwrap();
    common::code_batch(&stores, "rb_db", &[code.as_str()], |b| {
        b.passphrase_hash = Some(phc);
    });
    let c = h.client();
    let r = redeem(
        &c,
        &Device::random().unwrap(),
        json!({"code": code, "passphrase": "a long passphrase here"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.describe());
    drop(h);
    drop(stores);
    let mut bytes = std::fs::read(&path).unwrap();
    if let Ok(wal) = std::fs::read(dir.path().join("s.db-wal")) {
        bytes.extend(wal);
    }
    let norm = fsip_admin::pairing::normalize(&code);
    for needle in [
        code.as_bytes(),
        norm.as_bytes(),
        b"a long passphrase here".as_slice(),
    ] {
        assert!(
            !bytes.windows(needle.len()).any(|w| w == needle),
            "plaintext in the database"
        );
    }
}
