//! Relations, components and start view in FSIP Studio (change 2027-01-J1):
//! "Belongs to" maintains the base's `addons`, "Components…" saves rules and shows
//! sizes, the pre-publish check reports an add-on over files of the
//! base, "Start page" opens the store in the client directly on the product page.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_studio_core::components::{ComponentRow, ComponentsForm};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn belongs_to_components_and_start_page() {
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let studio = new_store(tmp.path(), &srv, "snake").await;
    save_item(&studio, "de.x.game", "Game", "The game").await;
    save_item(&studio, "de.x.dlc", "Level pack", "More levels").await;

    // Reserved ID: cannot be created.
    let chk = studio.check_item_id("fsip", "x").await.unwrap();
    assert_eq!(chk.status, "reserved");

    // Component rules and a build with HD data.
    let form = studio
        .set_components(ComponentsForm {
            item: "de.x.game".into(),
            components: vec![ComponentRow {
                id: "hd".into(),
                label: "HD textures".into(),
                default: "off".into(),
                paths: vec!["data/hd/**".into()],
                ..Default::default()
            }],
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(form.preview.is_empty(), "no release yet");
    let build = tmp.path().join("build");
    std::fs::create_dir_all(build.join("data/hd")).unwrap();
    std::fs::write(build.join("game.sh"), "#!/bin/sh\necho game\n").unwrap();
    std::fs::write(build.join("data/hd/atlas.pak"), vec![7u8; 5000]).unwrap();
    studio
        .create_release(fsip_studio_core::releases::ReleaseForm {
            item: "de.x.game".into(),
            path: build.display().to_string(),
            version: "1.0".into(),
            os: "linux".into(),
            arch: "x64".into(),
            launch: "game.sh".into(),
            channel: "stable".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let rows = studio.releases("de.x.game").await.unwrap();
    assert_eq!(rows[0].components, vec!["HD textures"]);
    let form = studio.components("de.x.game").await.unwrap();
    let hd = form.preview.iter().find(|r| r.id == "hd").unwrap();
    assert_eq!((hd.files, hd.size), (1, 5000));
    assert!(form.unmatched.is_empty());

    // Add-on over the base's HD folder: Studio reports it before publishing.
    let mut dlc = studio.item("de.x.dlc").await.unwrap();
    dlc.belongs_to = "addon".into();
    dlc.belongs_to_item = "de.x.game".into();
    dlc.target_dir = "data/hd".into();
    studio.save_item(dlc).await.unwrap();
    assert_eq!(
        studio.item("de.x.game").await.unwrap().addons,
        vec!["de.x.dlc"]
    );
    let check = studio.check(None).await.unwrap();
    assert!(
        check
            .issues
            .iter()
            .any(|i| i.code == "addon_overwrites" && i.item.as_deref() == Some("de.x.dlc")),
        "{:?}",
        check.issues.iter().map(|i| i.code).collect::<Vec<_>>()
    );
    let mut dlc = studio.item("de.x.dlc").await.unwrap();
    dlc.target_dir = "dlc/one".into();
    studio.save_item(dlc).await.unwrap();
    add_release(&studio, tmp.path(), "de.x.dlc", "1.0", "stable").await;

    // One main content item: suggestion "Start page", then set it.
    let mut st = studio.store_settings().await.unwrap();
    assert_eq!(st.start_suggestion.as_deref(), Some("de.x.game"));
    st.start_item = "de.x.game".into();
    let st = studio.set_store_settings(st).await.unwrap();
    assert_eq!(st.start_item, "de.x.game");
    let check = studio.check(None).await.unwrap();
    assert!(
        check.issues.iter().all(|i| i.level != "error"),
        "{:?}",
        check
            .issues
            .iter()
            .map(|i| (i.code, i.detail.clone()))
            .collect::<Vec<_>>()
    );
    studio.publish(None).await.unwrap();

    // Client: the start view is the product page, the add-on is there, not in the grid.
    let core = client(&tmp.path().join("client"));
    let id: fsip_protocol::ServerId = core
        .add_server(&srv.base)
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    let view = core.store_view(&id, false).await.unwrap();
    assert_eq!(view.start_item.as_deref(), Some("de.x.game"));
    assert!(!view.all_items);
    let p = core.product(&id, "de.x.game").await.unwrap();
    assert_eq!(
        p.relations
            .addons
            .iter()
            .map(|c| c.item_id.as_str())
            .collect::<Vec<_>>(),
        vec!["de.x.dlc"]
    );
    let a = core.product(&id, "de.x.dlc").await.unwrap();
    assert_eq!(
        a.relations.base.map(|c| c.item_id).as_deref(),
        Some("de.x.game")
    );
    assert!(!a.relations.base_installed);
}

/// Screenshots only: data from the real Studio core.
/// `FSIP_UI_FIXTURES=/tmp/fx6 cargo test -p fsip-studio-core --test relations -- --ignored`
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "creates data for screenshots"]
async fn r6_studio_fixtures() {
    let Ok(out) = std::env::var("FSIP_UI_FIXTURES") else {
        return;
    };
    let fx = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&fx).unwrap();
    let put = |n: &str, v: &dyn erased::Ser| v.put(&fx.join(format!("studio-{n}.json")));
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let studio = new_store(tmp.path(), &srv, "lantern").await;
    save_item(
        &studio,
        "example.lantern.snake",
        "FSIP Snake",
        "The classic snake game.",
    )
    .await;
    save_item(
        &studio,
        "example.lantern.snake.levels1",
        "Level Pack 1",
        "Twelve new levels in the ice caves.",
    )
    .await;
    studio
        .set_components(ComponentsForm {
            item: "example.lantern.snake".into(),
            components: vec![
                ComponentRow {
                    id: "hd".into(),
                    label: "HD textures".into(),
                    default: "off".into(),
                    paths: vec!["data/hd/**".into()],
                    ..Default::default()
                },
                ComponentRow {
                    id: "voice-de".into(),
                    label: "German voices".into(),
                    default: "language".into(),
                    languages: vec!["de".into()],
                    paths: vec!["audio/de/**".into()],
                    ..Default::default()
                },
                ComponentRow {
                    id: "server".into(),
                    label: "Dedicated server".into(),
                    default: "off".into(),
                    paths: vec!["bin/server*".into()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        })
        .await
        .unwrap();
    let build = tmp.path().join("build");
    for (p, n) in [
        ("snake.sh", 40usize),
        ("data/base.pak", 300_000),
        ("data/hd/atlas.pak", 900_000),
        ("audio/de/lines.ogg", 120_000),
    ] {
        let f = build.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, vec![(n % 251) as u8; n]).unwrap();
    }
    studio
        .create_release(fsip_studio_core::releases::ReleaseForm {
            item: "example.lantern.snake".into(),
            path: build.display().to_string(),
            version: "1.2.0".into(),
            os: "linux".into(),
            arch: "x64".into(),
            launch: "snake.sh".into(),
            channel: "stable".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let mut dlc = studio.item("example.lantern.snake.levels1").await.unwrap();
    dlc.belongs_to = "addon".into();
    dlc.belongs_to_item = "example.lantern.snake".into();
    dlc.target_dir = "dlc/levels1".into();
    dlc.related = vec!["example.lantern.snake".into()];
    dlc.description = "Twelve new levels in the ice caves: slippery floors, frozen apples and a snake that slides one tile too far.".into();
    dlc.publisher = "Lantern Games GmbH".into();
    dlc.developer = "Lantern Games".into();
    studio.save_item(dlc).await.unwrap();
    put(
        "item-addon",
        &studio.item("example.lantern.snake.levels1").await.unwrap(),
    );
    put(
        "item-base",
        &studio.item("example.lantern.snake").await.unwrap(),
    );
    put("items-r6", &studio.items().await.unwrap());
    put(
        "components",
        &studio.components("example.lantern.snake").await.unwrap(),
    );
    put(
        "releases-r6",
        &studio.releases("example.lantern.snake").await.unwrap(),
    );
    put("store-r6", &studio.store_settings().await.unwrap());
}

mod erased {
    pub trait Ser {
        fn put(&self, p: &std::path::Path);
    }
    impl<T: serde::Serialize> Ser for T {
        fn put(&self, p: &std::path::Path) {
            std::fs::write(p, serde_json::to_vec_pretty(self).unwrap()).unwrap();
        }
    }
}
