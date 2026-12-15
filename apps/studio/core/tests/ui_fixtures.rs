//! Screenshots of the UIs only (not part of the normal tests): creates the data the
//! UIs show with a real Studio, server and client core,
//! and stores it as JSON under `$FSIP_UI_FIXTURES`.
//! `FSIP_UI_FIXTURES=/tmp/fx cargo test -p fsip-studio-core --test ui_fixtures -- --ignored`
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_client_core::install::InstallOptions;
use fsip_protocol::ServerId;
use fsip_studio_core::drafts::PublishSelection;

fn put(dir: &std::path::Path, name: &str, v: &impl serde::Serialize) {
    std::fs::write(
        dir.join(format!("{name}.json")),
        serde_json::to_vec_pretty(v).unwrap(),
    )
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "creates data for screenshots"]
async fn ui_fixtures() {
    let Ok(out) = std::env::var("FSIP_UI_FIXTURES") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let studio = new_store(tmp.path(), &srv, "store").await;
    let mut st = studio.store_settings().await.unwrap();
    st.name = "Lantern Games".into();
    st.accent = "#1f6f5c".into();
    st.sections = vec![
        "search".into(),
        "new".into(),
        "categories".into(),
        "all".into(),
    ];
    st.filters = vec!["kind".into(), "platform".into()];
    studio.set_store_settings(st).await.unwrap();
    for (id, name, summary) in [
        (
            "example.lantern.snake",
            "FSIP Snake",
            "The classic snake game. Eat, grow, do not bite yourself.",
        ),
        (
            "example.lantern.tetra",
            "Tetra Blocks",
            "Falling blocks, clean lines, calm music.",
        ),
        (
            "example.lantern.manual",
            "Player handbook",
            "Everything about controls and settings.",
        ),
    ] {
        save_item(&studio, id, name, summary).await;
        add_release(&studio, tmp.path(), id, "1.0.0", "stable").await;
    }
    studio.publish(None).await.unwrap();
    add_release(
        &studio,
        tmp.path(),
        "example.lantern.snake",
        "1.1.0-beta",
        "beta",
    )
    .await;
    studio
        .publish_selected(
            None,
            Some(PublishSelection {
                items: vec!["example.lantern.snake".into()],
                store: true,
            }),
        )
        .await
        .unwrap();
    // Local changes for the "Publish" page.
    save_item(
        &studio,
        "example.lantern.tetra",
        "Tetra Blocks",
        "Falling blocks, clean lines, calm music. Now with a zen mode.",
    )
    .await;
    add_release(
        &studio,
        tmp.path(),
        "example.lantern.tetra",
        "1.2.0",
        "stable",
    )
    .await;
    save_item(
        &studio,
        "example.lantern.racer",
        "Pixel Racer",
        "Retro racing on tiny tracks.",
    )
    .await;
    let mut st = studio.store_settings().await.unwrap();
    st.homepage = "https://lantern.example".into();
    studio.set_store_settings(st).await.unwrap();

    put(&out, "studio-items", &studio.items().await.unwrap());
    put(&out, "studio-plan", &studio.publish_plan().await.unwrap());
    put(&out, "studio-check", &studio.check(None).await.unwrap());
    put(&out, "studio-sync", &studio.sync_status().await.unwrap());
    put(&out, "studio-summary", &studio.summary().await.unwrap());
    put(
        &out,
        "studio-store",
        &studio.store_settings().await.unwrap(),
    );
    put(
        &out,
        "studio-releases-snake",
        &studio.releases("example.lantern.snake").await.unwrap(),
    );
    put(
        &out,
        "studio-idcheck-ok",
        &studio
            .check_item_id("example.lantern.snake-2", "Snake 2")
            .await
            .unwrap(),
    );
    put(
        &out,
        "studio-idcheck-taken",
        &studio
            .check_item_id("example.lantern.snake", "Snake")
            .await
            .unwrap(),
    );
    put(
        &out,
        "studio-idcheck-format",
        &studio
            .check_item_id("Example.Lantern/Snake", "Snake")
            .await
            .unwrap(),
    );
    put(
        &out,
        "studio-idcheck-suggest",
        &studio.check_item_id("", "Space Miner").await.unwrap(),
    );
    put(&out, "studio-cloud", &studio.cloud_guide().await.unwrap());

    // Client: English UI, store unconfirmed, Snake installed.
    let core = client(&tmp.path().join("client"));
    let id: ServerId = core
        .add_server(&srv.base)
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core.sync(&id).await.unwrap();
    core.install(&id, "example.lantern.snake", &InstallOptions::default())
        .await
        .unwrap();
    // English UI: store texts in English (Settings → Store language).
    core.set_ui_prefs(&fsip_client_core::prefs::UiPrefs {
        content_language: Some("en".into()),
        ..Default::default()
    })
    .unwrap();
    put(&out, "client-servers", &core.servers().unwrap());
    put(
        &out,
        "client-store",
        &core.store_view(&id, false).await.unwrap(),
    );
    put(
        &out,
        "client-product-snake",
        &core.product(&id, "example.lantern.snake").await.unwrap(),
    );
    put(
        &out,
        "client-product-tetra",
        &core.product(&id, "example.lantern.tetra").await.unwrap(),
    );
    put(&out, "client-library", &core.library().await.unwrap());
    put(
        &out,
        "client-channels",
        &core.channels(&id, "example.lantern.snake").await.unwrap(),
    );
    put(&out, "client-downloads", &core.downloads());
    put(&out, "client-download-settings", &core.download_settings());
    put(&out, "client-uiprefs", &core.ui_prefs().unwrap());
    let icons: std::collections::BTreeMap<String, String> = core
        .library()
        .await
        .unwrap()
        .iter()
        .map(|l| (l.icon.clone(), String::new()))
        .collect();
    put(&out, "client-icons", &icons);
}

/// Screenshots of the look (look@1): one store, published with several
/// looks in turn; the real client core syncs, verifies and resolves.
/// `FSIP_UI_FIXTURES=/tmp/fx FSIP_LOOK_MEDIA=<folder with projector.webm,
/// projector-poster.jpg> cargo test -p fsip-studio-core --test ui_fixtures -- --ignored look_fixtures`
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "creates data for screenshots"]
async fn look_fixtures() {
    let Ok(out) = std::env::var("FSIP_UI_FIXTURES") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let media = std::env::var("FSIP_LOOK_MEDIA")
        .ok()
        .map(std::path::PathBuf::from);
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let studio = new_store(tmp.path(), &srv, "look").await;
    let mut st = studio.store_settings().await.unwrap();
    st.name = "Lantern Games".into();
    st.accent = "#1f6f5c".into();
    studio.set_store_settings(st).await.unwrap();
    for (id, name, summary) in [
        (
            "example.lantern.snake",
            "FSIP Snake",
            "The classic snake game. Eat, grow, do not bite yourself.",
        ),
        (
            "example.lantern.tetra",
            "Tetra Blocks",
            "Falling blocks, clean lines, calm music.",
        ),
        (
            "example.lantern.racer",
            "Pixel Racer",
            "Retro racing on tiny tracks.",
        ),
        (
            "example.lantern.manual",
            "Player handbook",
            "Everything about controls and settings.",
        ),
    ] {
        save_item(&studio, id, name, summary).await;
        add_release(&studio, tmp.path(), id, "1.0.0", "stable").await;
    }
    studio.publish(None).await.unwrap();
    let core = client(&tmp.path().join("client"));
    let id: ServerId = core
        .add_server(&srv.base)
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core.confirm_server(&id).unwrap();
    core.sync(&id).await.unwrap();
    core.set_ui_prefs(&fsip_client_core::prefs::UiPrefs {
        content_language: Some("en".into()),
        ..Default::default()
    })
    .unwrap();
    put(&out, "look-client-servers", &core.servers().unwrap());
    put(
        &out,
        "look-client-store",
        &core.store_view(&id, false).await.unwrap(),
    );
    put(
        &out,
        "look-client-product",
        &core.product(&id, "example.lantern.tetra").await.unwrap(),
    );
    put(&out, "look-studio-items", &studio.items().await.unwrap());
    put(
        &out,
        "look-studio-preview",
        &studio.preview("example.lantern.tetra", "DE").await.unwrap(),
    );

    let mut looks: Vec<(String, serde_json::Value)> = Vec::new();
    for name in ["klar", "arcade", "papier", "natur", "pixel", "winter"] {
        looks.push((name.into(), studio.look_template(name, None).await.unwrap()));
    }
    if let Some(m) = &media {
        // Cinema with hero video: still image and video as via "Add media".
        let mut doc = studio.look_template("kino", None).await.unwrap();
        let poster = studio
            .look_import(m.join("projector-poster.jpg").to_str().unwrap())
            .await
            .unwrap();
        let video = studio
            .look_import(m.join("projector.webm").to_str().unwrap())
            .await
            .unwrap();
        let mut v = video.entry.clone();
        v["poster"] = poster.key.clone().into();
        doc["assets"][poster.key.clone()] = poster.entry;
        doc["assets"][video.key.clone()] = v;
        doc["surfaces"]["masthead"]["layers"] = serde_json::json!([{"kind": "video", "asset": video.key},
            {"kind": "fx", "fx": "vignette", "params": {"intensity": 0.6, "alpha": 0.8}, "fallback": "none"}]);
        looks.push(("kino".into(), doc));
    }
    for (name, doc) in &looks {
        put(&out, &format!("look-doc-{name}"), doc);
        put(
            &out,
            &format!("look-studio-check-{name}"),
            &studio.look_check(doc.clone(), None, 60).await.unwrap(),
        );
        studio.look_save(Some(doc.clone())).await.unwrap();
        studio.publish(None).await.unwrap();
        core.sync(&id).await.unwrap();
        let v = core.store_look(&id, 60).await.unwrap();
        assert_eq!(v.state, "full", "{name}: {:?}", v.code);
        let mut assets = std::collections::BTreeMap::new();
        for k in v
            .resolved
            .as_ref()
            .map(|r| r.assets.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default()
        {
            assets.insert(k.clone(), core.look_asset(&id, &k).unwrap());
        }
        put(&out, &format!("look-{name}"), &v);
        put(&out, &format!("look-{name}-assets"), &assets);
    }
    put(&out, "look-studio-state", &studio.look_get().await.unwrap());
    // "Use store designs" off.
    core.set_ui_prefs(&fsip_client_core::prefs::UiPrefs {
        content_language: Some("en".into()),
        store_designs: fsip_client_core::prefs::StoreDesigns::Off,
        ..Default::default()
    })
    .unwrap();
    put(&out, "look-off", &core.store_look(&id, 60).await.unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "creates data for screenshots"]
async fn markets_fixtures() {
    let Ok(out) = std::env::var("FSIP_UI_FIXTURES") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let studio = new_store(tmp.path(), &srv, "store").await;
    save_item(
        &studio,
        "example.lantern.snake",
        "FSIP Snake",
        "The classic snake game.",
    )
    .await;
    save_item(
        &studio,
        "example.lantern.tetra",
        "Tetra Blocks",
        "Falling blocks.",
    )
    .await;
    studio.set_market("DE", "profile", None).await.unwrap();
    studio
        .answer_market_question("DE", "sells_to_consumers", true)
        .await
        .unwrap();
    studio
        .answer_market_question("DE", "subscriptions", true)
        .await
        .unwrap();
    studio
        .set_market_field("DE", "legal.privacy_url", "https://lantern.example/privacy")
        .await
        .unwrap();
    studio
        .set_market("JP", "restricted", Some("free".into()))
        .await
        .unwrap();
    studio
        .set_market("US", "restricted", Some("show_only".into()))
        .await
        .unwrap();
    studio.set_market("GB", "profile", None).await.unwrap();
    let community = studio
        .set_community(fsip_studio_core::community::CommunityForm {
            enabled: true,
            scale: "stars".into(),
            who: "owners".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    put(&out, "studio-community", &community);
    put(&out, "studio-markets", &studio.markets().await.unwrap());
    for c in ["EU", "DE", "JP", "US", "GB", "RU", "FR"] {
        put(
            &out,
            &format!("studio-market-{c}"),
            &studio.market(c).await.unwrap(),
        );
    }
}
