//! Access areas (`spaces@1`) and the `members` area (`realms@1`) when publishing:
//! sealing, pointers, link files, epochs, leak check (plan 6.6, 1.7 CLI).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use base64::Engine;
use common::*;
use fsip_cli::access::{self, Tier};
use fsip_cli::commands::release;
use fsip_protocol::spaces::{LinkFile, SpacePointer};
use fsip_protocol::{Envelope, ItemId, Snapshot};
use fsip_trust::TrustedRoot;
use zeroize::Zeroizing;

fn payload<T: serde::de::DeserializeOwned>(b: &[u8]) -> T {
    serde_json::from_slice(&Envelope::from_slice(b).unwrap().payload_bytes().unwrap()).unwrap()
}

fn secret_of(link: &str) -> [u8; 32] {
    match fsip_protocol::link::FsipLink::parse(link)
        .unwrap()
        .secret
        .unwrap()
    {
        fsip_protocol::link::LinkSecret::Space(s) => s,
        _ => panic!("no s1 secret"),
    }
}

fn public_files(out: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    tree(out)
        .into_iter()
        .filter(|(k, _)| {
            k.starts_with("fsip/pub/")
                && !k.starts_with("fsip/pub/sealed/")
                && !k.starts_with("fsip/pub/links/")
        })
        .collect()
}

#[test]
fn areas_sealing_links_epochs_and_leaks() {
    let tmp = tempfile::tempdir().unwrap();
    let p = new_store(tmp.path(), "store.example", vec![]);
    add_item(&p, "de.x.public", "app", None);
    add_item(&p, "de.x.memberapp", "app", None);
    add_item(&p, "de.x.bonuschapter", "document", None);
    let mut pw = pw();
    let sp = access::create(&p, "patrons", "Patrons", Tier::Static, &mut pw).unwrap();
    access::place(&p, &ItemId::new("de.x.bonuschapter"), Some("patrons")).unwrap();
    access::place(&p, &ItemId::new("de.x.memberapp"), Some("members")).unwrap();
    // Release of a free item in the area: encrypted, keys in the manifest.
    let build = tmp.path().join("build");
    write(&build, "chapter.pdf", &noise(200_000, 7));
    let r = release::run(
        &p,
        &release_opts("de.x.bonuschapter", "1.0.0", "any", "any", &build),
        &mut pw,
    )
    .unwrap();
    assert!(r.new_epoch.is_some(), "chunks encrypted");
    // Weak passphrase → rejected, generated → accepted.
    assert!(
        access::new_link(
            &p,
            "patrons",
            "store.example",
            "",
            Some("password123"),
            false,
            None,
            None,
            &mut pw
        )
        .is_err()
    );
    let l1 = access::new_link(
        &p,
        "patrons",
        "store.example",
        "Patreon",
        None,
        true,
        None,
        Some(ItemId::new("de.x.bonuschapter")),
        &mut pw,
    )
    .unwrap();
    let l2 = access::new_link(
        &p,
        "patrons",
        "store.example",
        "plain",
        None,
        false,
        None,
        None,
        &mut pw,
    )
    .unwrap();
    assert!(l1.link.contains("#s1."));
    let out = out_dir(tmp.path());
    publish(&p, &out);

    // Leak test: no name, no ID of the hidden items in public files.
    for (path, bytes) in public_files(&out) {
        let mut texts = vec![String::from_utf8_lossy(&bytes).into_owned()];
        if let Ok(env) = Envelope::from_slice(&bytes) {
            texts.push(String::from_utf8_lossy(&env.payload_bytes().unwrap()).into_owned());
        }
        for needle in [
            "de.x.bonuschapter",
            "Name de.x.bonuschapter",
            "de.x.memberapp",
            "Name de.x.memberapp",
            "patrons",
            "Patrons",
        ] {
            assert!(
                !texts.iter().any(|t| t.contains(needle)),
                "{needle} in {path}"
            );
        }
    }
    // `members`: own tree with `realm`, pointer in the timestamp.
    let ts: fsip_protocol::Timestamp =
        payload(&std::fs::read(out.join("fsip/pub/timestamp.json")).unwrap());
    let mptr = ts.members_pointer().unwrap();
    let mroot: Snapshot = payload(
        &std::fs::read(out.join(format!(
            "fsip/realms/members/snapshot/{}.json",
            mptr.hash.to_hex()
        )))
        .unwrap(),
    );
    assert_eq!(mroot.realm.as_deref(), Some("members"));
    assert!(
        mroot
            .files
            .as_ref()
            .unwrap()
            .contains_key("items/de.x.memberapp")
    );
    assert!(out.join("fsip/realms/members/pointer.json").exists());

    // Like a client: open the link, check the pointer, unseal and verify the root.
    let root1 = std::fs::read(p.root_path(1)).unwrap();
    let sid = p.server_id().unwrap();
    let trusted = TrustedRoot::bootstrap(&root1, &sid).unwrap();
    let open_space = |link: &str, pass: Option<&str>| {
        let secret = secret_of(link);
        let loc = fsip_trust::spaces::link_locator(&secret, &sid);
        let f: LinkFile = serde_json::from_slice(
            &std::fs::read(out.join(format!("fsip/pub/links/{loc}.json"))).ok()?,
        )
        .unwrap();
        fsip_trust::spaces::open_link(&secret, &sid, &f, pass).ok()
    };
    assert!(open_space(&l1.link, None).is_none(), "passphrase required");
    let payload1 = open_space(&l1.link, l1.passphrase.as_deref().map(|s| s.as_str())).unwrap();
    assert_eq!(payload1.space, sp.id);
    let ptr_bytes =
        std::fs::read(out.join(format!("fsip/pub/spaces/{}/pointer.json", sp.id))).unwrap();
    let now = fsip_protocol::UtcTime::now_system();
    let ptr: SpacePointer =
        fsip_trust::verify_space_pointer(&trusted, &ptr_bytes, &sp.id, None, now).unwrap();
    let keys = payload1.keys.clone();
    let key_for = |e: u32| fsip_trust::spaces::key_of(&keys, e);
    let sealed_root =
        std::fs::read(out.join(format!("fsip/pub/sealed/{}", ptr.snapshot.sealed.to_hex())))
            .unwrap();
    let plain_root = fsip_trust::spaces::open(&key_for, &sid, &sp.id, &sealed_root).unwrap();
    let scope = fsip_trust::SnapshotScope::Space(sp.id.clone());
    let root = fsip_trust::verify_scoped_snapshot(
        &trusted,
        &plain_root,
        &ptr.snapshot.plain(),
        &scope,
        None,
        now,
    )
    .unwrap();
    // The public root is not usable as an area root and vice versa.
    let pub_root = std::fs::read(out.join(format!(
        "fsip/pub/snapshot/{}.json",
        ts.snapshot.hash.to_hex()
    )))
    .unwrap();
    assert!(
        fsip_trust::verify_scoped_snapshot(&trusted, &pub_root, &ts.snapshot, &scope, None, now)
            .is_err()
    );
    assert!(
        fsip_trust::verify_snapshot(&trusted, &plain_root, &ptr.snapshot.plain(), None, now)
            .is_err()
    );
    // The area's catalog carries the title; the manifest carries the content keys.
    let sealed = root.sealed.clone().unwrap();
    let cat = fsip_trust::spaces::open(
        &key_for,
        &sid,
        &sp.id,
        &std::fs::read(out.join(format!("fsip/pub/sealed/{}", sealed["catalog/0"].to_hex())))
            .unwrap(),
    )
    .unwrap();
    let cat: fsip_protocol::CatalogPart = payload(&cat);
    assert_eq!(
        cat.title.unwrap(),
        fsip_protocol::LocalizedText::Plain("Patrons".into())
    );
    let (mkey, man) = sealed
        .keys()
        .filter(|k| k.starts_with("manifests/"))
        .find_map(|k| {
            let plain = fsip_trust::spaces::open(
                &key_for,
                &sid,
                &sp.id,
                &std::fs::read(out.join(format!("fsip/pub/sealed/{}", sealed[k].to_hex())))
                    .unwrap(),
            )
            .unwrap();
            let env = Envelope::from_slice(&plain).ok()?;
            (env.payload_type == fsip_protocol::payload_type::MANIFEST)
                .then(|| (k.clone(), payload::<fsip_protocol::ReleaseManifest>(&plain)))
        })
        .unwrap();
    assert!(man.keys.as_ref().is_some_and(|k| !k.is_empty()));

    // Withdraw link 2 and change the epoch: file gone, new root not with the old link.
    let old_keys2 = open_space(&l2.link, None).unwrap().keys;
    access::revoke_link(&p, &l2.locator, true, &mut pw).unwrap();
    // A change so that the catalog changes.
    add_item(&p, "de.x.bonus2", "document", None);
    access::place(&p, &ItemId::new("de.x.bonus2"), Some("patrons")).unwrap();
    publish(&p, &out);
    assert!(
        !out.join(format!("fsip/pub/links/{}.json", l2.locator))
            .exists()
    );
    let ptr2: SpacePointer = payload(
        &std::fs::read(out.join(format!("fsip/pub/spaces/{}/pointer.json", sp.id))).unwrap(),
    );
    assert_eq!(ptr2.epoch, 2);
    let new_root =
        std::fs::read(out.join(format!("fsip/pub/sealed/{}", ptr2.snapshot.sealed.to_hex())))
            .unwrap();
    let old = |e: u32| fsip_trust::spaces::key_of(&old_keys2, e);
    assert!(
        fsip_trust::spaces::open(&old, &sid, &sp.id, &new_root).is_err(),
        "old key does not open the new root"
    );
    // An unchanged manifest keeps epoch 1 and is readable with the old key.
    let new_plain = fsip_trust::spaces::open(
        &|e| {
            fsip_trust::spaces::key_of(
                &open_space(&l1.link, l1.passphrase.as_deref().map(|s| s.as_str()))
                    .unwrap()
                    .keys,
                e,
            )
        },
        &sid,
        &sp.id,
        &new_root,
    )
    .unwrap();
    let r2: Snapshot = payload(&new_plain);
    let mh = r2.sealed.as_ref().unwrap()[&mkey];
    assert_eq!(mh, sealed[&mkey], "unchanged, same name");
    assert!(
        fsip_trust::spaces::open(
            &old,
            &sid,
            &sp.id,
            &std::fs::read(out.join(format!("fsip/pub/sealed/{}", mh.to_hex()))).unwrap()
        )
        .is_ok()
    );

    // Leak: name of an area item in the public description → publishing fails.
    let ip = p.item_path(&ItemId::new("de.x.public"));
    let mut item: serde_json::Value = serde_json::from_slice(&std::fs::read(&ip).unwrap()).unwrap();
    item["summary"] = serde_json::json!("Patrons get de.x.bonuschapter too");
    std::fs::write(&ip, serde_json::to_vec(&item).unwrap()).unwrap();
    let err = fsip_cli::publish::run(
        &p,
        &out,
        fsip_cli::publish::PublishOptions {
            prune: false,
            force_snapshot: false,
            look: true,
        },
        &mut common::pw(),
    );
    let msg = format!("{:?}", err.unwrap_err());
    assert!(msg.contains("leak"), "{msg}");
    let _ = (
        Zeroizing::new(0u8),
        base64::engine::general_purpose::STANDARD.encode(b""),
    );
}
