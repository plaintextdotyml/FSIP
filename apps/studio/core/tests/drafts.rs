//! Drafts and selective publishing: two items changed, only one
//! published → server and client see only that one as new, the other stays in
//! the old state; then the second one. Plus migration of older projects.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_protocol::ServerId;
use fsip_studio_core::drafts::{DraftState, PublishSelection};

fn state_of(rows: &[fsip_studio_core::items::ItemRow], id: &str) -> DraftState {
    rows.iter().find(|r| r.id == id).unwrap().state
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn selective_publish() {
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let studio = new_store(tmp.path(), &srv, "store").await;

    save_item(&studio, "de.test.snake", "Snake", "Old A").await;
    save_item(&studio, "de.test.tetris", "Tetris", "Old B").await;
    add_release(&studio, tmp.path(), "de.test.snake", "1.0.0", "stable").await;
    add_release(&studio, tmp.path(), "de.test.tetris", "1.0.0", "stable").await;
    let rows = studio.items().await.unwrap();
    assert_eq!(state_of(&rows, "de.test.snake"), DraftState::Draft);
    let plan = studio.publish_plan().await.unwrap();
    assert!(plan.first_publish);
    assert_eq!(plan.items.len(), 2);

    // A draft stays out: only Snake goes online.
    let sel = PublishSelection {
        items: vec!["de.test.snake".into()],
        store: true,
    };
    let c = studio
        .check_selected(None, Some(sel.clone()))
        .await
        .unwrap();
    assert!(c.ready, "{c:?}");
    assert!(
        studio
            .publish_selected(None, Some(sel))
            .await
            .unwrap()
            .report
            .ok
    );
    let core = client(&tmp.path().join("client"));
    let id: ServerId = core
        .add_server(&srv.base)
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    assert_eq!(
        client_view(&core, &id, "de.test.snake").await,
        Some(("Old A".into(), Some("1.0.0".into())))
    );
    assert_eq!(client_view(&core, &id, "de.test.tetris").await, None);
    let rows = studio.items().await.unwrap();
    assert_eq!(state_of(&rows, "de.test.snake"), DraftState::Published);
    assert_eq!(state_of(&rows, "de.test.tetris"), DraftState::Draft);

    // Publish everything, then change both locally (text, new version).
    studio.publish(None).await.unwrap();
    assert_eq!(
        client_view(&core, &id, "de.test.tetris").await,
        Some(("Old B".into(), Some("1.0.0".into())))
    );
    assert!(studio.publish_plan().await.unwrap().items.is_empty());
    save_item(&studio, "de.test.snake", "Snake", "New A").await;
    add_release(&studio, tmp.path(), "de.test.snake", "1.1.0", "stable").await;
    save_item(&studio, "de.test.tetris", "Tetris", "New B").await;
    add_release(&studio, tmp.path(), "de.test.tetris", "2.0.0", "stable").await;
    let plan = studio.publish_plan().await.unwrap();
    assert_eq!(plan.items.len(), 2);
    assert!(plan.items.iter().all(|i| i.state == DraftState::Changed));
    let snake = plan.items.iter().find(|i| i.id == "de.test.snake").unwrap();
    assert_eq!(snake.published_version.as_deref(), Some("1.0.0"));
    assert_eq!(snake.local_version.as_deref(), Some("1.1.0"));
    // Locally saved changes are not online.
    assert_eq!(
        client_view(&core, &id, "de.test.snake").await.unwrap().0,
        "Old A"
    );

    // Publish only Tetris: Snake stays in the old state (text and version).
    let o = studio
        .publish_selected(
            None,
            Some(PublishSelection {
                items: vec!["de.test.tetris".into()],
                store: false,
            }),
        )
        .await
        .unwrap();
    assert!(o.report.ok);
    assert!(
        !o.report
            .changed
            .iter()
            .any(|n| n.ends_with("de.test.snake")),
        "{:?}",
        o.report.changed
    );
    assert_eq!(
        client_view(&core, &id, "de.test.tetris").await,
        Some(("New B".into(), Some("2.0.0".into())))
    );
    assert_eq!(
        client_view(&core, &id, "de.test.snake").await,
        Some(("Old A".into(), Some("1.0.0".into())))
    );
    let rows = studio.items().await.unwrap();
    assert_eq!(state_of(&rows, "de.test.snake"), DraftState::Changed);
    assert_eq!(state_of(&rows, "de.test.tetris"), DraftState::Published);

    // Store-wide change as its own row; not selected → the old name stays.
    let mut st = studio.store_settings().await.unwrap();
    st.name = "New Name".into();
    studio.set_store_settings(st).await.unwrap();
    assert_eq!(
        studio.publish_plan().await.unwrap().store,
        DraftState::Changed
    );

    // Now Snake (without store details).
    studio
        .publish_selected(
            None,
            Some(PublishSelection {
                items: vec!["de.test.snake".into()],
                store: false,
            }),
        )
        .await
        .unwrap();
    assert_eq!(
        client_view(&core, &id, "de.test.snake").await,
        Some(("New A".into(), Some("1.1.0".into())))
    );
    let name = core.servers().unwrap()[0].name.clone();
    assert_ne!(name, "New Name");
    let plan = studio.publish_plan().await.unwrap();
    assert!(plan.items.is_empty());
    assert_eq!(plan.store, DraftState::Changed);

    // Migrating an older project without a remembered state: read from out/.
    let dir = studio.summary().await.unwrap().dir;
    std::fs::remove_file(std::path::Path::new(&dir).join("state/studio-published.json")).unwrap();
    save_item(&studio, "de.test.tetris", "Tetris", "Local C").await;
    let rows = studio.items().await.unwrap();
    assert_eq!(state_of(&rows, "de.test.snake"), DraftState::Published);
    assert_eq!(state_of(&rows, "de.test.tetris"), DraftState::Changed);
    let rec: serde_json::Value = serde_json::from_slice(
        &std::fs::read(std::path::Path::new(&dir).join("state/studio-published.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(rec["assumed"].as_array().unwrap().len(), 0);
}
