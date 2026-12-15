//! Access area end to end: `fsip` publishes a static area, the client
//! accepts the link (without network), unlocks with a passphrase after confirmation, shows the
//! area as its own section, stores no names in plaintext and deletes everything with
//! the store (`spaces@1`, planning 1.7 client tests).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use fsip_cli::access::{self, Tier};
use fsip_cli::commands::{add, init};
use fsip_cli::keystore::{KdfParams, Passphrases};
use fsip_cli::project::Project;
use fsip_client_core::testkit::test_core;
use fsip_protocol::{ItemId, ServerId};

fn pw() -> Passphrases {
    Passphrases::fixed("test-passphrase")
}

fn add_item(p: &Project, id: &str, name: &str) {
    add::run(
        p,
        &add::AddOptions {
            item: ItemId::new(id),
            kind: Some("document".into()),
            name: Some(name.into()),
            summary: None,
            description: None,
            icon: None,
            access: None,
            publisher: None,
            developer: None,
            categories: vec!["tools".into()],
            tags: vec![],
            external_purchase_url: None,
            age_ratings: None,
            rating_badges: vec![],
            rating_badge_alts: vec![],
            markets: None,
            media: None,
            age_ratings_value: None,
            price_gross: None,
            offers: None,
            relations: Default::default(),
        },
    )
    .unwrap();
}

#[tokio::test]
async fn static_area_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    init::run(
        &proj,
        &init::InitOptions {
            name: "Indie".into(),
            origins: vec!["store.example".into()],
            publisher: Some("Indie".into()),
            homepage: None,
            root_keys: 1,
            root_threshold: 1,
            kdf: KdfParams {
                m_cost_kib: 64,
                t_cost: 1,
                p_cost: 1,
            },
            fanout: vec![],
        },
        &mut pw(),
    )
    .unwrap();
    let p = Project::open(&proj).unwrap();
    add_item(&p, "de.indie.game", "Public Game");
    add_item(&p, "de.indie.secretbonus", "Secret Bonus Chapter");
    let sp = access::create(&p, "patrons", "Patrons", Tier::Static, &mut pw()).unwrap();
    access::place(&p, &ItemId::new("de.indie.secretbonus"), Some("patrons")).unwrap();
    let link = access::new_link(
        &p,
        "patrons",
        "store.example",
        "",
        None,
        true,
        None,
        Some(ItemId::new("de.indie.secretbonus")),
        &mut pw(),
    )
    .unwrap();
    let net = tmp.path().join("net");
    let out = net.join("store.example");
    fsip_cli::publish::run(
        &p,
        &out,
        fsip_cli::publish::PublishOptions {
            prune: false,
            force_snapshot: false,
            look: true,
        },
        &mut pw(),
    )
    .unwrap();

    let (core, _r) = test_core(
        &tmp.path().join("client"),
        &net,
        fsip_policy::Policy::default(),
    )
    .unwrap();
    let sum = core.add_server("store.example").await.unwrap();
    let id: ServerId = sum.id.parse().unwrap();
    core.sync(&id).await.unwrap();
    let view = core.store_view(&id, false).await.unwrap();
    assert!(view.unlocked.is_empty(), "nothing before unlocking");

    // Accept the link: no network, no secret in the plan.
    let plan = core.link_push(&link.link).unwrap().unwrap();
    assert_eq!(plan.secret.as_deref(), Some("space"));
    assert!(plan.known.is_some());
    // Wrong passphrase: only "Link or passphrase invalid".
    let e = core
        .link_unlock_space(&plan.id, Some("wrong words here"))
        .await
        .unwrap_err();
    assert!(format!("{e:?}").contains("link_invalid"), "{e:?}");
    let e = core.link_unlock_space(&plan.id, None).await.unwrap_err();
    assert!(format!("{e:?}").contains("passphrase_required"), "{e:?}");
    let out = core
        .link_unlock_space(&plan.id, link.passphrase.as_deref().map(|s| s.as_str()))
        .await
        .unwrap();
    assert_eq!(out.space, sp.id);
    assert_eq!(out.title, "Patrons");
    assert_eq!(out.open_item.as_deref(), Some("de.indie.secretbonus"));
    // Own section with the content; product page from the sealed tree.
    let view = core.store_view(&id, false).await.unwrap();
    assert_eq!(view.unlocked.len(), 1);
    assert_eq!(view.unlocked[0].kind, "space");
    assert_eq!(view.unlocked[0].title, "Patrons");
    assert_eq!(view.unlocked[0].items[0].item_id, "de.indie.secretbonus");
    let page = core.product(&id, "de.indie.secretbonus").await.unwrap();
    assert_eq!(page.card.name, "Secret Bonus Chapter");
    // The public catalog does not name the item.
    assert!(
        view.tabs
            .iter()
            .flat_map(|t| &t.blocks)
            .flat_map(|b| &b.items)
            .all(|c| c.item_id != "de.indie.secretbonus")
    );
    // Database: no name and no ID of the area content in plaintext, no secret.
    let mut db = Vec::new();
    for e in walk(&tmp.path().join("client")) {
        db.extend(std::fs::read(e).unwrap_or_default());
    }
    let hay = String::from_utf8_lossy(&db);
    assert!(
        !hay.contains("secretbonus") && !hay.contains("Secret Bonus"),
        "plaintext in the database"
    );
    let secret_part = link.link.split("#s1.").nth(1).unwrap();
    assert!(!hay.contains(secret_part));
    // Remove the store: keys and area data gone.
    core.remove_server(&id, false).unwrap();
    let sum = core.add_server("store.example").await.unwrap();
    let id: ServerId = sum.id.parse().unwrap();
    core.sync(&id).await.unwrap();
    assert!(
        core.store_view(&id, false)
            .await
            .unwrap()
            .unlocked
            .is_empty()
    );
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}
