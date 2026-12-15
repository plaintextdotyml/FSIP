//! Network behavior: If-None-Match for `fsip.json`/`timestamp.json`, 404 → reload timestamp and
//! snapshot and retry once (spec §6).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use fsip_client_core::testkit::{TestStore, test_core};
use fsip_protocol::ServerId;
use serde_json::json;

fn store(net: &std::path::Path) -> TestStore {
    let mut s = TestStore::new(net, "store.example");
    s.fanout = vec![4];
    s.add_item("de.x.app", "App one", &[("linux", "x64")], json!({}));
    s.publish();
    s
}

#[tokio::test]
async fn ping_uses_if_none_match() {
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
    core.sync(&id).await.unwrap();
    assert_eq!(core.transport().not_modified_count(), 0);
    core.ping(&id).await.unwrap();
    // fsip.json and timestamp.json unchanged → 304 twice, remembered bytes re-verified.
    assert_eq!(core.transport().not_modified_count(), 2);
    assert_eq!(core.sync(&id).await.unwrap().method, "unchanged");
    assert_eq!(core.transport().not_modified_count(), 4);
    // New state → new bytes, no 304 for the timestamp.
    s.add_item("de.x.two", "Two", &[("linux", "x64")], json!({}));
    s.publish();
    let r = core.sync(&id).await.unwrap();
    assert_ne!(r.method, "unchanged");
    assert!(r.changed.iter().any(|n| n == "items/de.x.two"));
}

#[tokio::test]
async fn missing_file_leads_to_resync_and_one_retry() {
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
    core.sync(&id).await.unwrap();
    // The server republishes and removes the old product page (retention expired).
    std::fs::remove_dir_all(s.host_dir().join("fsip/pub/items")).unwrap();
    s.add_item("de.x.app", "App two", &[("linux", "x64")], json!({}));
    s.publish();
    let p = core.product(&id, "de.x.app").await.unwrap();
    assert_eq!(p.card.name, "App two");
    // Afterwards the new page is in the cache: no further fetch needed.
    std::fs::remove_dir_all(s.host_dir().join("fsip/pub/items")).unwrap();
    assert_eq!(
        core.product(&id, "de.x.app").await.unwrap().card.name,
        "App two"
    );
}
