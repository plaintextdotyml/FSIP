//! News and bell (spec §6 "News", client guide §6, change 2027-01-J): section on the product page,
//! `news` block, post page; notifications with budgets, sanitization,
//! once per post, jobs, retention.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use fsip_client_core::install::InstallOptions;
use fsip_client_core::notify::{NotifySettings, StoreNews, StoreNotify, Target};
use fsip_client_core::testkit::{TestStore, test_core};
use fsip_protocol::{PayloadKind, ServerId};
use serde_json::{Value, json};

const APP: &[u8] = b"#!/bin/sh\nexit 0\n";

fn post(id: &str, at: &str, item: Option<&str>, notify: &str, title: &str) -> Value {
    let mut p = json!({"id": id, "type": "devlog", "title": {"en": title},
        "summary": {"en": "One line"}, "published_at": at, "notify": notify});
    if let Some(i) = item {
        p["item"] = json!(i);
    }
    p
}

fn set_posts(s: &mut TestStore, posts: &[Value]) {
    let mut sorted = posts.to_vec();
    sorted.sort_by(|a, b| b["published_at"].as_str().cmp(&a["published_at"].as_str()));
    s.extra.insert(
        "news/de.x.news/0".into(),
        (
            PayloadKind::News,
            json!({"feed": "de.x.news", "version": 1, "part": 0, "parts": 0, "posts": sorted}),
        ),
    );
    for p in posts {
        let mut full = p.clone();
        full["feed"] = json!("de.x.news");
        full["blocks"] = json!([{"type": "paragraph", "text": {"en": "Two new levels."}}]);
        s.extra.insert(
            format!("posts/de.x.news/{}", p["id"].as_str().unwrap()),
            (PayloadKind::Post, full),
        );
    }
}

fn store(net: &std::path::Path) -> TestStore {
    let mut s = TestStore::new(net, "store.example");
    s.add_item(
        "de.x.app",
        "App",
        &[("linux", "x64")],
        json!({"news": {"feed": "de.x.news"}}),
    );
    s.add_release(
        "de.x.app",
        1,
        "1",
        &[("bin/app", APP)],
        json!([]),
        None,
        None,
    );
    s.add_item(
        "de.x.news",
        "News",
        &[],
        json!({"news": {"feed": "de.x.news"}}),
    );
    s.catalog_head = json!({"news": "de.x.news"});
    s.layout = Some(
        json!({"tabs": [{"id": "start", "title": {"en": "Start"}, "blocks": [
            {"type": "news", "feed": "de.x.news", "limit": 2},
            {"type": "x-future-block"}
        ]}]}),
    );
    set_posts(
        &mut s,
        &[
            post(
                "one",
                "2026-12-01T10:00:00Z",
                Some("de.x.app"),
                "list",
                "Devlog 1",
            ),
            post("two", "2026-12-02T10:00:00Z", None, "list", "Store news"),
        ],
    );
    s.publish();
    s
}

#[tokio::test]
async fn section_block_and_post() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let _s = store(&net);
    let (core, _) = test_core(&tmp.path().join("c"), &net, fsip_policy::Policy::default()).unwrap();
    let id: ServerId = core
        .add_server("store.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core.sync(&id).await.unwrap();
    // Product page: only posts that name this item.
    let p = core.product(&id, "de.x.app").await.unwrap();
    let n = p.news.unwrap();
    assert_eq!(n.posts.len(), 1);
    assert_eq!(n.posts[0].title, "Devlog 1");
    // Feed page: all.
    let f = core.product(&id, "de.x.news").await.unwrap();
    assert_eq!(f.news.unwrap().posts.len(), 2);
    // `news` block in the layout; unknown blocks are dropped.
    let v = core.store_view(&id, false).await.unwrap();
    let blocks = &v.tabs[0].blocks;
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].kind, "news");
    assert_eq!(blocks[0].news.as_ref().unwrap().posts[0].id, "two");
    // Post with blocks.
    let x = core.post(&id, "de.x.news", "one").await.unwrap();
    assert_eq!(x.row.kind, "devlog");
    assert!(!x.blocks.is_empty());
    assert!(core.post(&id, "de.x.news", "missing").await.is_err());
    let all = core.news_feed(&id, "de.x.news", None).await.unwrap();
    assert_eq!(all.posts.len(), 2);
}

#[tokio::test]
async fn bell_budgets_and_jobs() {
    let tmp = tempfile::tempdir().unwrap();
    let net = tmp.path().join("net");
    let mut s = store(&net);
    let (core, _) = test_core(&tmp.path().join("c"), &net, fsip_policy::Policy::default()).unwrap();
    let id: ServerId = core
        .add_server("store.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core.sync(&id).await.unwrap();
    // Without installed content: news off.
    assert_eq!(core.store_notify(&id).unwrap().news, StoreNews::Off);
    core.enqueue_install(&id, "de.x.app", "App", &InstallOptions::default())
        .unwrap();
    assert_eq!(core.pump_downloads().await, 1);
    let v = core.notices().unwrap();
    let done = v.items.iter().find(|n| n.kind == "downloads.done").unwrap();
    assert_eq!(done.item_name.as_deref(), Some("App"));
    assert!(matches!(done.target, Target::Library { .. }));
    assert!(!done.os, "system notifications are off by default");
    assert_eq!(core.store_notify(&id).unwrap().news, StoreNews::List);
    // First time: existing posts are only remembered.
    assert!(core.collect_news(&id).await.is_empty());

    // Turn on system notifications, confirm the store, per store "Os".
    core.set_notify_settings(NotifySettings {
        os: true,
        ..NotifySettings::default()
    })
    .unwrap();
    core.set_store_notify(
        &id,
        StoreNotify {
            news: StoreNews::Os,
            offers: false,
            explicit: true,
        },
    )
    .unwrap();
    // Unconfirmed store: no system notification.
    let mut posts = vec![
        post(
            "one",
            "2026-12-01T10:00:00Z",
            Some("de.x.app"),
            "list",
            "Devlog 1",
        ),
        post("two", "2026-12-02T10:00:00Z", None, "list", "Store news"),
    ];
    posts.push(post(
        "u1",
        "2026-12-03T10:00:00Z",
        None,
        "alert",
        "Unverified alert",
    ));
    set_posts(&mut s, &posts);
    s.publish();
    core.sync(&id).await.unwrap();
    let got = core.collect_news(&id).await;
    assert_eq!(got.len(), 1);
    assert!(!got[0].os, "unconfirmed server ID");
    core.confirm_server(&id).unwrap();

    // Ten posts with `alert` in one hour, one with a direction override and 115 characters.
    for i in 0..10 {
        let title = if i == 0 {
            format!("\u{202e}Evil{}", "x".repeat(110))
        } else {
            format!("Post {i}")
        };
        posts.push(post(
            &format!("p{i}"),
            &format!("2026-12-04T10:{i:02}:00Z"),
            None,
            "alert",
            &title,
        ));
    }
    set_posts(&mut s, &posts);
    s.publish();
    core.sync(&id).await.unwrap();
    let _ = core.collect_news(&id).await;
    let v = core.notices().unwrap();
    let news: Vec<_> = v.items.iter().filter(|n| n.class == "news").collect();
    // u1 (single entry from before) + one grouped entry for the ten new ones.
    let many: Vec<_> = news.iter().filter(|n| n.kind == "news.many").collect();
    assert_eq!(many.len(), 1, "{news:?}");
    assert_eq!(many[0].count, Some(10));
    assert_eq!(
        news.iter().filter(|n| n.os).count(),
        0,
        "the day's single entry already existed"
    );
    assert!(v.unread);
    // A changed post does not notify again.
    posts[2]["updated_at"] = json!("2026-12-05T10:00:00Z");
    posts[2]["title"] = json!({"en": "Changed"});
    set_posts(&mut s, &posts);
    s.publish();
    core.sync(&id).await.unwrap();
    assert!(core.collect_news(&id).await.is_empty());
    // Title sanitized and shortened when it appears as a single entry.
    let t = fsip_client_core::notify::clean_title(&format!("\u{202e}Evil{}", "x".repeat(300)));
    assert!(t.starts_with("Evil") && t.chars().count() == 80);
    // Read, remove the store.
    let v = core.notices_read(None).unwrap();
    assert!(!v.unread);
    core.remove_server(&id, false).unwrap();
    assert!(
        core.notices()
            .unwrap()
            .items
            .iter()
            .all(|n| n.server_id.as_deref() != Some(&id.to_string()))
    );
}
