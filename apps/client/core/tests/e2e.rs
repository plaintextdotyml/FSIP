//! End to end against a store created with the `fsip-trust` testkit in a temp folder:
//! add → catalog → install → new release → update → uninstall.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::path::Path;

use fsip_client_core::ClientError;
use fsip_client_core::dto::LifecycleState;
use fsip_client_core::install::{InstallOptions, SaveChoice};
use fsip_client_core::testkit::{TestStore, test_core};
use fsip_protocol::ServerId;
use serde_json::json;

const APP: &[u8] = b"#!/bin/sh\nexit 0\n";

fn store(net: &Path) -> TestStore {
    let mut s = TestStore::new(net, "store.example");
    s.fanout = vec![4];
    s.catalog_head = json!({
        "facets": [{"id": "genre", "name": "t:facet.genre",
                    "values": [{"value": "tools", "label": "t:genre.tools"},
                               {"value": "games", "label": "t:genre.games"}]}],
        "categories": [{"id": "office", "name": {"de": "Büro"}}]
    });
    s.layout = Some(
        json!({"style": {"accent": "#203040"}, "tabs": [{"id": "start", "title": "t:tab.start", "blocks": [
            {"type": "hero", "source": {"ids": ["de.firma.tool"]}},
            {"type": "repeat", "for_each": {"facet": "genre"}, "sort": "title",
             "template": {"type": "row", "title": "{value.name}",
                          "source": {"kind": "query", "filter": {"facet": {"genre": "{value.id}"}}, "limit": 12}}},
            {"type": "x-fancy-carousel"},
            {"type": "category_tiles"}
        ]}]}),
    );
    s.strings.insert(
        "de".into(),
        [
            ("tab.start", "Start"),
            ("genre.tools", "Werkzeuge"),
            ("genre.games", "Spiele"),
            ("facet.genre", "Genre"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect(),
    );
    s.add_item(
        "de.firma.tool",
        "Firma Tool",
        &[("linux", "x64"), ("windows", "x64")],
        json!({"entry": {"facets": {"genre": "tools"}, "categories": ["office"]},
               "age_ratings": [
                 {"system": "USK", "regions": ["DE"], "type": "min_age", "value": "12", "min_age": 12,
                  "binding": "legal", "source": {"method": "authority"}, "label": {"text": {"de": "USK ab 12 Jahren"}}},
                 {"system": "PEGI", "regions": ["EU"], "type": "min_age", "value": "16", "min_age": 16,
                  "source": {"method": "iarc"}, "label": {"text": {"en": "PEGI 16"}}}]}),
    );
    s.add_item(
        "de.firma.wingame",
        "Windows-Spiel",
        &[("windows", "x64")],
        json!({"entry": {"facets": {"genre": "games"}}}),
    );
    s.add_release(
        "de.firma.tool",
        1,
        "1.0",
        &[
            ("bin/tool", APP),
            (
                "data/readme.txt",
                b"Version 1, viel Text, der in mehrere Datenstuecke zerfaellt..........",
            ),
        ],
        json!([{"type": "shortcut", "launch": "default", "desktop": true},
               {"type": "url_handler", "scheme": "de.firma.tool", "launch": "default"},
               {"type": "env_var", "name": "DE_FIRMA_TOOL_HOME", "value": "x"}]),
        None,
        None,
    );
    s.publish();
    s
}

fn count(dir: &Path) -> usize {
    std::fs::read_dir(dir).map(|r| r.count()).unwrap_or(0)
}

#[tokio::test]
async fn add_catalog_install_update_uninstall() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let mut s = store(&net);
    let (core, _runner) = test_core(
        &tmp.path().join("client"),
        &net,
        fsip_policy::Policy::default(),
    )
    .unwrap();

    // Adding: TOFU without an independent source → "unconfirmed".
    let sum = core.add_server("store.example").await.unwrap();
    assert_eq!(sum.badge, "unconfirmed");
    assert_eq!(sum.name, "Test-Store");
    let id: ServerId = sum.id.parse().unwrap();
    assert!(!sum.legal_missing);
    let ping = core.ping(&id).await.unwrap();
    assert_eq!(ping.status, "ok");

    // Catalog via the snapshot tree.
    let r = core.sync(&id).await.unwrap();
    assert_eq!(r.method, "full");
    assert_eq!(core.sync(&id).await.unwrap().method, "unchanged");

    // Layout: repeat + strings, unknown block skipped, accent with text color.
    let view = core.store_view(&id, false).await.unwrap();
    let tab = &view.tabs[0];
    assert_eq!(tab.title, "Start");
    let kinds: Vec<&str> = tab.blocks.iter().map(|b| b.kind.as_str()).collect();
    assert_eq!(kinds, ["hero", "row", "row", "category_tiles"]);
    let titles: Vec<_> = tab.blocks.iter().filter_map(|b| b.title.clone()).collect();
    assert_eq!(titles, ["Spiele", "Werkzeuge"]);
    assert_eq!(tab.blocks[3].tiles[0].name, "Büro");
    assert_eq!(
        (
            view.accent.color.as_str(),
            view.accent.text.as_str(),
            view.accent.source.as_str()
        ),
        ("#203040", "#ffffff", "server")
    );
    assert_eq!(view.source.snapshot_version, r.snapshot_version.into());
    assert!(!view.source.offline);
    // The store decides its color: a previously stored custom color does not apply.
    assert!(core.set_server_color(&id, Some("red;x")).is_err());
    core.set_server_color(&id, Some("#FFE066")).unwrap();
    let s0 = &core.servers().unwrap()[0];
    assert_eq!(s0.accent.color, "#203040");
    assert_eq!(s0.accent.source, "server");
    assert_eq!(s0.server_accent.as_deref(), Some("#203040"));
    core.set_server_color(&id, None).unwrap();
    assert_eq!(core.servers().unwrap()[0].accent.source, "server");
    // UI settings.
    assert!(!core.ui_prefs().unwrap().sidebar_collapsed);
    core.set_ui_prefs(&fsip_client_core::prefs::UiPrefs {
        sidebar_collapsed: true,
        theme: fsip_client_core::prefs::Theme::Dark,
        ..Default::default()
    })
    .unwrap();
    let prefs = core.ui_prefs().unwrap();
    assert!(prefs.sidebar_collapsed);
    assert_eq!(prefs.theme, fsip_client_core::prefs::Theme::Dark);
    // "Only for my system" hides the Windows game.
    let mine = core.store_view(&id, true).await.unwrap();
    assert!(
        mine.tabs[0]
            .blocks
            .iter()
            .all(|b| b.items.iter().all(|c| c.item_id != "de.firma.wingame"))
    );
    assert_eq!(
        core.search(&id, "spiel", None, false).await.unwrap().len(),
        1
    );
    assert_eq!(
        core.search(&id, "spiel", None, true).await.unwrap().len(),
        0
    );

    // Product page: country profile DE picks USK, texts only as text.
    let p = core.product(&id, "de.firma.tool").await.unwrap();
    assert_eq!(p.age.label, "USK ab 12 Jahren");
    assert!(p.installable, "{:?}", p.blocked_reason);
    assert!(
        p.description
            .iter()
            .any(|b| b.text.as_deref() == Some("<b>kein HTML</b>"))
    );
    assert!(p.description.iter().any(|b| b.kind == "unsupported"));
    assert_eq!(p.release.as_ref().unwrap().seq, 1);
    assert!(
        core.product(&id, "de.firma.wingame")
            .await
            .unwrap()
            .blocked_reason
            .is_some()
    );

    // Install.
    let lib = core
        .install(&id, "de.firma.tool", &InstallOptions::default())
        .await
        .unwrap();
    assert_eq!(lib.state, LifecycleState::Installed);
    let dir = Path::new(&lib.install_dir).to_owned();
    assert_eq!(std::fs::read(dir.join("bin/tool")).unwrap(), APP);
    let apps = tmp.path().join("client/home/.local/share/applications");
    assert_eq!(count(&apps), 2);
    assert!(
        core.product(&id, "de.firma.tool")
            .await
            .unwrap()
            .card
            .installed
    );

    // Without a delegation the store operator is the publisher: launch without a prompt.
    core.launch(&id, "de.firma.tool", None, false, false)
        .await
        .unwrap();
    wait_exit(&core).await;
    core.launch(&id, "de.firma.tool", None, true, false)
        .await
        .unwrap();
    wait_exit(&core).await;

    // New release → delta sync → update detected → update.
    s.add_release(
        "de.firma.tool",
        2,
        "2.0",
        &[("bin/tool", APP), ("data/readme.txt", b"Version 2")],
        json!([{"type": "shortcut", "launch": "default"}]),
        None,
        None,
    );
    s.publish();
    assert_eq!(core.sync(&id).await.unwrap().method, "delta");
    let lv = core.check_updates(&id).await.unwrap();
    assert_eq!(lv[0].state, LifecycleState::UpdateAvailable);
    assert_eq!(lv[0].update.as_ref().unwrap().version, "2.0");

    // Background download while the app is running; switch-over only after it ends.
    core.launch(&id, "de.firma.tool", None, false, false)
        .await
        .unwrap();
    let dl = core.download_update(&id, "de.firma.tool").await.unwrap();
    assert!(matches!(
        dl.state,
        LifecycleState::Running | LifecycleState::UpdateReady
    ));
    if core.apply_update(&id, "de.firma.tool").await.is_ok() {
        // The app had already exited – fine.
    } else {
        let ev = wait_exit(&core).await;
        assert!(ev.iter().any(|e| e.update_applied));
    }
    let lib = core.library().await.unwrap().remove(0);
    assert_eq!(lib.seq, 2);
    assert!(lib.can_rollback);
    assert_eq!(
        std::fs::read_to_string(dir.join("data/readme.txt")).unwrap(),
        "Version 2"
    );
    assert_eq!(
        count(&apps),
        1,
        "the new release's steps replace the old ones"
    );

    // Rollback and forward again.
    let back = core.rollback(&id, "de.firma.tool").await.unwrap();
    assert_eq!(back.seq, 1);
    assert_eq!(count(&apps), 2);
    core.check_updates(&id).await.unwrap();
    assert_eq!(core.update(&id, "de.firma.tool").await.unwrap().seq, 2);

    // A required update blocks launching.
    s.add_release(
        "de.firma.tool",
        3,
        "3.0",
        &[("bin/tool", APP), ("data/readme.txt", b"V3")],
        json!([]),
        Some(json!({"type": "security"})),
        None,
    );
    s.publish();
    core.sync(&id).await.unwrap();
    core.check_updates(&id).await.unwrap();
    let lib = core.library().await.unwrap().remove(0);
    // A required update does not block: "Update and launch", old version after a warning.
    assert_eq!(lib.state, LifecycleState::UpdateRequired);
    let n = lib.update_required.as_ref().unwrap();
    assert!(n.security && n.can_start_outdated);
    assert!(matches!(
        core.launch(&id, "de.firma.tool", None, true, false).await,
        Err(ClientError::NeedsUpdate {
            security: true,
            can_start_outdated: true,
            ..
        })
    ));
    core.launch(&id, "de.firma.tool", None, true, true)
        .await
        .unwrap();
    wait_exit(&core).await;
    core.update(&id, "de.firma.tool").await.unwrap();
    core.launch(&id, "de.firma.tool", None, true, false)
        .await
        .unwrap();
    wait_exit(&core).await;

    // Repair downloads only broken chunks again.
    std::fs::write(dir.join("data/readme.txt"), b"XX").unwrap();
    assert!(!core.verify(&id, "de.firma.tool").await.unwrap());
    assert_eq!(
        core.library().await.unwrap()[0].state,
        LifecycleState::Damaged
    );
    assert_eq!(core.repair(&id, "de.firma.tool").await.unwrap(), 1);
    assert!(core.verify(&id, "de.firma.tool").await.unwrap());

    // Uninstall with a backup of the saves.
    let saves = tmp
        .path()
        .join("client/home/.local/share/TestSaves/de.firma.tool");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("slot1.sav"), b"save").unwrap();
    let warnings = core
        .uninstall(&id, "de.firma.tool", SaveChoice::Backup)
        .await
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(!dir.exists());
    assert!(!saves.exists());
    assert_eq!(count(&apps), 0);
    assert!(core.library().await.unwrap().is_empty());
    let backups = tmp.path().join("client/data/save-backups");
    assert!(walk_has(&backups, "slot1.sav"));

    // Removed item: "No longer available".
    s.items.remove("de.firma.wingame");
    s.publish();
    let r = core.sync(&id).await.unwrap();
    assert!(r.removed.iter().any(|n| n == "items/de.firma.wingame"));
    assert!(core.product(&id, "de.firma.wingame").await.is_err());
}

fn walk_has(dir: &Path, name: &str) -> bool {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten().any(|e| {
                let p = e.path();
                p.file_name().is_some_and(|n| n == name) || (p.is_dir() && walk_has(&p, name))
            })
        })
        .unwrap_or(false)
}

async fn wait_exit<T: fsip_client_core::net::Transport>(
    core: &fsip_client_core::ClientCore<T>,
) -> Vec<fsip_client_core::process::ExitEvent> {
    for _ in 0..200 {
        let ev = core.poll_processes().await;
        if !ev.is_empty() {
            return ev;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("app does not exit");
}

#[tokio::test]
async fn licensed_content_with_wrapped_keys() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let mut s = TestStore::new(&net, "store.example");
    s.add_item(
        "de.indie.game",
        "Spiel",
        &[("linux", "x64")],
        json!({"entry": {"access": "purchase"}}),
    );
    s.add_release(
        "de.indie.game",
        5,
        "1.0",
        &[("game", APP)],
        json!([]),
        None,
        Some("ABCD-EFGH"),
    );
    s.publish();
    let (core, _) = test_core(
        &tmp.path().join("client"),
        &net,
        fsip_policy::Policy::default(),
    )
    .unwrap();
    let id: ServerId = core
        .add_server("store.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core.sync(&id).await.unwrap();
    // No content without a license key.
    assert!(
        core.install(&id, "de.indie.game", &InstallOptions::default())
            .await
            .is_err()
    );
    // Wrong key: only "License key invalid".
    let bad = InstallOptions {
        license_key: Some("ABCD-EFGX".into()),
        ..Default::default()
    };
    let e = core.install(&id, "de.indie.game", &bad).await.unwrap_err();
    assert!(e.to_string().contains("license key"), "{e}");
    let ok = InstallOptions {
        license_key: Some("abcd efgh".into()),
        ..Default::default()
    };
    let lib = core.install(&id, "de.indie.game", &ok).await.unwrap();
    // Delegated content: publisher signature verified → no confirmation dialog.
    core.launch(&id, "de.indie.game", None, false, false)
        .await
        .unwrap();
    wait_exit(&core).await;
    assert_eq!(
        std::fs::read(Path::new(&lib.install_dir).join("game")).unwrap(),
        APP
    );
}
