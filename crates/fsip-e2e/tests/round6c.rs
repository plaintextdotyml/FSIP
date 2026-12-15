//! Round 6.5/6.6/6.8 and realms@1 end to end: `fsip` → `fsip-serverd` → client core.
//!
//! * `members`: invisible when signed out, its own section after sign-in; signing out
//!   deletes area data (no name in the database).
//! * `device@1`: code "only on this device" without an account, the entitlement works for downloads,
//!   transfer to the account, "Delete device access".
//! * `spaces@1` level "server": a code opens an area, keys via `{me}/space-keys`.
//! * `feedback@1` level 2: review with text, comment, report, decision, notice.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;
#[path = "common/issuer.rs"]
mod issuer;

use std::sync::Arc;

use common::*;
use fsip_cli::access::{self, Tier};
use fsip_client_core::clock::CoreClock;
use fsip_client_core::net::http::HttpTransport;
use fsip_client_core::testkit::test_core_with;
use fsip_protocol::{ItemId, ServerId};
use fsip_server::store::codes::{CodeBatch, CodeGrant, code_hash};

const PUBLIC: &str = "de.e2e.public";
const MEMBER: &str = "de.e2e.memberonly";
const BONUS: &str = "de.e2e.patronbonus";
const DEVICEAPP: &str = "de.e2e.deviceapp";
const CUSTOMER: &str = "customer-6c";

fn batch(id: &str, items: &[&str], spaces: &[String], holders: &[&str]) -> CodeBatch {
    CodeBatch {
        id: id.into(),
        label: id.into(),
        created_at: "2026-01-01T00:00:00Z".parse().unwrap(),
        items: items
            .iter()
            .map(|i| CodeGrant {
                item: ItemId::new(*i),
                grant: vec![fsip_protocol::Grant::Download],
            })
            .collect(),
        spaces: spaces.to_vec(),
        count: 1,
        max_redemptions: 5,
        holders: holders.iter().map(|h| (*h).to_owned()).collect(),
        redeem_from: None,
        redeem_until: None,
        valid_until: None,
        valid_for_days: None,
        passphrase_hash: None,
        transferable: true,
        on_revoke: None,
        revoked_at: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn areas_devices_and_texts_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let (store_l, base) = listener().await;
    let (as_l, issuer) = listener().await;
    let mut d = dynamic(&issuer);
    for p in ["redeem", "device", "feedback", "reports", "notices"] {
        d.profiles.insert(p.into(), 1);
    }
    let p = new_project(tmp.path(), base.trim_start_matches("http://"), Some(d));
    add_item(&p, PUBLIC, None);
    add_item(&p, MEMBER, None);
    add_item(&p, BONUS, None);
    add_item(&p, DEVICEAPP, Some("purchase"));
    let build = tmp.path().join("dev");
    write(&build, "bin/app", b"#!/bin/sh\necho device\n");
    release(&p, DEVICEAPP, "1.0.0", &build, true);
    access::place(&p, &ItemId::new(MEMBER), Some("members")).unwrap();
    let sp = access::create(&p, "patrons", "Patrons", Tier::Server, &mut pw()).unwrap();
    access::place(&p, &ItemId::new(BONUS), Some("patrons")).unwrap();
    fsip_cli::feedback::save(
        &p,
        Some(
            &serde_json::from_value(serde_json::json!({
                "rating": {"scale": "stars"}, "review_text": "optional", "post_comments": true,
                "replies": "publisher", "helpful": true, "verification": {"method": "accounts"}
            }))
            .unwrap(),
        ),
    )
    .unwrap();
    let out = tmp.path().join("www");
    publish(&p, &out);
    let keys = export_keys(&p, tmp.path(), &[DEVICEAPP]);
    let cfg = daemon_toml(tmp.path(), &base, &out, &issuer, &keys, None);
    let srv = start(store_l, &base, &cfg).await;
    let asrv = issuer::start(as_l, &issuer, &base, CUSTOMER);
    // Area keys of level "server" and codes (as via admin@1).
    let sec = access::load_secrets(&p, &sp.id, &mut pw()).unwrap();
    let ek: Vec<_> = sec
        .keys
        .iter()
        .map(|(e, k)| fsip_protocol::spaces::EpochKey {
            epoch: *e,
            key: k.clone(),
        })
        .collect();
    fsip_server::spaces::put_keys(&srv.server.ctx, &sp.id, &ek).unwrap();
    let stores = &srv.server.ctx.stores;
    stores
        .redeem
        .add_batch(
            &batch("rb_dev", &[DEVICEAPP], &[], &["device", "account"]),
            &[code_hash("GERAETCODE1")],
        )
        .unwrap();
    stores
        .redeem
        .add_batch(
            &batch("rb_sp", &[], std::slice::from_ref(&sp.id), &["account"]),
            &[code_hash("PATRONCODE1")],
        )
        .unwrap();

    let policy =
        fsip_policy::Policy::from_json(br#"{"network": {"allow_http_private": true}}"#).unwrap();
    let transport = HttpTransport::new(Arc::new(policy.clone()), "fsip-e2e/0").unwrap();
    let client_dir = tmp.path().join("client");
    let (core, _runner) = test_core_with(
        &client_dir,
        transport,
        policy,
        CoreClock::System,
        Box::new(issuer::AutoLoginBrowser(asrv.clone())),
    )
    .unwrap();
    let id: ServerId = core.add_server(&base).await.unwrap().id.parse().unwrap();
    core.sync(&id).await.unwrap();
    let v = core.store_view(&id, false).await.unwrap();
    assert!(v.unlocked.is_empty(), "signed out: no members");

    // device@1 without an account.
    assert!(core.device_view(&id).unwrap().supported);
    let got = core.device_redeem(&id, "geraetcode1", None).await.unwrap();
    assert_eq!(got, vec![DEVICEAPP.to_owned()]);
    assert_eq!(core.device_view(&id).unwrap().count, 1);

    // Sign in: members appears as its own section.
    core.login(&id, false).await.unwrap();
    core.sync(&id).await.unwrap();
    let v = core.store_view(&id, false).await.unwrap();
    let m = v
        .unlocked
        .iter()
        .find(|s| s.kind == "members")
        .expect("members");
    assert!(m.items.iter().any(|c| c.item_id == MEMBER));
    assert!(
        v.tabs
            .iter()
            .flat_map(|t| &t.blocks)
            .flat_map(|b| &b.items)
            .all(|c| c.item_id != MEMBER)
    );
    assert!(core.product(&id, MEMBER).await.is_ok());

    // Area via a code on the account (level "server").
    let r = core.redeem(&id, "PATRONCODE1", None).await.unwrap();
    let _ = r;
    let v = core.store_view(&id, false).await.unwrap();
    let s = v.unlocked.iter().find(|s| s.kind == "space").expect("area");
    assert_eq!(s.title, "Patrons");
    assert!(s.items.iter().any(|c| c.item_id == BONUS));

    // Transfer device → account.
    let moved = core.device_transfer(&id).await.unwrap();
    assert_eq!(moved, 1);
    assert_eq!(core.device_view(&id).unwrap().count, 0);

    // Feedback level 2: review with text, list, report.
    let cfg = core.community_config(&id).unwrap();
    assert_eq!(cfg.review_text, "optional");
    assert!(cfg.can_write);
    core.feedback_review(
        &id,
        PUBLIC,
        5,
        "Great",
        "Works \u{202E}well https://x.example",
    )
    .await
    .unwrap();
    let list = core
        .feedback_entries(&id, &format!("item:{PUBLIC}"), None, None)
        .await
        .unwrap();
    assert_eq!(list.entries.len(), 1);
    assert!(!list.entries[0].text.contains('\u{202E}'));
    assert!(list.entries[0].author_name.starts_with("Player-"));
    let rid = core
        .feedback_report(
            &id,
            &format!("entry:{}", list.entries[0].id),
            "spam",
            "test",
            None,
            None,
        )
        .await
        .unwrap();
    assert!(rid.starts_with("rep_"));
    let c = core.feedback_comment(&id, PUBLIC, "p1", "First").await;
    assert!(c.is_ok(), "{c:?}");

    // Sign out: members and areas obtained via the account are gone, no names in the DB.
    core.logout(&id).await.unwrap();
    core.sync(&id).await.unwrap();
    let v = core.store_view(&id, false).await.unwrap();
    assert!(v.unlocked.is_empty(), "{:?}", v.unlocked);
    drop(core);
    for f in walk(&client_dir) {
        let bytes = std::fs::read(&f).unwrap_or_default();
        for needle in [MEMBER, BONUS, "Name de.e2e.memberonly"] {
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle.as_bytes()),
                "{needle} in {}",
                f.display()
            );
        }
    }
    drop(srv);
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}
