//! Stored passphrase: "Recent stores" opens right away, "Open the last store on
//! start", stored wrongly → prompt with a notice, "Forget saved passphrase".
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use std::sync::Arc;

use common::PASS;
use fsip_auth::SecretStore;
use fsip_auth::store::MemoryStore;
use fsip_studio_core::Studio;
use fsip_studio_core::project::{CreateRequest, LegalForm};
use zeroize::Zeroizing;

/// Keychain that survives a Studio restart (shared between instances).
#[derive(Clone)]
struct Keychain(Arc<MemoryStore>);

impl SecretStore for Keychain {
    fn get(&self, key: &str) -> fsip_auth::Result<Option<Zeroizing<String>>> {
        self.0.get(key)
    }
    fn set(&self, key: &str, value: &str) -> fsip_auth::Result<()> {
        self.0.set(key, value)
    }
    fn delete(&self, key: &str) -> fsip_auth::Result<()> {
        self.0.delete(key)
    }
    fn persistent(&self) -> bool {
        true
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stored_passphrase() {
    let tmp = tempfile::tempdir().unwrap();
    let kc = Keychain(Arc::new(MemoryStore::simulating_os_store()));
    let app_dir = tmp.path().join("app");
    let start = || Studio::new(app_dir.clone(), Box::new(kc.clone()));

    // Create with "Remember on this computer".
    let s1 = start();
    let created = s1
        .create(CreateRequest {
            dir: tmp.path().join("store").display().to_string(),
            name: "Snake Store".into(),
            origin: "store.example.test".into(),
            publisher: String::new(),
            root_keys: 1,
            root_threshold: 1,
            passphrase: PASS.into(),
            remember: true,
            legal: LegalForm::default(),
            fast_kdf: true,
        })
        .await
        .unwrap();
    assert!(s1.passphrase_saved().await.unwrap());
    drop(s1);

    // Restart: the list shows the store with a stored passphrase; auto-open without asking.
    let s2 = start();
    let recent = s2.recent_stores();
    assert_eq!(recent.len(), 1);
    assert!(recent[0].saved && recent[0].exists);
    assert_eq!(recent[0].name, "Snake Store");
    let opened = s2.auto_open().await.expect("attempted").unwrap();
    assert_eq!(opened.server_id, created.server_id);
    // Click in "Recent stores" = open without a passphrase.
    s2.close().await;
    s2.open(&recent[0].dir, None, false).await.unwrap();

    // Setting off: no auto-open; on again: opens.
    s2.close().await;
    s2.set_open_last(false);
    assert!(start().auto_open().await.is_none());
    s2.set_open_last(true);

    // Stored wrongly (e.g. passphrase changed elsewhere): prompt with a notice.
    kc.set(
        &format!("project-passphrase/{}", created.server_id),
        "a completely different passphrase",
    )
    .unwrap();
    let s3 = start();
    let e = s3.auto_open().await.expect("attempted").unwrap_err();
    assert_eq!(e.code, "locked");
    assert_eq!(e.params.get("stored").map(String::as_str), Some("wrong"));
    // With a typed passphrase and "Remember" the entry is replaced.
    s3.open(&recent[0].dir, Some(PASS.into()), true)
        .await
        .unwrap();
    s3.close().await;
    assert!(start().auto_open().await.unwrap().is_ok());

    // "Forget saved passphrase": afterwards Studio asks again.
    let s4 = start();
    s4.open(&recent[0].dir, None, false).await.unwrap();
    assert!(!s4.remember_passphrase(false).await.unwrap());
    s4.close().await;
    assert!(!s4.recent_stores()[0].saved);
    assert!(start().auto_open().await.is_none());
    let e = s4.open(&recent[0].dir, None, false).await.unwrap_err();
    assert_eq!(e.code, "locked");
    assert_eq!(e.params.get("stored").map(String::as_str), Some("none"));

    // Without a keychain nothing can be remembered.
    let plain = Studio::new(app_dir.clone(), Box::new(MemoryStore::default()));
    plain
        .open(&recent[0].dir, Some(PASS.into()), false)
        .await
        .unwrap();
    assert_eq!(
        plain.remember_passphrase(true).await.unwrap_err().code,
        "no_keyring"
    );
}

#[test]
fn native_keychain_connected() {
    // On macOS/Windows/Linux Studio uses the system keychain, never the
    // mock from `keyring`.
    if cfg!(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "windows"
    )) {
        assert!(fsip_auth::store::native_backend().is_some());
    }
}
