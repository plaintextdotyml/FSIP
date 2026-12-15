//! FSIP links (spec §4 "Links", change 2027-01-J): no network before "Continue", flooding,
//! injection, differing and matching `sid`, no install from a link.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use fsip_client_core::ClientError;
use fsip_client_core::testkit::{TestStore, test_core};
use serde_json::json;

fn store(net: &std::path::Path) -> TestStore {
    let mut s = TestStore::new(net, "store.example");
    s.add_item("de.x.app", "App", &[("linux", "x64")], json!({}));
    s.add_release(
        "de.x.app",
        1,
        "1",
        &[("bin/app", b"#!/bin/sh\nexit 0\n".as_slice())],
        json!([]),
        None,
        None,
    );
    s.publish();
    s
}

fn reason(e: &ClientError) -> &'static str {
    match e {
        ClientError::Link { reason } => reason,
        other => panic!("not a link error: {other}"),
    }
}

#[tokio::test]
async fn no_network_before_continue_flood_and_injection() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let _s = store(&net);
    let (core, _) = test_core(&tmp.path().join("c"), &net, fsip_policy::Policy::default()).unwrap();
    let transport = core.transport();
    let before = transport.request_count();

    let plan = core
        .link_push("fsip://store.example/unlock#c1.ABCD-EFGH")
        .unwrap()
        .unwrap();
    assert_eq!(plan.host, "store.example");
    assert_eq!(plan.action, "unlock");
    assert!(plan.known.is_none());
    assert_eq!(plan.code.as_deref(), Some("ABCD-EFGH"));
    assert_eq!(
        transport.request_count(),
        before,
        "no network before \"Continue\""
    );
    assert!(core.servers().unwrap().is_empty());

    // Ten links in one second: one open, three waiting, the rest discarded.
    for i in 0..9 {
        let _ = core.link_push(&format!("fsip://s{i}.example/")).unwrap();
    }
    let cur = core.link_current().unwrap().unwrap();
    assert_eq!(cur.id, plan.id);
    assert_eq!(cur.waiting, 3);
    assert_eq!(core.links_dropped(), 6);
    assert_eq!(transport.request_count(), before);

    // Injection and broken links: rejected, without network, without a plan.
    for bad in [
        "fsip://user@store.example/",
        "fsip://store.example/item/a b",
        "fsip://store.example/unlock#c1.$(touch /tmp/x)",
        "fsip://store.example/unlock#c1.A\";rm",
        "fsip://store.example/unlock#s9.AAAA",
        "fsip://store.example/\u{202e}",
        "javascript:alert(1)",
        "fsip://store.example/unlock?redirect_uri=https://evil.example",
    ] {
        let e = core.link_push(bad).unwrap_err();
        assert_eq!(reason(&e), "invalid", "{bad}");
    }
    let e = core
        .link_push(&format!("fsip://store.example/{}", "a".repeat(1100)))
        .unwrap_err();
    assert_eq!(reason(&e), "invalid");
    // Local network only with policy (zone rule).
    let e = core.link_push("fsip://192.168.1.20/").unwrap_err();
    assert_eq!(reason(&e), "local");
    // Access areas (`s1.`): accepted as a plan, without network, the secret never appears
    // in the plan.
    let s1 = format!("fsip://store.example/unlock#s1.{}", "A".repeat(43));
    // (The queue is full here: the link is discarded, but not rejected.)
    assert!(core.link_push(&s1).is_ok());
    assert_eq!(transport.request_count(), before);

    // Closing: the next one moves up, secrets are gone.
    let next = core.link_close(&plan.id).unwrap().unwrap();
    assert_eq!(next.waiting, 2);
    assert!(next.code.is_none());
}

#[tokio::test]
async fn sid_differs_and_matches() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let s = store(&net);
    let (core, _) = test_core(&tmp.path().join("c"), &net, fsip_policy::Policy::default()).unwrap();
    let transport = core.transport();
    let real = s.server.server_id.to_string();
    let hex = real.trim_start_matches("sha256:");
    let wrong = format!("fsip://store.example/item/de.x.app?sid={}", "0".repeat(64));
    let plan = core.link_push(&wrong).unwrap().unwrap();
    let e = core.link_preview(&plan.id).await.unwrap_err();
    assert_eq!(reason(&e), "sid_mismatch");
    let e = core.link_add(&plan.id).await.unwrap_err();
    assert_eq!(reason(&e), "sid_mismatch");
    assert!(core.servers().unwrap().is_empty(), "nothing registered");
    core.link_close(&plan.id).unwrap();

    let ok = format!("fsip://store.example/item/de.x.app?sid={hex}");
    let plan = core.link_push(&ok).unwrap().unwrap();
    let preview = core.link_preview(&plan.id).await.unwrap();
    assert_eq!(preview.id, real);
    assert!(core.servers().unwrap().is_empty(), "preview stores nothing");
    assert!(transport.request_count() > 0);
    let added = core.link_add(&plan.id).await.unwrap();
    assert_eq!(added.id, real);
    // A matching `sid` is not a confirmation (spec §4 "First contact" no. 3).
    assert_eq!(added.badge, preview.badge);
    assert_ne!(added.badge, "confirmed");
    // A link with action `item` installs nothing.
    assert!(core.library().await.unwrap().is_empty());
    assert!(core.downloads().jobs.is_empty());
    // Known store: the plan names it, `sid` is still checked.
    core.link_close(&plan.id).unwrap();
    let known = core.link_push(&wrong).unwrap().unwrap();
    assert_eq!(known.known.as_deref(), Some(real.as_str()));
    assert_eq!(
        reason(&core.link_add(&known.id).await.unwrap_err()),
        "sid_mismatch"
    );
}
