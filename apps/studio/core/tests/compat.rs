//! Existing projects stay usable: a project that FSIP Studio created and paired in
//! December 2026 (`tests/fixtures/store-2026-12`, never edit by hand) is
//! opened unchanged by the current version. Reading changes no file; afterwards it
//! can be paired with a new server, published (empty), and the root keys
//! backed up and restored. `empty_store.rs` checks the empty store in the
//! client core.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::*;
use fsip_studio_core::Studio;

fn copy_fixture(to: &Path) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-2026-12");
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        std::fs::create_dir_all(to.join(&rel)).unwrap();
        for e in std::fs::read_dir(from.join(&rel)).unwrap() {
            let e = e.unwrap();
            let r = rel.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                stack.push(r);
            } else {
                let name = if r == Path::new("dot-gitignore") {
                    PathBuf::from(".gitignore")
                } else {
                    r.clone()
                };
                std::fs::copy(e.path(), to.join(name)).unwrap();
            }
        }
    }
    // Empty folders as `fsip init` creates them (Git does not store them).
    for d in [
        "items",
        "assets",
        "objects/chunks",
        "objects/manifests",
        "state",
    ] {
        std::fs::create_dir_all(to.join(d)).unwrap();
    }
}

fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(dir).unwrap().display().to_string();
                out.insert(rel, std::fs::read(&p).unwrap());
            }
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn open_and_keep_using_project_from_december_2026() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("My Store");
    copy_fixture(&dir);
    let before = files(&dir);
    let studio = Studio::new(
        tmp.path().join("app"),
        Box::new(fsip_auth::store::MemoryStore::default()),
    );

    // Open as via "Open": everything readable, the old pairing stays (the
    // test server of back then is gone: error only in the server view).
    let s = studio
        .open(&dir.display().to_string(), Some(PASS.into()), false)
        .await
        .unwrap();
    assert_eq!(s.name, "Compat Store");
    assert_eq!(s.root_version, 2);
    assert_eq!(s.items, 0);
    assert_eq!(s.root_keys_local, 1);
    assert!(s.legal_complete);
    assert!(!s.business);
    assert_eq!(s.published_snapshot, 0);
    let link = s.server.clone().unwrap();
    assert_eq!(link.device, "Mac");
    let v = studio.server().await.unwrap();
    assert!(v.error.is_some() && v.link.is_some());
    let st = studio.store_settings().await.unwrap();
    assert_eq!(st.origins, ["store.example.test"]);
    assert_eq!(studio.legal().await.unwrap().name, "Anna Beispiel");
    // Round 6c: projects without `access.json`, without statement templates and without
    // level 2 fields open unchanged (everything off, no areas).
    let a = studio.access().await.unwrap();
    assert!(a.spaces.is_empty() && a.items.iter().all(|i| i.place == "public"));
    let cm = studio.community().await.unwrap();
    assert_eq!(cm.review_text, "none");
    assert!(!cm.post_comments && cm.duties.is_none());
    assert!(!studio.moderation_templates().await.unwrap().is_empty());
    let k = studio.keys().await.unwrap();
    assert!(k.keys.iter().any(|r| r.role == "root" && r.local));
    let c = studio.check(None).await.unwrap();
    assert!(
        c.issues.iter().all(|i| i.level != "error"),
        "{:?}",
        c.issues
    );
    assert!(c.server_error.is_some(), "old server unreachable");
    // Reading and checking changes no project file.
    assert_eq!(files(&dir), before, "project files unchanged");
    studio.close().await;

    // Reopen (via the absolute path) and pair with
    // a new server: server ID matches, root version 3 with its key.
    studio
        .open(&dir.display().to_string(), Some(PASS.into()), false)
        .await
        .unwrap();
    // The server runs locally but presents itself as the store's domain.
    let srv = start_server_as(tmp.path(), Some("https://store.example.test")).await;
    let v = studio
        .connect(&srv.admin_url(), &srv.pairing_code(), "Mac")
        .await
        .unwrap();
    assert!(v.online_trusted, "{v:?}");
    assert_eq!(studio.summary().await.unwrap().root_version, 3);
    let o = studio.publish(None).await.unwrap();
    assert!(o.report.ok, "{:?}", o.report);
    assert_eq!(o.report.items, 0);

    // The server serves the new state.
    let live = studio
        .server()
        .await
        .unwrap()
        .info
        .unwrap()
        .versions
        .snapshot;
    assert_eq!(live, o.report.versions.snapshot);
    assert_eq!(
        studio.summary().await.unwrap().published_snapshot,
        o.report.versions.snapshot
    );

    // Back up root keys: create a missing folder only after confirmation.
    let usb = tmp.path().join("USB Stick/FSIP");
    let e = studio
        .backup_root_keys(&usb.display().to_string(), true, false)
        .await
        .unwrap_err();
    assert_eq!(e.code, "folder_not_found");
    assert_eq!(e.params["can_create"], "true");
    assert!(!usb.exists());
    let b = studio
        .backup_root_keys(&format!("  \"{}\" ", usb.display()), true, true)
        .await
        .unwrap();
    assert_eq!(b.copied.len(), 1);
    assert_eq!(b.folder, usb.display().to_string());
    assert_eq!(studio.summary().await.unwrap().root_keys_local, 0);
    // Restore; a folder that does not exist is "Folder not found".
    let e = studio
        .restore_root_keys(&tmp.path().join("not-there").display().to_string())
        .await
        .unwrap_err();
    assert_eq!(e.code, "folder_not_found");
    assert_eq!(
        studio
            .restore_root_keys(&usb.display().to_string())
            .await
            .unwrap(),
        1
    );
    assert_eq!(studio.summary().await.unwrap().root_keys_local, 1);
}
