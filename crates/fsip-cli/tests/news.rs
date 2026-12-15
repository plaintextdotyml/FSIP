//! News and devlogs (spec §6 "News", change 2027-01-J): `fsip post add` creates posts,
//! `fsip publish` signs head and posts and links product pages and the
//! catalog head; the checker reads everything like a client.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_cli::inspect::{self, VerifyOptions, dir::DirFetcher};
use fsip_cli::news::{self, NewPost};
use fsip_protocol::{ItemId, UtcTime};
use fsip_trust::SystemClock;

fn post(kind: &str, title: &str, item: Option<&str>) -> NewPost {
    NewPost {
        kind: kind.into(),
        title: title.into(),
        body: "# New\n\nTwo new levels.\n\n- Desert\n- Ice\n".into(),
        item: item.map(str::to_owned),
        ..NewPost::default()
    }
}

#[tokio::test]
async fn posts_are_signed_and_linked() {
    let tmp = tempfile::tempdir().unwrap();
    let p = new_store(tmp.path(), "store.example", vec![]);
    add_item(&p, "de.x.news", "feed", None);
    add_item(&p, "de.x.snake", "app", None);
    let feed = news::feed_item(&p, "de.x.news").unwrap();
    assert!(
        news::feed_item(&p, "de.x.snake").is_err(),
        "only items of kind feed"
    );
    let t0: UtcTime = "2026-12-01T10:00:00Z".parse().unwrap();
    news::add_post(
        &p,
        &feed,
        &post("devlog", "Devlog #12 – New levels", Some("de.x.snake")),
        t0,
    )
    .unwrap();
    let mut sale = post("sale", "Winter sale", None);
    assert!(
        news::add_post(&p, &feed, &sale, t0).is_err(),
        "sale without ends_at"
    );
    sale.ends_at = Some("2026-12-31".into());
    sale.notify = Some("alert".into());
    news::add_post(&p, &feed, &sale, t0.plus_seconds(3600)).unwrap();
    let mut bad = post("devlog", "x", Some("de.x.fehlt"));
    assert!(news::add_post(&p, &feed, &bad, t0).is_err());
    bad.item = None;
    bad.id = "../evil".into();
    assert!(news::add_post(&p, &feed, &bad, t0).is_err());

    let out = out_dir(tmp.path());
    let r = publish(&p, &out);
    assert!(
        r.changed.contains_key("news/de.x.news/0"),
        "{:?}",
        r.changed
    );
    assert!(r.changed.contains_key("posts/de.x.news/winter-sale"));
    assert!(
        r.changed
            .contains_key("posts/de.x.news/devlog-12-new-levels")
    );
    let f = DirFetcher::new(ORIGIN, &out);
    let rep = inspect::run(&f, ORIGIN, SystemClock, &VerifyOptions::default())
        .await
        .unwrap();
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);

    // The same ID replaces, `updated_at` set, the date stays.
    let mut again = post("devlog", "Devlog #12 – New levels", Some("de.x.snake"));
    again.summary = "Korrigiert".into();
    let x = news::add_post(&p, &feed, &again, t0.plus_seconds(7200)).unwrap();
    assert_eq!(x.head.published_at, t0);
    assert!(x.head.updated_at.is_some());
    assert_eq!(news::load(&p, &feed).unwrap().posts.len(), 2);
    assert!(news::remove_post(&p, &feed, "winter-sale").unwrap());
    assert!(!news::remove_post(&p, &feed, "winter-sale").unwrap());
    let _ = ItemId::new("x");
}
