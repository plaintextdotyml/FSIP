//! Project ↔ server sync with two Studio instances (two admin devices) against
//! one server: "Server is ahead", "Diverged", publishing blocked, "Get from
//! server" with preview and backup, then "In sync" again.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_protocol::ServerId;
use fsip_studio_core::Studio;

const ITEM: &str = "de.test.snake";

fn copy_dir(src: &std::path::Path, dst: &std::path::Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let to = dst.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_devices() {
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let a = new_store(tmp.path(), &srv, "store").await;
    save_item(&a, ITEM, "Snake", "Version one").await;
    add_release(&a, tmp.path(), ITEM, "1.0.0", "stable").await;
    a.publish(None).await.unwrap();
    assert_eq!(a.sync_status().await.unwrap().state, "in_sync");

    // Second device: copy of the project, own pairing.
    let dir_b = tmp.path().join("store-b");
    copy_dir(&tmp.path().join("store"), &dir_b);
    let b = Studio::new(
        tmp.path().join("app-b"),
        Box::new(fsip_auth::store::MemoryStore::default()),
    );
    b.open(&dir_b.display().to_string(), Some(PASS.into()), false)
        .await
        .unwrap();
    b.disconnect().await.unwrap();
    b.connect(&srv.admin_url(), &srv.pairing_code(), "Desktop")
        .await
        .unwrap();
    assert_eq!(b.sync_status().await.unwrap().state, "in_sync");
    save_item(&b, "de.test.draft", "Draft", "Only on B").await;
    assert_eq!(b.sync_status().await.unwrap().state, "local_changes");

    // A publishes 1.1 → B is behind the server and has its own changes.
    save_item(&a, ITEM, "Snake", "Version two").await;
    add_release(&a, tmp.path(), ITEM, "1.1.0", "stable").await;
    a.publish(None).await.unwrap();
    let s = b.sync_status().await.unwrap();
    assert_eq!(s.state, "diverged", "{s:?}");
    assert!(s.server_snapshot > s.local_snapshot);
    let e = b.publish(None).await.unwrap_err();
    assert_eq!(e.code, "diverged");
    let c = b.check(None).await.unwrap();
    assert!(!c.ready);
    assert!(
        c.issues
            .iter()
            .any(|i| i.code == "diverged" && i.level == "error")
    );

    // Preview and "Get from server".
    let pv = b.pull_preview().await.unwrap();
    assert_eq!(pv.items.len(), 1, "{pv:?}");
    assert_eq!(pv.items[0].id, ITEM);
    assert_eq!(pv.items[0].change, "changed");
    assert_eq!(pv.items[0].version.as_deref(), Some("1.1.0"));
    assert_eq!(pv.kept_drafts, ["de.test.draft"]);
    let out = b.pull_from_server().await.unwrap();
    assert!(std::path::Path::new(&out.backup).join("items").is_dir());
    assert_eq!(out.remote_only_releases, 1, "1.1.0 was built on A");
    assert_eq!(b.item(ITEM).await.unwrap().summary, "Version two");
    let rel = b.releases(ITEM).await.unwrap();
    assert_eq!(rel[0].version, "1.1.0");
    assert_eq!(rel[0].state, "published");
    assert!(!rel[0].local_build, "published, no local build");
    assert!(rel[1].local_build);
    let s = b.sync_status().await.unwrap();
    assert_eq!(s.state, "local_changes", "draft stays: {s:?}");

    // B publishes the draft (chunks of 1.1 are already on the server).
    b.publish(None).await.unwrap();
    assert_eq!(b.sync_status().await.unwrap().state, "in_sync");
    let core = client(&tmp.path().join("client"));
    let id: ServerId = core
        .add_server(&srv.base)
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    assert_eq!(
        client_view(&core, &id, ITEM).await,
        Some(("Version two".into(), Some("1.1.0".into())))
    );
    assert!(client_view(&core, &id, "de.test.draft").await.is_some());

    // Now A is behind the server (without own changes).
    assert_eq!(a.sync_status().await.unwrap().state, "server_ahead");
    assert_eq!(a.publish(None).await.unwrap_err().code, "server_ahead");
    let pv = a.pull_preview().await.unwrap();
    assert_eq!(pv.items.len(), 1, "{pv:?}");
    assert_eq!(pv.items[0].change, "added");
    a.pull_from_server().await.unwrap();
    assert_eq!(a.sync_status().await.unwrap().state, "in_sync");
    // A can publish again.
    save_item(&a, ITEM, "Snake", "Version three").await;
    a.publish(None).await.unwrap();
    assert_eq!(
        client_view(&core, &id, ITEM).await.unwrap().0,
        "Version three"
    );
}
