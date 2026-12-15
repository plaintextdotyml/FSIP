//! Relations, components and start view when packaging and publishing
//! (change 2027-01-J1): mutuality of `extends`/`addons`, collisions before
//! publishing, migration of older projects, reserved item IDs.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_cli::commands::add::{self, AddOptions, RelationEdit};
use fsip_cli::commands::release;
use fsip_cli::error::CliError;
use fsip_cli::publish::{self, PublishOptions};
use fsip_protocol::{Item, ItemId, ReleaseManifest};

fn item(p: &fsip_cli::project::Project, id: &str) -> Item {
    fsip_cli::fsutil::read_json(&p.item_path(&ItemId::new(id))).unwrap()
}

fn relate(
    p: &fsip_cli::project::Project,
    id: &str,
    edit: RelationEdit,
) -> fsip_cli::error::Result<bool> {
    let mut o = AddOptions::for_item(ItemId::new(id));
    o.relations = edit;
    add::run(p, &o)
}

fn try_publish(
    p: &fsip_cli::project::Project,
    out: &std::path::Path,
) -> fsip_cli::error::Result<publish::PublishReport> {
    publish::run(
        p,
        out,
        PublishOptions {
            prune: false,
            force_snapshot: false,
            look: true,
        },
        &mut pw(),
    )
}

#[test]
fn reserved_item_ids_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let p = new_store(tmp.path(), "store.example", vec![]);
    for id in ["fsip", "https", "mailto", "fsip-x"] {
        let mut o = AddOptions::for_item(ItemId::new(id));
        o.kind = Some("app".into());
        o.name = Some("x".into());
        assert!(add::run(&p, &o).is_err(), "{id}");
    }
}

#[test]
fn addons_are_listed_by_the_base_and_never_overwrite() {
    let tmp = tempfile::tempdir().unwrap();
    let p = new_store(tmp.path(), "store.example", vec![]);
    add_item(&p, "de.x.game", "app", None);
    add_item(&p, "de.x.dlc", "app", None);
    add_item(&p, "de.x.evil", "app", None);
    add_item(&p, "de.x.ost", "media", None);
    relate(
        &p,
        "de.x.dlc",
        RelationEdit {
            extends: Some(Some(ItemId::new("de.x.game"))),
            target_dir: Some(Some("dlc/one".into())),
            ..Default::default()
        },
    )
    .unwrap();
    // The base lists the add-on; catalog and product page carry extends.
    let base = item(&p, "de.x.game");
    assert_eq!(
        base.relations.unwrap().addons.unwrap(),
        vec![ItemId::new("de.x.dlc")]
    );
    let dlc = item(&p, "de.x.dlc");
    assert_eq!(dlc.entry.extends, Some(vec![ItemId::new("de.x.game")]));
    relate(
        &p,
        "de.x.ost",
        RelationEdit {
            companion_of: Some(vec![ItemId::new("de.x.game")]),
            ..Default::default()
        },
    )
    .unwrap();
    // Extending itself: rejected.
    assert!(
        relate(
            &p,
            "de.x.game",
            RelationEdit {
                extends: Some(Some(ItemId::new("de.x.game"))),
                ..Default::default()
            }
        )
        .is_err()
    );

    let build = tmp.path().join("game");
    write(&build, "bin/snake.exe", &noise(2000, 1));
    write(&build, "data/hd/atlas.pak", &noise(4000, 2));
    write(&build, "data/base.pak", &noise(1000, 3));
    let rules = tmp.path().join("components.toml");
    std::fs::write(
        &rules,
        "[[component]]\nid = \"hd\"\nlabel = \"HD textures\"\ndefault = false\npaths = [\"data/hd/**\"]\n\n[[component]]\nid = \"server\"\nlabel = \"Dedicated server\"\npaths = [\"bin/server*\"]\n",
    )
    .unwrap();
    let mut o = release_opts("de.x.game", "1.0", "linux", "x64", &build);
    o.components = Some(rules.clone());
    let r = release::run(&p, &o, &mut pw()).unwrap();
    assert_eq!(r.unmatched_components, vec!["server".to_owned()]);
    let (head, parts) = fsip_cli::publish::refs::read_manifest(&p, &r.manifest).unwrap();
    let head: ReleaseManifest = head;
    let comps = head.components.clone().unwrap();
    assert_eq!(comps.len(), 1, "server without a file is dropped");
    assert_eq!(comps[0].size, Some(4000));
    assert_eq!(
        fsip_protocol::components::path_components(&parts)
            .get("data/hd/atlas.pak")
            .cloned()
            .flatten()
            .as_deref(),
        Some("hd")
    );

    let dlc_build = tmp.path().join("dlc");
    write(&dlc_build, "level.dat", b"lvl");
    release::run(
        &p,
        &release_opts("de.x.dlc", "1.0", "linux", "x64", &dlc_build),
        &mut pw(),
    )
    .unwrap();
    let out = out_dir(tmp.path());
    publish(&p, &out);

    // Add-on over an (unselected) component of the base: reported before publishing.
    relate(
        &p,
        "de.x.evil",
        RelationEdit {
            extends: Some(Some(ItemId::new("de.x.game"))),
            target_dir: Some(Some("data/hd".into())),
            ..Default::default()
        },
    )
    .unwrap();
    let e = try_publish(&p, &out).unwrap_err();
    let CliError::Consistency(errs) = e else {
        panic!("{e}")
    };
    assert!(
        errs.iter()
            .any(|m| m.contains("de.x.evil") && m.contains("data/hd/atlas.pak")),
        "{errs:?}"
    );
    relate(
        &p,
        "de.x.evil",
        RelationEdit {
            extends: Some(None),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        !item(&p, "de.x.game")
            .relations
            .unwrap()
            .addons
            .unwrap()
            .iter()
            .any(|x| x.as_str() == "de.x.evil")
    );

    // `addons` without a matching `extends`: error.
    let mut g = item(&p, "de.x.game");
    g.relations
        .as_mut()
        .unwrap()
        .addons
        .as_mut()
        .unwrap()
        .push(ItemId::new("de.x.ost"));
    fsip_cli::fsutil::write_json_pretty(&p.item_path(&ItemId::new("de.x.game")), &g).unwrap();
    let e = try_publish(&p, &out).unwrap_err();
    let CliError::Consistency(errs) = e else {
        panic!("{e}")
    };
    assert!(errs.iter().any(|m| m.contains("de.x.ost")), "{errs:?}");
}

/// Transition (K15): a project from before 2027-01-J1 does not know `addons` and `entry.extends`.
/// The next publish adds `addons` to the base and writes
/// `extends` into the catalog; the project files stay unchanged otherwise.
#[test]
fn old_projects_are_migrated_on_publish() {
    let tmp = tempfile::tempdir().unwrap();
    let p = new_store(tmp.path(), "store.example", vec![]);
    add_item(&p, "de.x.game", "app", None);
    add_item(&p, "de.x.dlc", "app", None);
    // This is what an add-on looked like before: only relations.extends.
    let mut dlc = item(&p, "de.x.dlc");
    dlc.relations = Some(fsip_protocol::item::Relations {
        extends: Some(vec![ItemId::new("de.x.game")]),
        ..Default::default()
    });
    fsip_cli::fsutil::write_json_pretty(&p.item_path(&ItemId::new("de.x.dlc")), &dlc).unwrap();
    let raw = std::fs::read_to_string(p.item_path(&ItemId::new("de.x.dlc"))).unwrap();
    assert!(!raw.contains("addons") && !raw.contains("companion_of"));
    let out = out_dir(tmp.path());
    publish(&p, &out);
    let base = item(&p, "de.x.game");
    assert_eq!(
        base.relations.unwrap().addons.unwrap(),
        vec![ItemId::new("de.x.dlc")]
    );
    // The catalog carries extends.
    let tree = tree(&out);
    let catalog = tree
        .iter()
        .filter(|(k, _)| k.contains("/catalog/"))
        .map(|(_, v)| String::from_utf8_lossy(v).to_string())
        .collect::<Vec<_>>()
        .join("");
    let decoded: String = catalog
        .split('"')
        .filter_map(|s| fsip_protocol::envelope::decode_base64_lenient(s).ok())
        .map(|b| String::from_utf8_lossy(&b).to_string())
        .collect();
    assert!(decoded.contains("\"extends\":[\"de.x.game\"]"), "{decoded}");
}
