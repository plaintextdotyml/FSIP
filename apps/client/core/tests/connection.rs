//! "Store only while connected" (a decision of the reference client): store, search and
//! product page need a freshly verified timestamp; the library stays fully usable
//! offline.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use fsip_client_core::ClientError;
use fsip_client_core::connection::{ConnectionFailure, ConnectionStatus, RECENT_SECS};
use fsip_client_core::error::{UiError, UiErrorDetail};
use fsip_client_core::install::{InstallOptions, SaveChoice};
use fsip_client_core::testkit::{TestStore, test_core};
use fsip_protocol::ServerId;
use serde_json::json;

const APP: &[u8] = b"#!/bin/sh\nexit 0\n";

fn store(net: &std::path::Path) -> TestStore {
    let mut s = TestStore::new(net, "store.example");
    s.add_item("de.x.app", "App", &[("linux", "x64")], json!({}));
    s.add_release(
        "de.x.app",
        1,
        "1.0",
        &[("bin/app", APP)],
        json!([]),
        None,
        None,
    );
    s.publish();
    s
}

fn not_connected(e: &ClientError) -> ConnectionFailure {
    match e {
        ClientError::NotConnected { reason, .. } => *reason,
        other => panic!("instead of NotConnected: {other}"),
    }
}

#[tokio::test]
async fn store_only_with_fresh_timestamp() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let mut s = store(&net);
    let (core, _) = test_core(&tmp.path().join("c"), &net, fsip_policy::Policy::default()).unwrap();
    let id: ServerId = core
        .add_server("store.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    // With a connection: the store opens, a new snapshot is synced along the way.
    let v = core.store_view(&id, false).await.unwrap();
    assert!(!v.source.offline);
    assert_eq!(
        core.servers().unwrap()[0].connection,
        ConnectionStatus::Connected
    );
    core.install(&id, "de.x.app", &InstallOptions::default())
        .await
        .unwrap();

    // Server switched off: no store from the cache.
    core.transport().set_offline(true);
    let e = core.store_view(&id, false).await.unwrap_err();
    assert_eq!(not_connected(&e), ConnectionFailure::Network);
    assert_eq!(e.code(), "not_connected");
    let ui = UiError::from(e);
    assert!(matches!(
        ui.detail.as_deref(),
        Some(UiErrorDetail::NotConnected {
            reason: ConnectionFailure::Network,
            ..
        })
    ));
    let s0 = &core.servers().unwrap()[0];
    assert_eq!(s0.connection, ConnectionStatus::Unreachable);
    assert!(s0.last_connected.is_some());
    // Search and product page likewise (after the failed check nothing counts as "recent").
    assert_eq!(
        not_connected(&core.search(&id, "", None, false).await.unwrap_err()),
        ConnectionFailure::Network
    );
    assert_eq!(
        not_connected(&core.product(&id, "de.x.app").await.unwrap_err()),
        ConnectionFailure::Network
    );

    // The library stays fully usable offline; product page from the library: local details only.
    let lib = core.library().await.unwrap();
    assert_eq!(lib.len(), 1);
    let iv = core.installed_view(&id, "de.x.app").unwrap();
    assert_eq!((iv.name.as_str(), iv.version.as_str()), ("App", "1.0"));
    assert!(iv.install_dir.ends_with("de.x.app") || !iv.install_dir.is_empty());
    assert!(
        iv.changelog
            .iter()
            .any(|b| b.text.as_deref() == Some("Version 1.0")),
        "{:?}",
        iv.changelog
    );
    core.launch(&id, "de.x.app", None, true, false)
        .await
        .unwrap();
    for _ in 0..200 {
        if !core.poll_processes().await.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    // 5xx on the timestamp: not connected either.
    core.transport().set_offline(false);
    core.transport()
        .set_status("/fsip/pub/timestamp.json", Some(503));
    assert_eq!(
        not_connected(&core.store_view(&id, false).await.unwrap_err()),
        ConnectionFailure::Server
    );
    core.transport()
        .set_status("/fsip/pub/timestamp.json", None);

    // Tampered timestamp (signature invalid, but known keys are not missing):
    // not connected, no old state.
    let good = s.timestamp_file();
    let mut bad = good.clone();
    let n = bad.len() / 2;
    bad[n] = if bad[n] == b'A' { b'B' } else { b'A' };
    s.write("fsip/pub/timestamp.json", &bad);
    assert_eq!(
        not_connected(&core.store_view(&id, false).await.unwrap_err()),
        ConnectionFailure::Signature
    );
    assert_ne!(core.servers().unwrap()[0].badge, "alarm");
    s.write("fsip/pub/timestamp.json", &good);

    // Connected again: the store opens, a new snapshot is adopted along the way.
    s.add_item("de.x.two", "Two", &[("linux", "x64")], json!({}));
    s.publish();
    let v = core.store_view(&id, false).await.unwrap();
    assert!(!v.source.offline);
    assert!(
        v.tabs
            .iter()
            .flat_map(|t| &t.blocks)
            .flat_map(|b| &b.items)
            .any(|c| c.item_id == "de.x.two")
    );
    // Shortly afterwards the last check is enough for search and product page …
    core.transport().set_offline(true);
    assert_eq!(core.search(&id, "two", None, false).await.unwrap().len(), 1);
    // … but no longer after RECENT_SECS.
    core.clock().advance(RECENT_SECS + 1);
    assert!(core.search(&id, "two", None, false).await.is_err());
    // Uninstalling works offline.
    core.uninstall(&id, "de.x.app", SaveChoice::Delete)
        .await
        .unwrap();
}

/// Connection model (change 2027-01-J1): "Connected" only for the open store;
/// after leaving it is "Idle", even if the last check in the foreground
/// failed. Locked stores stay visibly locked everywhere.
#[tokio::test]
async fn only_the_open_store_is_connected() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let _s = store(&net);
    let (core, _) = test_core(&tmp.path().join("c"), &net, fsip_policy::Policy::default()).unwrap();
    let id: ServerId = core
        .add_server("store.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    let state = |core: &fsip_client_core::ClientCore<_>| core.servers().unwrap()[0].connection;
    core.enter_store(Some(id));
    core.store_view(&id, false).await.unwrap();
    assert_eq!(state(&core), ConnectionStatus::Connected);
    assert_eq!(core.entered_store(), Some(id));
    core.enter_store(None);
    assert_eq!(state(&core), ConnectionStatus::Idle);
    // Foreground error, then leave: no "Not reachable" for a dormant store.
    core.enter_store(Some(id));
    core.transport().set_offline(true);
    let _ = core.store_view(&id, false).await.unwrap_err();
    assert_eq!(state(&core), ConnectionStatus::Unreachable);
    core.enter_store(None);
    assert_eq!(state(&core), ConnectionStatus::Idle);
}
