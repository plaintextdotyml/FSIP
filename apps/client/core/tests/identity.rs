//! Removing and re-adding a server (TOFU, spec §4): a new server ID after
//! removal is not an alarm but a question to the user; as long as the server is in the
//! list or managed by policy, it stays an alarm.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::path::Path;

use fsip_client_core::ClientCore;
use fsip_client_core::ClientError;
use fsip_client_core::connection::ConnectionStatus;
use fsip_client_core::error::{UiError, UiErrorDetail};
use fsip_client_core::install::InstallOptions;
use fsip_client_core::net::dir::DirTransport;
use fsip_client_core::servers::AddServerOptions;
use fsip_client_core::testkit::{TestStore, test_core};
use fsip_protocol::ServerId;
use serde_json::json;

const APP: &[u8] = b"#!/bin/sh\nexit 0\n";
const ACCEPT: AddServerOptions = AddServerOptions {
    accept_new_identity: true,
    expected_server_id: None,
    preview: false,
};

/// Builds the store under `net` (always with new keys, hence a new server ID).
fn store(net: &Path) -> TestStore {
    if net.exists() {
        std::fs::remove_dir_all(net).unwrap();
    }
    let mut s = TestStore::new(net, "store.example");
    s.add_item("de.x.app", "App", &[("linux", "x64")], json!({}));
    s.add_release(
        "de.x.app",
        1,
        "1",
        &[("bin/app", APP)],
        json!([]),
        None,
        None,
    );
    s.publish();
    s
}

fn core(base: &Path, net: &Path, policy: fsip_policy::Policy) -> ClientCore<DirTransport> {
    test_core(base, net, policy).unwrap().0
}

async fn add(core: &ClientCore<DirTransport>) -> ServerId {
    core.add_server("store.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap()
}

#[tokio::test]
async fn remove_and_same_id_is_normal() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let _s = store(&net);
    let core = core(&tmp.path().join("c"), &net, fsip_policy::Policy::default());
    let id = add(&core).await;
    core.confirm_server(&id).unwrap();
    core.remove_server(&id, false).unwrap();
    assert!(core.servers().unwrap().is_empty());
    let again = core.add_server("store.example").await.unwrap();
    assert_eq!(again.id, id.to_string());
    // The earlier confirmation still applies (same ID).
    assert_eq!(again.badge, "confirmed");
}

#[tokio::test]
async fn remove_and_new_id_asks_the_user() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let _s = store(&net);
    let core = core(&tmp.path().join("c"), &net, fsip_policy::Policy::default());
    let old = add(&core).await;
    core.confirm_server(&old).unwrap();
    core.sync(&old).await.unwrap();
    core.install(&old, "de.x.app", &InstallOptions::default())
        .await
        .unwrap();
    core.remove_server(&old, false).unwrap();
    // Installed content stays.
    assert_eq!(core.library().await.unwrap().len(), 1);

    // The operator rebuilds the store with new keys.
    let s2 = store(&net);
    let e = core.add_server("store.example").await.unwrap_err();
    let ClientError::IdentityChangedSinceRemoval {
        origin,
        previous,
        presented,
    } = &e
    else {
        panic!("{e}");
    };
    assert_eq!(origin, "https://store.example");
    assert_eq!(*previous, old);
    assert_eq!(*presented, s2.server.server_id);
    assert_eq!(e.code(), "identity_changed");
    assert!(!e.to_string().contains("ALARM"), "{e}");
    // The UI gets both IDs in full.
    let ui = UiError::from(e);
    assert_eq!(
        ui.detail.as_deref(),
        Some(&UiErrorDetail::IdentityChanged {
            origin: "https://store.example".into(),
            previous: old.to_string(),
            presented: s2.server.server_id.to_string(),
        })
    );
    assert!(core.servers().unwrap().is_empty());

    // "Add as a new server": new ID, unconfirmed; then confirm as usual.
    let sum = core.add_server_with("store.example", ACCEPT).await.unwrap();
    assert_eq!(sum.id, s2.server.server_id.to_string());
    assert_eq!(sum.badge, "unconfirmed");
    let new_id: ServerId = sum.id.parse().unwrap();
    // From now on the new ID is remembered: adding again without a prompt.
    core.remove_server(&new_id, false).unwrap();
    assert_eq!(core.add_server("store.example").await.unwrap().id, sum.id);
    core.confirm_server(&new_id).unwrap();
    assert_eq!(core.servers().unwrap()[0].badge, "confirmed");
}

#[tokio::test]
async fn new_id_for_registered_server_is_alarm_and_locks_store() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let _s = store(&net);
    let core = core(&tmp.path().join("c"), &net, fsip_policy::Policy::default());
    let old = add(&core).await;
    core.sync(&old).await.unwrap();
    core.store_view(&old, false).await.unwrap();
    let _s2 = store(&net);
    // Consent does not help here: the server is still in the list.
    let e = core
        .add_server_with("store.example", ACCEPT)
        .await
        .unwrap_err();
    assert!(matches!(e, ClientError::IdentityAlarm { .. }), "{e}");
    assert_eq!(e.code(), "alarm");
    let s = &core.servers().unwrap()[0];
    assert_eq!(s.badge, "alarm");
    assert_eq!(s.connection, ConnectionStatus::Alarm);
    // The alarm locks store, search, product page and downloads.
    for e in [
        core.store_view(&old, false).await.unwrap_err(),
        core.search(&old, "", None, false).await.unwrap_err(),
        core.product(&old, "de.x.app").await.unwrap_err(),
    ] {
        assert!(matches!(e, ClientError::ServerAlarm(_)), "{e}");
    }
    assert!(matches!(
        core.install(&old, "de.x.app", &InstallOptions::default())
            .await
            .unwrap_err(),
        ClientError::Blocked(_)
    ));
    // Way out: remove, then add again (with a prompt).
    core.remove_server(&old, false).unwrap();
    assert!(matches!(
        core.add_server("store.example").await.unwrap_err(),
        ClientError::IdentityChangedSinceRemoval { .. }
    ));
}

#[tokio::test]
async fn new_keys_on_open_set_the_alarm() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let _s = store(&net);
    let core = core(&tmp.path().join("c"), &net, fsip_policy::Policy::default());
    let old = add(&core).await;
    core.store_view(&old, false).await.unwrap();
    let _s2 = store(&net);
    // Timestamp signed with foreign keys → alarm instead of old store content.
    let e = core.store_view(&old, false).await.unwrap_err();
    assert!(matches!(e, ClientError::ServerAlarm(_)), "{e}");
    assert_eq!(core.servers().unwrap()[0].badge, "alarm");
}

#[tokio::test]
async fn managed_server_with_new_id_stays_alarm() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let _s = store(&net);
    let policy = fsip_policy::Policy::from_json(
        json!({"servers": {"managed": [{"origin": "https://store.example"}]}})
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    let core = core(&tmp.path().join("c"), &net, policy);
    let old = add(&core).await;
    core.remove_server(&old, false).unwrap();
    let _s2 = store(&net);
    for opts in [AddServerOptions::default(), ACCEPT] {
        let e = core
            .add_server_with("store.example", opts)
            .await
            .unwrap_err();
        assert!(matches!(e, ClientError::IdentityAlarm { .. }), "{e}");
    }
}

#[tokio::test]
async fn independent_source_stays_binding() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let s1 = store(&net);
    let policy = fsip_policy::Policy::from_json(
        json!({"servers": {"managed": [{"origin": "https://store.example",
                                        "server_id": s1.server.server_id.to_string()}]}})
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let core = core(&tmp.path().join("c"), &net, policy);
    let old = add(&core).await;
    core.remove_server(&old, false).unwrap();
    let _s2 = store(&net);
    let e = core
        .add_server_with("store.example", ACCEPT)
        .await
        .unwrap_err();
    assert!(matches!(e, ClientError::Policy(_)), "{e}");
}

#[tokio::test]
async fn forgetting_server_id_is_like_new() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let _s = store(&net);
    let core = core(&tmp.path().join("c"), &net, fsip_policy::Policy::default());
    let old = add(&core).await;
    core.confirm_server(&old).unwrap();
    core.remove_server(&old, true).unwrap();
    let s2 = store(&net);
    let sum = core.add_server("store.example").await.unwrap();
    assert_eq!(sum.id, s2.server.server_id.to_string());
    assert_eq!(sum.badge, "unconfirmed");
}
