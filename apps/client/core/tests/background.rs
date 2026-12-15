//! Background contact per server (decision 3): dormant servers get no
//! request, interval 6 hours, per-server switch, new servers without a restart.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use fsip_client_core::background::ContactClass;
use fsip_client_core::install::InstallOptions;
use fsip_client_core::testkit::{TestStore, test_core};
use fsip_protocol::ServerId;
use serde_json::json;

const HOUR: i64 = 3600;

#[tokio::test]
async fn dormant_background_and_interval() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let mut s = TestStore::new(&net, "store.example");
    s.timestamp_validity = 30 * 86_400;
    s.add_item("de.x.app", "App", &[("linux", "x64")], json!({}));
    s.add_release(
        "de.x.app",
        1,
        "1.0",
        &[("bin/app", b"#!/bin/sh\nexit 0\n")],
        json!([]),
        None,
        None,
    );
    s.publish();
    let (core, _) = test_core(&tmp.path().join("c"), &net, fsip_policy::Policy::default()).unwrap();
    let id: ServerId = core
        .add_server("store.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core.sync(&id).await.unwrap();

    // Without installed content: dormant, zero requests in 24 simulated hours.
    assert_eq!(core.background_plan(&id, None).class, ContactClass::Dormant);
    let before = core.transport().request_count();
    assert!(core.background_tick(None, true).await.is_empty());
    for _ in 0..24 {
        core.clock().advance(HOUR);
        assert!(core.background_tick(None, false).await.is_empty());
    }
    assert_eq!(core.transport().request_count(), before);

    // With installed content: once after start, then every ~6 hours.
    core.install(&id, "de.x.app", &InstallOptions::default())
        .await
        .unwrap();
    let plan = core.background_plan(&id, None);
    assert_eq!(plan.class, ContactClass::Background);
    assert_eq!(plan.interval_seconds, 6 * 3600);
    assert_eq!(core.background_tick(None, true).await.len(), 1);
    let after_first = core.transport().request_count();
    assert!(after_first > before);
    core.clock().advance(5 * HOUR);
    assert!(core.background_tick(None, false).await.is_empty());
    assert_eq!(core.transport().request_count(), after_first);
    core.clock().advance(2 * HOUR);
    assert_eq!(core.background_tick(None, false).await.len(), 1);
    // The entered store is not polled in the background (its own polling).
    assert_eq!(
        core.background_plan(&id, Some(&id)).class,
        ContactClass::Entered
    );
    core.clock().advance(7 * HOUR);
    assert!(core.background_tick(Some(&id), false).await.is_empty());

    // Background updates off: zero requests.
    core.set_background_updates(&id, false).unwrap();
    let n = core.transport().request_count();
    for _ in 0..24 {
        core.clock().advance(HOUR);
        assert!(core.background_tick(None, false).await.is_empty());
    }
    assert_eq!(core.transport().request_count(), n);
    assert_eq!(core.background_plan(&id, None).class, ContactClass::Dormant);
    let lib = core.library().await.unwrap();
    assert_eq!(
        lib[0].access.pause_reason,
        Some(fsip_client_core::access::PauseReason::BackgroundOff)
    );
    let summary = core.servers().unwrap().remove(0);
    assert!(!summary.background_updates);

    // A newly added server is in the schedule without a restart.
    let mut s2 = TestStore::new(&net, "two.example");
    s2.timestamp_validity = 30 * 86_400;
    s2.add_item("de.y.app", "Y", &[("linux", "x64")], json!({}));
    s2.add_release(
        "de.y.app",
        1,
        "1.0",
        &[("bin/y", b"#!/bin/sh\nexit 0\n")],
        json!([]),
        None,
        None,
    );
    s2.publish();
    let id2: ServerId = core
        .add_server("two.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core.sync(&id2).await.unwrap();
    core.install(&id2, "de.y.app", &InstallOptions::default())
        .await
        .unwrap();
    let ev = core.background_tick(None, false).await;
    assert_eq!(ev.len(), 1, "{ev:?}");
}
