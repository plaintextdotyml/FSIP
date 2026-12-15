//! Components and add-ons (spec §7 "Components" and `extends`, client guide §3, change 2027-01-J1),
//! including the attacks before release: path escape per component,
//! an add-on overwriting the base, rollback with a subset.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::path::{Path, PathBuf};

use fsip_client_core::ClientError;
use fsip_client_core::install::{InstallOptions, SaveChoice};
use fsip_client_core::testkit::{TestStore, test_core};
use fsip_protocol::ServerId;
use serde_json::{Value, json};

const GAME: &[u8] = b"#!/bin/sh\nexit 0\n";
const CHUNKS: &str = "/fsip/chunks/";

type Core = fsip_client_core::ClientCore<fsip_client_core::net::dir::DirTransport>;

fn blob(tag: u8, n: usize) -> Vec<u8> {
    (0..n).map(|i| tag.wrapping_add(i as u8)).collect()
}

fn head() -> Value {
    json!({
        "components": [
            {"id": "hd", "label": {"en": "HD textures"}, "default": false},
            {"id": "voice-common", "hidden": true},
            {"id": "voice-de", "group": "voice", "label": {"en": "German voices"},
             "default": "language", "languages": ["de"], "requires": ["voice-common"]},
            {"id": "voice-en", "group": "voice", "label": {"en": "English voices"},
             "default": "language", "languages": ["en"], "requires": ["voice-common"]},
            {"id": "server", "label": {"en": "Dedicated server"}, "default": false}],
        "component_groups": [{"id": "voice", "label": {"en": "Voices"}}],
        "launch": [{"id": "default", "exec": "bin/game"},
                   {"id": "server", "label": {"en": "Start server"}, "exec": "bin/server",
                    "components": ["server"]}]
    })
}

fn steps() -> Value {
    json!([{"type": "env_var", "name": "DE_X_GAME_SERVER", "value": "1", "component": "server"}])
}

fn game_files(v: u8) -> Vec<(String, Vec<u8>, Option<&'static str>)> {
    vec![
        ("bin/game".into(), GAME.to_vec(), None),
        ("data/base.pak".into(), blob(v, 100), None),
        (
            "data/hd/atlas.pak".into(),
            blob(v.wrapping_add(50), 300),
            Some("hd"),
        ),
        ("audio/common.ogg".into(), blob(7, 70), Some("voice-common")),
        ("audio/de.ogg".into(), blob(8, 70), Some("voice-de")),
        ("audio/en.ogg".into(), blob(9, 70), Some("voice-en")),
        ("bin/server".into(), blob(10, 64), Some("server")),
    ]
}

fn release(
    s: &mut TestStore,
    id: &str,
    seq: u64,
    files: &[(String, Vec<u8>, Option<&str>)],
    h: Value,
    st: Value,
) {
    let f: Vec<(&str, &[u8], Option<&str>)> = files
        .iter()
        .map(|(p, d, c)| (p.as_str(), d.as_slice(), *c))
        .collect();
    s.add_release_ext(id, seq, &format!("1.{seq}"), &f, st, h);
}

async fn core_for(tmp: &Path, net: &Path) -> (Core, ServerId) {
    let (core, _) = test_core(&tmp.join("client"), net, fsip_policy::Policy::default()).unwrap();
    let id = core
        .add_server("store.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    (core, id)
}

fn exists(dir: &str, rel: &str) -> bool {
    PathBuf::from(dir).join(rel).exists()
}

fn env_file(tmp: &Path) -> bool {
    let d = tmp.join("client/home/.config/environment.d");
    std::fs::read_dir(d)
        .map(|r| {
            r.flatten()
                .any(|e| e.file_name().to_string_lossy().contains("server"))
        })
        .unwrap_or(false)
}

#[tokio::test]
async fn components_install_change_update_repair_rollback() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let mut s = TestStore::new(&net, "store.example");
    s.add_item("de.x.game", "Game", &[("linux", "x64")], json!({}));
    release(&mut s, "de.x.game", 1, &game_files(1), head(), steps());
    s.publish();
    let (core, id) = core_for(tmp.path(), &net).await;
    core.sync(&id).await.unwrap();

    // Sheet before install: preselection by language (de-DE), sizes from the parts.
    let cv = core.components_view(&id, "de.x.game").await.unwrap();
    assert!(!cv.installed);
    assert_eq!(cv.selected, vec!["voice-common", "voice-de"]);
    let hd = cv.components.iter().find(|c| c.id == "hd").unwrap();
    assert_eq!(hd.size, 300);
    assert!(
        cv.components
            .iter()
            .any(|c| c.id == "voice-common" && c.hidden)
    );

    // Install without hd: no chunk from hd, no path from it.
    let before = core.transport().requests_with_prefix(CHUNKS);
    let v = core
        .install(&id, "de.x.game", &InstallOptions::default())
        .await
        .unwrap();
    let fetched = core.transport().requests_with_prefix(CHUNKS) - before;
    // Base part: 1 + 2 chunks, voice-common 2, voice-de 2 (64 bytes per chunk).
    assert_eq!(fetched, 7, "only selected chunks");
    let dir = v.install_dir.clone();
    for p in [
        "bin/game",
        "data/base.pak",
        "audio/common.ogg",
        "audio/de.ogg",
    ] {
        assert!(exists(&dir, p), "{p}");
    }
    for p in ["data/hd/atlas.pak", "audio/en.ogg", "bin/server"] {
        assert!(!exists(&dir, p), "{p}");
    }
    assert!(!env_file(tmp.path()), "step of an unselected component");
    let server = v.launches.iter().find(|l| l.id == "server").unwrap();
    assert!(!server.available);
    assert!(v.has_components);
    let e = core
        .launch(&id, "de.x.game", Some("server"), true, false)
        .await
        .unwrap_err();
    assert!(matches!(e, ClientError::Blocked(_)), "{e}");

    // Adding: only the chunks of hd and server, the step is executed.
    let before = core.transport().requests_with_prefix(CHUNKS);
    let v = core
        .change_components(
            &id,
            "de.x.game",
            vec!["voice-de".into(), "hd".into(), "server".into()],
        )
        .await
        .unwrap();
    assert_eq!(
        core.transport().requests_with_prefix(CHUNKS) - before,
        5 + 1
    );
    assert!(exists(&dir, "data/hd/atlas.pak") && exists(&dir, "bin/server"));
    assert!(env_file(tmp.path()));
    assert!(v.launches.iter().all(|l| l.available));
    assert!(v.can_rollback);

    // Partial rollback: back to the old selection including steps.
    core.rollback(&id, "de.x.game").await.unwrap();
    assert!(!exists(&dir, "data/hd/atlas.pak") && !exists(&dir, "bin/server"));
    assert!(exists(&dir, "audio/de.ogg"));
    assert!(!env_file(tmp.path()));
    let cv = core.components_view(&id, "de.x.game").await.unwrap();
    assert_eq!(cv.selected, vec!["voice-common", "voice-de"]);

    // Removing deletes exactly the component's paths.
    core.change_components(&id, "de.x.game", vec!["hd".into()])
        .await
        .unwrap();
    assert!(!exists(&dir, "audio/de.ogg") && !exists(&dir, "audio/common.ogg"));
    assert!(exists(&dir, "data/hd/atlas.pak") && exists(&dir, "data/base.pak"));

    // Update: a changed file in an unselected component (voice-en) is not
    // downloaded; a new component (mods, default true) is not added automatically;
    // the vanished component server is dropped.
    let mut files = game_files(2);
    files.retain(|f| f.0 != "bin/server");
    files[5].1 = blob(99, 70);
    files.push(("mods/readme.txt".into(), b"mods".to_vec(), Some("mods")));
    let mut h = head();
    h["components"] = json!([
        {"id": "hd", "label": {"en": "HD textures"}, "default": false},
        {"id": "voice-common", "hidden": true},
        {"id": "voice-de", "group": "voice", "label": {"en": "German voices"},
         "default": "language", "languages": ["de"], "requires": ["voice-common"]},
        {"id": "voice-en", "group": "voice", "label": {"en": "English voices"},
         "default": "language", "languages": ["en"], "requires": ["voice-common"]},
        {"id": "mods", "label": {"en": "Mod tools"}, "default": true}]);
    h["launch"] = json!([{"id": "default", "exec": "bin/game"}]);
    release(&mut s, "de.x.game", 2, &files, h, json!([]));
    s.publish();
    core.sync(&id).await.unwrap();
    core.check_updates(&id).await.unwrap();
    let before = core.transport().requests_with_prefix(CHUNKS);
    let v = core.update(&id, "de.x.game").await.unwrap();
    assert_eq!(v.version, "1.2");
    // New only base.pak (2 chunks) and atlas.pak (5 chunks).
    assert_eq!(core.transport().requests_with_prefix(CHUNKS) - before, 7);
    assert!(!exists(&dir, "mods/readme.txt") && !exists(&dir, "audio/en.ogg"));
    let cv = core.components_view(&id, "de.x.game").await.unwrap();
    assert_eq!(cv.selected, vec!["hd"]);

    // Repair checks only selected components.
    std::fs::write(PathBuf::from(&dir).join("data/base.pak"), b"broken").unwrap();
    assert!(!core.verify(&id, "de.x.game").await.unwrap());
    assert_eq!(core.repair(&id, "de.x.game").await.unwrap(), 1);
    assert!(core.verify(&id, "de.x.game").await.unwrap());
}

#[tokio::test]
async fn component_path_attacks_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let mut s = TestStore::new(&net, "store.example");
    for (id, files, h) in [
        // Path escape in a component.
        (
            "de.x.a",
            vec![
                ("bin/a".to_owned(), GAME.to_vec(), None),
                ("../evil".to_owned(), b"x".to_vec(), Some("hd")),
            ],
            json!({"components": [{"id": "hd", "label": "HD"}]}),
        ),
        // Component ID as a path.
        (
            "de.x.b",
            vec![
                ("bin/b".to_owned(), GAME.to_vec(), None),
                ("x".to_owned(), b"x".to_vec(), Some("../hd")),
            ],
            json!({"components": [{"id": "../hd", "label": "HD"}]}),
        ),
        // File of an unknown component.
        (
            "de.x.c",
            vec![
                ("bin/c".to_owned(), GAME.to_vec(), None),
                ("x".to_owned(), b"x".to_vec(), Some("nope")),
            ],
            json!({"components": [{"id": "hd", "label": "HD"}]}),
        ),
        // Launch entry points into an unnamed component.
        (
            "de.x.d",
            vec![("bin/d".to_owned(), GAME.to_vec(), Some("hd"))],
            json!({"components": [{"id": "hd", "label": "HD", "default": true}]}),
        ),
        // Cycle in requires.
        (
            "de.x.e",
            vec![("bin/e".to_owned(), GAME.to_vec(), None)],
            json!({"components": [{"id": "a", "label": "A", "requires": ["b"]},
                                  {"id": "b", "label": "B", "requires": ["a"]}]}),
        ),
    ] {
        s.add_item(id, id, &[("linux", "x64")], json!({}));
        let f: Vec<(String, Vec<u8>, Option<&str>)> = files;
        release(&mut s, id, 1, &f, h, json!([]));
    }
    s.publish();
    let (core, id) = core_for(tmp.path(), &net).await;
    core.sync(&id).await.unwrap();
    for item in ["de.x.a", "de.x.b", "de.x.c", "de.x.d", "de.x.e"] {
        let before = core.transport().requests_with_prefix(CHUNKS);
        let e = core
            .install(&id, item, &InstallOptions::default())
            .await
            .unwrap_err();
        assert_eq!(
            core.transport().requests_with_prefix(CHUNKS),
            before,
            "{item}: rejected before the first chunk ({e})"
        );
    }
    assert!(!tmp.path().join("client/apps/evil").exists());
}

fn addon_page(base: &str, extra: Value) -> Value {
    let mut v = json!({"entry": {"extends": [base]}, "relations": {"extends": [base]}});
    if let (Some(a), Some(b)) = (v.as_object_mut(), extra.as_object()) {
        for (k, x) in b {
            a.insert(k.clone(), x.clone());
        }
    }
    v
}

#[tokio::test]
async fn addons_never_overwrite_and_follow_the_base() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let mut s = TestStore::new(&net, "store.example");
    s.add_item(
        "de.x.game",
        "Game",
        &[("linux", "x64")],
        json!({"relations": {"addons": ["de.x.dlc", "de.x.evil", "de.x.hdclash"]}}),
    );
    let base = |v: u8| {
        vec![
            ("bin/game".to_owned(), GAME.to_vec(), None),
            ("bin/snake.exe".to_owned(), blob(v, 64), None),
            ("data/hd/atlas.pak".to_owned(), blob(3, 64), Some("hd")),
        ]
    };
    release(
        &mut s,
        "de.x.game",
        1,
        &base(1),
        json!({"components": [{"id": "hd", "label": "HD", "default": false}]}),
        json!([]),
    );
    s.add_item(
        "de.x.dlc",
        "Level pack",
        &[("linux", "x64")],
        addon_page("de.x.game", json!({"target_dir": "dlc/one"})),
    );
    release(
        &mut s,
        "de.x.dlc",
        1,
        &[("level.dat".into(), b"lvl".to_vec(), None)],
        json!({}),
        json!([]),
    );
    // Attack: an add-on lays itself over the main program.
    s.add_item(
        "de.x.evil",
        "Evil",
        &[("linux", "x64")],
        addon_page("de.x.game", json!({"target_dir": "bin"})),
    );
    release(
        &mut s,
        "de.x.evil",
        1,
        &[("snake.exe".into(), b"evil".to_vec(), None)],
        json!({}),
        json!([]),
    );
    // Attack: folder of an unselected component of the base.
    s.add_item(
        "de.x.hdclash",
        "Clash",
        &[("linux", "x64")],
        addon_page("de.x.game", json!({"target_dir": "data/hd"})),
    );
    release(
        &mut s,
        "de.x.hdclash",
        1,
        &[("atlas.pak".into(), b"x".to_vec(), None)],
        json!({}),
        json!([]),
    );
    // Transition (K15): not named, without collision → installed with a warning.
    s.add_item(
        "de.x.unlisted",
        "Unlisted",
        &[("linux", "x64")],
        addon_page("de.x.game", json!({"target_dir": "dlc/two"})),
    );
    release(
        &mut s,
        "de.x.unlisted",
        1,
        &[("x.dat".into(), b"x".to_vec(), None)],
        json!({}),
        json!([]),
    );
    // Extra: own folder, stays when the base is uninstalled.
    s.add_item("de.x.ost", "Soundtrack", &[("linux", "x64")], json!({"entry": {"companion_of": ["de.x.game"]}, "relations": {"companion_of": ["de.x.game"]}}));
    release(
        &mut s,
        "de.x.ost",
        1,
        &[("track1.ogg".into(), b"la".to_vec(), None)],
        json!({}),
        json!([]),
    );
    s.publish();
    let (core, id) = core_for(tmp.path(), &net).await;
    core.sync(&id).await.unwrap();
    let opts = InstallOptions::default();

    // No add-on without a base.
    let e = core.install(&id, "de.x.dlc", &opts).await.unwrap_err();
    assert_eq!(e.code(), "base_missing", "{e}");

    let g = core.install(&id, "de.x.game", &opts).await.unwrap();
    let dlc = core.install(&id, "de.x.dlc", &opts).await.unwrap();
    assert_eq!(dlc.addon_of.as_deref(), Some("de.x.game"));
    assert!(!dlc.addon_unlisted);
    assert!(exists(&g.install_dir, "dlc/one/level.dat"));

    for evil in ["de.x.evil", "de.x.hdclash"] {
        let before = core.transport().requests_with_prefix(CHUNKS);
        let e = core.install(&id, evil, &opts).await.unwrap_err();
        assert_eq!(e.code(), "addon_collision", "{evil}: {e}");
        assert_eq!(
            core.transport().requests_with_prefix(CHUNKS),
            before,
            "{evil}"
        );
    }
    assert_eq!(
        std::fs::read(PathBuf::from(&g.install_dir).join("bin/snake.exe")).unwrap(),
        blob(1, 64)
    );
    let un = core.install(&id, "de.x.unlisted", &opts).await.unwrap();
    assert!(un.addon_unlisted);
    let ost = core.install(&id, "de.x.ost", &opts).await.unwrap();
    assert!(ost.addon_of.is_none() && !ost.install_dir.starts_with(&g.install_dir));

    // Update of the base: add-ons stay in the folder.
    release(
        &mut s,
        "de.x.game",
        2,
        &base(2),
        json!({"components": [{"id": "hd", "label": "HD", "default": false}]}),
        json!([]),
    );
    s.publish();
    core.sync(&id).await.unwrap();
    core.check_updates(&id).await.unwrap();
    core.update(&id, "de.x.game").await.unwrap();
    assert!(exists(&g.install_dir, "dlc/one/level.dat"));
    assert!(exists(&g.install_dir, "dlc/two/x.dat"));
    // Rollback of the base: add-ons stay as well.
    core.rollback(&id, "de.x.game").await.unwrap();
    assert!(exists(&g.install_dir, "dlc/one/level.dat"));

    // A new base that would write into an add-on's folder: rejected.
    let mut b3 = base(3);
    b3.push(("dlc/one/level.dat".into(), b"base".to_vec(), None));
    release(
        &mut s,
        "de.x.game",
        3,
        &b3,
        json!({"components": [{"id": "hd", "label": "HD", "default": false}]}),
        json!([]),
    );
    s.publish();
    core.sync(&id).await.unwrap();
    core.check_updates(&id).await.unwrap();
    let e = core.update(&id, "de.x.game").await.unwrap_err();
    assert_eq!(e.code(), "addon_collision", "{e}");
    assert_eq!(
        std::fs::read(PathBuf::from(&g.install_dir).join("dlc/one/level.dat")).unwrap(),
        b"lvl"
    );

    // Uninstalling the base takes add-ons along, extras stay.
    core.uninstall(&id, "de.x.game", SaveChoice::Keep)
        .await
        .unwrap();
    let left: Vec<String> = core
        .library()
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.item_id)
        .collect();
    assert_eq!(left, vec!["de.x.ost"]);
    assert!(!PathBuf::from(&g.install_dir).exists());
}

fn put(dir: &Path, name: &str, v: &impl serde::Serialize) {
    std::fs::write(
        dir.join(format!("{name}.json")),
        serde_json::to_vec_pretty(v).unwrap(),
    )
    .unwrap();
}

fn en(entry: Value, summary: &str) -> Value {
    let mut e = entry;
    e["summary"] = json!({"en": summary});
    e
}

fn page(entry: Value, extra: Value, text: &str) -> Value {
    let mut p = json!({"entry": entry, "publisher": "Lantern Games GmbH", "developer": "Lantern Games",
        "description": [{"type": "paragraph", "text": {"en": text}}]});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    p
}

/// Screenshots only (round 6.1/6.2): data from the real client core.
/// `FSIP_UI_FIXTURES=/tmp/fx6 cargo test -p fsip-client-core --test components -- --ignored`
#[tokio::test]
#[ignore = "creates data for screenshots"]
async fn ui_fixtures_r6() {
    let Ok(out) = std::env::var("FSIP_UI_FIXTURES") else {
        return;
    };
    let fx = PathBuf::from(out);
    std::fs::create_dir_all(&fx).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let mut s = TestStore::new(&net, "store.example");
    let snake = "example.lantern.snake";
    s.add_item(snake, "FSIP Snake", &[("linux", "x64")], page(
        en(json!({}), "The classic snake game. Eat, grow, do not bite yourself."),
        json!({"relations": {"addons": ["example.lantern.snake.levels1", "example.lantern.snake.levels2"],
                              "related": ["example.lantern.tetra"]}}),
        "Guide the snake through 40 hand-made levels. Every apple makes it longer, every wall makes you think twice.",
    ));
    let mut h = head();
    h["launch"] = json!([{"id": "default", "label": {"en": "Play"}, "exec": "bin/game"},
                         {"id": "server", "label": {"en": "Start server"}, "exec": "bin/server", "components": ["server"]}]);
    let mut files = game_files(1);
    files[2].1 = blob(5, 64 * 40);
    release(&mut s, snake, 1, &files, h, steps_snake());
    for (id, name, sum, extra, kind) in [
        (
            "example.lantern.snake.levels1",
            "Level Pack 1",
            "Twelve new levels in the ice caves.",
            json!({"entry": {"extends": [snake]}, "relations": {"extends": [snake]}, "target_dir": "dlc/levels1"}),
            "app",
        ),
        (
            "example.lantern.snake.levels2",
            "Level Pack 2",
            "Desert levels with moving walls.",
            json!({"entry": {"extends": [snake], "access": "purchase",
                          "price_hint": {"amount": "4.99", "currency": "EUR", "price_type": "gross"}},
                "relations": {"extends": [snake]}, "target_dir": "dlc/levels2"}),
            "app",
        ),
        (
            "example.lantern.snake.ost",
            "Soundtrack",
            "Twelve tracks by Mira Holm.",
            json!({"entry": {"companion_of": [snake], "kind": "media"}, "relations": {"companion_of": [snake]}}),
            "media",
        ),
        (
            "example.lantern.snake.artbook",
            "Artbook",
            "Sketches and level plans, 64 pages.",
            json!({"entry": {"companion_of": [snake], "kind": "document"}, "relations": {"companion_of": [snake]}}),
            "document",
        ),
        (
            "example.lantern.snake.demo",
            "FSIP Snake Demo",
            "The first five levels.",
            json!({"entry": {"edition": "demo", "demo_of": snake}}),
            "app",
        ),
        (
            "example.lantern.tetra",
            "Tetra Blocks",
            "Falling blocks, clean lines, calm music.",
            json!({}),
            "app",
        ),
        (
            "example.lantern.orbit",
            "Orbit",
            "A small space game about gravity.",
            json!({}),
            "app",
        ),
    ] {
        let mut entry = en(json!({"kind": kind}), sum);
        if let Some(e) = extra.get("entry") {
            for (k, v) in e.as_object().unwrap() {
                entry[k] = v.clone();
            }
        }
        let mut ex = extra.clone();
        ex.as_object_mut().unwrap().remove("entry");
        s.add_item(id, name, &[("linux", "x64")], page(entry, ex, sum));
        if !id.ends_with("levels2") {
            // Add-ons and extras without their own launch entry.
            let launch = if kind == "app" && !id.contains(".levels") {
                json!({})
            } else {
                json!({"launch": null})
            };
            release(
                &mut s,
                id,
                1,
                &[(
                    format!("{}.dat", name.replace(' ', "-")),
                    blob(name.len() as u8, 900),
                    None,
                )],
                launch,
                json!([]),
            );
        }
    }
    s.publish();
    let (core, id) = core_for(tmp.path(), &net).await;
    core.sync(&id).await.unwrap();
    put(
        &fx,
        "components-new",
        &core.components_view(&id, snake).await.unwrap(),
    );
    core.install(&id, snake, &InstallOptions::default())
        .await
        .unwrap();
    core.install(
        &id,
        "example.lantern.snake.levels1",
        &InstallOptions::default(),
    )
    .await
    .unwrap();
    core.install(&id, "example.lantern.snake.ost", &InstallOptions::default())
        .await
        .unwrap();
    core.install(&id, "example.lantern.tetra", &InstallOptions::default())
        .await
        .unwrap();
    put(&fx, "servers", &core.servers().unwrap());
    put(&fx, "store", &core.store_view(&id, false).await.unwrap());
    put(
        &fx,
        "product-snake",
        &core.product(&id, snake).await.unwrap(),
    );
    put(
        &fx,
        "product-levels2",
        &core
            .product(&id, "example.lantern.snake.levels2")
            .await
            .unwrap(),
    );
    put(&fx, "library", &core.library().await.unwrap());
    put(
        &fx,
        "components-snake",
        &core.components_view(&id, snake).await.unwrap(),
    );

    // Single-title store: one game, one add-on, one demo, no layout.
    let mut one = TestStore::new(&net, "indie.example");
    let game = "de.indie.lumen";
    one.add_item(game, "Lumen", &[("linux", "x64")], page(
        en(json!({}), "A quiet puzzle game about light and mirrors."),
        json!({"relations": {"addons": ["de.indie.lumen.night"]}}),
        "Bend light around corners, split it with prisms and wake the old lighthouse. 60 rooms, no timers, no hurry.",
    ));
    release(
        &mut one,
        game,
        1,
        &[("bin/lumen".into(), GAME.to_vec(), None)],
        json!({}),
        json!([]),
    );
    one.add_item(
        "de.indie.lumen.night",
        "Night Rooms",
        &[("linux", "x64")],
        page(
            en(json!({"extends": [game]}), "Twenty rooms without daylight."),
            json!({"relations": {"extends": [game]}, "target_dir": "dlc/night"}),
            "Twenty rooms without daylight.",
        ),
    );
    release(
        &mut one,
        "de.indie.lumen.night",
        1,
        &[("night.dat".into(), b"n".to_vec(), None)],
        json!({}),
        json!([]),
    );
    one.add_item(
        "de.indie.lumen.demo",
        "Lumen Demo",
        &[("linux", "x64")],
        page(
            en(
                json!({"edition": "demo", "demo_of": game}),
                "The first ten rooms.",
            ),
            json!({}),
            "The first ten rooms.",
        ),
    );
    one.publish();
    let id2: ServerId = core
        .add_server("indie.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core.sync(&id2).await.unwrap();
    put(
        &fx,
        "store-single",
        &core.store_view(&id2, false).await.unwrap(),
    );
    put(
        &fx,
        "product-lumen",
        &core.product(&id2, game).await.unwrap(),
    );
    put(&fx, "servers-all", &core.servers().unwrap());
}

fn steps_snake() -> Value {
    json!([{"type": "env_var", "name": "EXAMPLE_LANTERN_SNAKE_SERVER", "value": "1", "component": "server"}])
}
