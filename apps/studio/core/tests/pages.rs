//! Pages (change 2027-01-K1): Studio saves the layout and sections of a
//! product page, the checklist reports errors, after publishing the
//! client shows the new blocks and sections, an uploaded image goes along.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn layout_and_page_sections_reach_the_client() {
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let studio = new_store(tmp.path(), &srv, "pages").await;
    save_item(&studio, "de.x.game", "Game", "The game").await;
    save_item(&studio, "de.x.book", "Book", "The manual").await;

    // Without an own layout: the automatic one.
    let st = studio.pages_get().await.unwrap();
    assert!(!st.custom);
    assert_eq!(st.items.len(), 2);

    // Upload an image (content-addressed under assets/).
    let png = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../examples/demo-store/content/handbook/images/pages.png");
    let img = studio
        .page_image_import(&png.display().to_string())
        .await
        .unwrap();
    assert!(img.hash.starts_with("sha256:"));

    // Faulty layout: it is saved, the checklist reports it.
    let bad = json!({"tabs": [{"id": "start", "title": "Start", "blocks": [
        {"type": "poster", "item": "de.x.missing"},
        {"type": "banner", "text": "x", "link": {"to": "url", "url": "http://example.org"}}
    ]}]});
    let issues = studio.pages_save(Some(bad)).await.unwrap();
    assert_eq!(issues.len(), 2, "{issues:?}");
    let check = studio.check(None).await.unwrap();
    assert!(
        check
            .issues
            .iter()
            .any(|i| i.code == "layout_invalid" && i.level == "error")
    );

    // Valid layout with new blocks.
    let layout = json!({"tabs": [
        {"id": "start", "title": "Start", "blocks": [
            {"type": "masthead", "title": "Hello", "links": [{"to": "tab", "id": "more"}]},
            {"type": "poster", "item": "de.x.game", "gap_before": "l",
             "image": {"asset": img.hash, "alt": "Pages of the manual"}},
            {"type": "columns", "blocks": [{"type": "text", "title": "A", "span": 8},
                                           {"type": "notice", "text": "B"}]},
            {"type": "marquee", "texts": ["One", "Two"]},
            {"type": "spacer", "hidden": true},
            {"type": "grid", "title": "All", "source": {"query": {"sort": "title"}}}
        ]},
        {"id": "more", "title": "More", "blocks": [{"type": "divider", "label": "End"}]}
    ]});
    let issues = studio.pages_save(Some(layout.clone())).await.unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assert!(studio.pages_get().await.unwrap().custom);
    let pv = studio.pages_preview(layout, None).await.unwrap();
    let kinds: Vec<&str> = pv.tabs[0].blocks.iter().map(|b| b.kind.as_str()).collect();
    assert_eq!(kinds, ["masthead", "poster", "columns", "marquee", "grid"]);
    assert_eq!(
        pv.tabs[0].blocks[1].more.at.as_deref(),
        Some("/tabs/0/blocks/1")
    );

    // Sections of the product page; a later save of the form keeps them.
    let blocks = json!([
        {"type": "heading", "text": "Inside"},
        {"type": "image", "image": {"asset": img.hash, "alt": "Pages"}},
        {"type": "banner", "title": "Manual", "link": {"to": "item", "id": "de.x.book"}}
    ]);
    let issues = studio
        .item_page_save("de.x.game", blocks.clone())
        .await
        .unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let form = studio.item("de.x.game").await.unwrap();
    studio.save_item(form).await.unwrap();
    let page = studio.item_page_get("de.x.game").await.unwrap();
    assert_eq!(page.blocks.as_array().unwrap().len(), 3);
    let prev = studio
        .item_page_preview("de.x.game", blocks, "DE")
        .await
        .unwrap();
    assert_eq!(prev.view.page.len(), 3);
    assert_eq!(prev.view.page[2].more.links[0].label, "Book");

    let check = studio.check(None).await.unwrap();
    assert!(
        check
            .issues
            .iter()
            .all(|i| i.code != "layout_invalid" && i.code != "page_invalid")
    );
    studio.publish(None).await.unwrap();

    // Client: the same blocks, sections on the product page, image retrievable.
    let core = client(&tmp.path().join("client"));
    let id: fsip_protocol::ServerId = core
        .add_server(&srv.base)
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    let view = core.store_view(&id, false).await.unwrap();
    let kinds: Vec<&str> = view.tabs[0]
        .blocks
        .iter()
        .map(|b| b.kind.as_str())
        .collect();
    assert_eq!(kinds, ["masthead", "poster", "columns", "marquee", "grid"]);
    assert_eq!(view.tabs[0].blocks[0].more.links[0].label, "More");
    let p = core.product(&id, "de.x.game").await.unwrap();
    let kinds: Vec<&str> = p.page.iter().map(|b| b.kind.as_str()).collect();
    assert_eq!(kinds, ["heading", "image", "banner"]);
    let hash = p.page[1]
        .more
        .image
        .as_ref()
        .unwrap()
        .asset
        .clone()
        .unwrap();
    assert!(
        core.asset(&id, &hash)
            .await
            .unwrap()
            .starts_with("data:image/")
    );
}
