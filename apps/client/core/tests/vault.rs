//! Migration of old databases with plaintext account data (decision 7).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use fsip_client_core::clock::CoreClock;
use fsip_client_core::net::dir::DirTransport;
use fsip_client_core::scope::CacheScope;
use fsip_client_core::testkit::{TestStore, test_core, test_core_with_secrets};
use fsip_protocol::ServerId;

fn raw_db(dir: &std::path::Path) -> String {
    let mut b = std::fs::read(dir.join("data/client.db")).unwrap();
    b.extend(std::fs::read(dir.join("data/client.db-wal")).unwrap_or_default());
    String::from_utf8_lossy(&b).into_owned()
}

/// Writes account data like an older version: in plaintext in the server record and
/// as an unencrypted row in the account scope.
fn plant_plaintext(core: &fsip_client_core::ClientCore<DirTransport>, id: &ServerId) {
    let db = core.db();
    let (sid, origin, raw) = db
        .server_rows()
        .unwrap()
        .into_iter()
        .find(|(s, _, _)| s == &id.to_string())
        .unwrap();
    assert_eq!(sid, id.to_string());
    let mut v: serde_json::Value = serde_json::from_str(&raw).unwrap();
    v["account"] = serde_json::json!({"state": null, "sub": "customer-secret",
        "display_name": "Jane Doe", "groups": ["group-secret"]});
    db.put_server(id, &origin, &v).unwrap();
    let scope = CacheScope::account("customer-secret").unwrap();
    db.put_cache(id, &scope, "entitlements/items", "h", &"plaintext-list")
        .unwrap();
}

#[tokio::test]
async fn old_database_is_encrypted_or_cleaned() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let mut s = TestStore::new(&net, "store.example");
    s.publish();
    let dir = tmp.path().join("c");
    let id: ServerId = {
        let (core, _) = test_core(&dir, &net, fsip_policy::Policy::default()).unwrap();
        let id: ServerId = core
            .add_server("store.example")
            .await
            .unwrap()
            .id
            .parse()
            .unwrap();
        plant_plaintext(&core, &id);
        id
    };
    assert!(raw_db(&dir).contains("Jane Doe"));

    // New start with a key store, but not signed in: account rows gone.
    let (core, _) = test_core(&dir, &net, fsip_policy::Policy::default()).unwrap();
    core.db().checkpoint().unwrap();
    let hay = raw_db(&dir);
    for secret in [
        "Jane Doe",
        "customer-secret",
        "group-secret",
        "plaintext-list",
    ] {
        assert!(!hay.contains(secret), "{secret} still in plaintext");
    }
    // Trust state and server stay readable.
    assert_eq!(core.servers().unwrap()[0].id, id.to_string());
    drop(core);

    // Without a key store: cleaned up as well, server still readable.
    let (core, _) = test_core(&dir, &net, fsip_policy::Policy::default()).unwrap();
    plant_plaintext(&core, &id);
    drop(core);
    let (core, _) = test_core_with_secrets(
        &dir,
        DirTransport::new(&net),
        fsip_policy::Policy::default(),
        CoreClock::manual(fsip_trust::testkit::NOW_UNIX),
        Box::new(fsip_auth::browser::CapturingBrowser::default()),
        Box::new(fsip_auth::MemoryStore::default()),
    )
    .unwrap();
    core.db().checkpoint().unwrap();
    assert!(!raw_db(&dir).contains("Jane Doe"));
    assert_eq!(core.servers().unwrap().len(), 1);
    assert_eq!(core.db().personal_count(&id).unwrap(), 0);
}
