//! Designed pages (change 2027-01-K1): the new layout blocks and the
//! own sections of product pages as verified views for the UI.
//!
//! The core resolves texts, checks links (only known targets, `url` only `https`),
//! drops images without alt text and filters by draft and time window
//! (secured time). The UI sets everything only as text.

use fsip_protocol::layout::{KnownLayoutBlock, Layout};
use fsip_protocol::page::{self, BlockCommon, ImageRef, KnownPageBlock, LinkRef, PageBlock};
use fsip_protocol::{CatalogPart, EntrySummary, OpenTagged};

use crate::dto::{BlockMore, BlockView, Card, CellView, ImageView, LinkView, TabView};
use crate::text::Localizer;
use crate::view::{Builder, CardSource};

/// Maximum hits of a `query` link.
const QUERY_LINK_LIMIT: u32 = 48;

fn known(v: Option<&String>, allowed: &[&str]) -> Option<String> {
    v.filter(|x| allowed.contains(&x.as_str())).cloned()
}

/// Shared fields for the UI (known values only).
pub(crate) fn common_more(c: &BlockCommon, at: Option<String>) -> BlockMore {
    BlockMore {
        at,
        id: c.id.clone().filter(|x| page::is_block_id(x)),
        style: c.style.clone().filter(|x| page::is_block_id(x)),
        tile: c.tile.clone().filter(|x| page::is_block_id(x)),
        gap_before: known(c.gap_before.as_ref(), page::GAPS),
        span: c.span.filter(|s| (1..=page::limits::GRID).contains(s)),
        ..BlockMore::default()
    }
}

fn view(kind: &str, more: BlockMore) -> BlockView {
    BlockView {
        kind: kind.into(),
        title: None,
        text: None,
        items: vec![],
        tiles: vec![],
        news: None,
        news_request: None,
        more,
    }
}

/// Image: exactly one source, alt text or decoration; otherwise none.
pub(crate) fn image(l: &Localizer, i: Option<&ImageRef>) -> Option<ImageView> {
    let i = i?;
    let decorative = i.decorative == Some(true);
    let alt = l.opt(i.alt.as_ref()).unwrap_or_default();
    if !decorative && alt.trim().is_empty() {
        return None;
    }
    match (&i.look, &i.asset) {
        (Some(k), None) => Some(ImageView {
            look: Some(k.clone()),
            asset: None,
            alt,
            decorative,
        }),
        (None, Some(h)) => Some(ImageView {
            look: None,
            asset: Some(h.to_string()),
            alt,
            decorative,
        }),
        _ => None,
    }
}

impl Builder<'_> {
    fn entry(&self, id: &str) -> Option<&EntrySummary> {
        self.entries
            .iter()
            .find(|e| e.id.as_str() == id)
            .filter(|e| self.visible(e))
    }

    fn card_of(&self, id: &str) -> Option<Card> {
        self.entry(id).map(|e| self.card(e))
    }

    /// Link, verified; targets that do not exist or are not visible are dropped.
    pub(crate) fn link(&self, x: &LinkRef) -> Option<LinkView> {
        let label = self.l.opt(x.label.as_ref()).unwrap_or_default();
        let mut v = LinkView {
            to: x.to.clone(),
            id: None,
            server_id: String::new(),
            url: None,
            host: None,
            label,
            items: vec![],
        };
        match x.to.as_str() {
            "item" | "collection" => {
                let c = self.card_of(x.id.as_deref()?)?;
                if v.label.is_empty() {
                    v.label.clone_from(&c.name);
                }
                v.id = Some(c.item_id);
                v.server_id = c.server_id;
            }
            "tab" => {
                let id = x.id.as_deref()?;
                let (tid, title) = self.tabs.iter().find(|(t, _)| t == id)?;
                if v.label.is_empty() {
                    v.label.clone_from(title);
                }
                v.id = Some(tid.clone());
            }
            "query" => {
                let mut q = x.query.clone()?;
                q.limit = Some(q.limit.unwrap_or(QUERY_LINK_LIMIT).min(QUERY_LINK_LIMIT));
                v.items = self.query(&q);
            }
            "url" => {
                let u = x.url.as_deref().filter(|u| page::is_safe_url(u))?;
                let host = url::Url::parse(u).ok()?.host_str()?.to_owned();
                if v.label.is_empty() {
                    v.label.clone_from(&host);
                }
                v.url = Some(u.to_owned());
                v.host = Some(host);
            }
            _ => return None,
        }
        Some(v)
    }

    fn links(&self, xs: Option<&Vec<LinkRef>>) -> Vec<LinkView> {
        xs.iter()
            .flat_map(|v| v.iter())
            .take(page::limits::LINKS)
            .filter_map(|x| self.link(x))
            .collect()
    }

    /// Blocks from change 2027-01-K1; `None` if there is nothing to show.
    pub(crate) fn designed(&self, k: &KnownLayoutBlock, at: Option<String>) -> Option<BlockView> {
        let l = self.l;
        let mut v = view(
            page::layout_type(k),
            common_more(page::layout_common(k), at.clone()),
        );
        match k {
            KnownLayoutBlock::Masthead(b) => {
                v.title = l.opt(b.title.as_ref());
                v.text = l.opt(b.text.as_ref());
                v.more.eyebrow = l.opt(b.eyebrow.as_ref());
                v.more.image = image(l, b.image.as_ref());
                v.more.links = self.links(b.links.as_ref());
                v.more.variant = known(b.align.as_ref(), page::ALIGNS);
            }
            KnownLayoutBlock::Poster(b) => {
                v.items = vec![self.card_of(b.item.as_str())?];
                v.title = l.opt(b.title.as_ref());
                v.text = l.opt(b.text.as_ref());
                v.more.eyebrow = l.opt(b.eyebrow.as_ref());
                v.more.image = image(l, b.image.as_ref());
                v.more.variant = known(b.align.as_ref(), page::ALIGNS);
            }
            KnownLayoutBlock::MediaText(b) => {
                v.title = l.opt(b.title.as_ref());
                v.text = l.opt(b.text.as_ref());
                v.more.eyebrow = l.opt(b.eyebrow.as_ref());
                v.more.image = image(l, b.image.as_ref());
                v.more.links = self.links(b.links.as_ref());
                v.more.variant = known(b.side.as_ref(), page::SIDES);
                if v.title.is_none() && v.text.is_none() {
                    return None;
                }
            }
            KnownLayoutBlock::Banner(b) => {
                v.title = l.opt(b.title.as_ref());
                v.text = l.opt(b.text.as_ref());
                v.more.image = image(l, b.image.as_ref());
                v.more.links = b.link.iter().filter_map(|x| self.link(x)).collect();
                v.more.variant = known(b.tone.as_ref(), page::TONES);
                if v.title.is_none() && v.text.is_none() {
                    return None;
                }
            }
            KnownLayoutBlock::Collection(b) => {
                v.title = l.opt(b.title.as_ref());
                v.text = l.opt(b.text.as_ref());
                v.more.image = image(l, b.image.as_ref());
                v.items = self.source_cards(&b.source).0;
                v.more.links = b.link.iter().filter_map(|x| self.link(x)).collect();
                if v.items.is_empty() {
                    return None;
                }
            }
            KnownLayoutBlock::Mosaic(b) => {
                v.title = l.opt(b.title.as_ref());
                v.more.cells = b
                    .cells
                    .iter()
                    .take(page::limits::MOSAIC)
                    .filter_map(|c| {
                        let (card, link) = match (&c.item, &c.link) {
                            (Some(id), None) => (Some(self.card_of(id.as_str())?), None),
                            (None, Some(x)) => (None, Some(self.link(x)?)),
                            _ => return None,
                        };
                        let title = l
                            .opt(c.title.as_ref())
                            .or_else(|| card.as_ref().map(|c| c.name.clone()))
                            .or_else(|| link.as_ref().map(|x| x.label.clone()))
                            .unwrap_or_default();
                        Some(CellView {
                            text: l
                                .opt(c.text.as_ref())
                                .or_else(|| card.as_ref().map(|c| c.summary.clone())),
                            card,
                            link,
                            title,
                            image: image(l, c.image.as_ref()),
                            size: known(c.size.as_ref(), page::CELL_SIZES)
                                .unwrap_or_else(|| "s".into()),
                        })
                    })
                    .collect();
                if v.more.cells.is_empty() {
                    return None;
                }
            }
            KnownLayoutBlock::Columns(b) => {
                v.title = l.opt(b.title.as_ref());
                let base = at.map(|p| format!("{p}/blocks"));
                v.more.children = b
                    .blocks
                    .iter()
                    .enumerate()
                    .take(page::limits::COLUMNS)
                    .filter(|(_, c)| {
                        c.known()
                            .is_some_and(|k| page::COLUMN_CHILDREN.contains(&page::layout_type(k)))
                    })
                    .flat_map(|(i, c)| {
                        let p = base.as_ref().map(|p| p.to_string());
                        // One level: the children carry their own position.
                        let mut out = self.blocks_at(std::slice::from_ref(c), 1, p.as_deref());
                        for o in &mut out {
                            o.more.at = base.as_ref().map(|p| format!("{p}/{i}"));
                        }
                        out
                    })
                    .collect();
                if v.more.children.is_empty() {
                    return None;
                }
            }
            KnownLayoutBlock::Marquee(b) => {
                v.title = l.opt(b.title.as_ref());
                match (&b.texts, &b.source) {
                    (Some(t), _) => {
                        v.more.lines = t
                            .iter()
                            .take(page::limits::MARQUEE)
                            .map(|x| l.text(x))
                            .filter(|x| !x.trim().is_empty())
                            .collect();
                    }
                    (None, Some(s)) => v.items = self.source_cards(s).0,
                    (None, None) => {}
                }
                v.more.variant = known(b.speed.as_ref(), page::SPEEDS);
                if v.more.lines.is_empty() && v.items.is_empty() {
                    return None;
                }
            }
            KnownLayoutBlock::Divider(b) => v.title = l.opt(b.label.as_ref()),
            KnownLayoutBlock::Spacer(b) => {
                v.more.variant = known(b.size.as_ref(), page::SPACER_SIZES);
            }
            _ => return None,
        }
        Some(v)
    }

    /// Own sections of a product page (`page_blocks`).
    pub(crate) fn page(&self, blocks: &[PageBlock], base: &str, depth: u8) -> Vec<BlockView> {
        let l = self.l;
        let mut out = Vec::new();
        for (i, b) in blocks.iter().enumerate().take(page::limits::PAGE_BLOCKS) {
            let OpenTagged::Known(k) = b else { continue };
            if !k.common().shown_at(self.now) {
                continue;
            }
            let at = format!("{base}/{i}");
            let mut more = common_more(k.common(), Some(at.clone()));
            more.tile = None;
            let mut v = view(k.type_name(), more);
            match k {
                KnownPageBlock::Heading(b) => {
                    v.title = Some(l.text(&b.text));
                    v.more.variant = Some(if b.level == Some(3) { "3" } else { "2" }.into());
                }
                KnownPageBlock::Paragraph(b) => v.text = Some(l.text(&b.text)),
                KnownPageBlock::List(b) => {
                    v.more.lines = b
                        .items
                        .iter()
                        .take(page::limits::LIST_ITEMS)
                        .map(|x| l.text(x))
                        .collect();
                    v.more.variant = Some(
                        if b.ordered == Some(true) {
                            "ordered"
                        } else {
                            "bullets"
                        }
                        .into(),
                    );
                }
                KnownPageBlock::Quote(b) => {
                    v.text = Some(l.text(&b.text));
                    v.more.caption = l.opt(b.cite.as_ref());
                }
                KnownPageBlock::Image(b) => {
                    v.more.image = image(l, Some(&b.image));
                    if v.more.image.is_none() {
                        continue;
                    }
                    v.more.caption = l.opt(b.caption.as_ref());
                    v.more.variant = known(b.width.as_ref(), &["normal", "wide"]);
                }
                KnownPageBlock::Gallery(b) => {
                    v.more.images = b
                        .images
                        .iter()
                        .take(page::limits::GALLERY)
                        .filter_map(|x| image(l, Some(x)))
                        .collect();
                    if v.more.images.is_empty() {
                        continue;
                    }
                }
                KnownPageBlock::MediaText(b) => {
                    v.title = l.opt(b.title.as_ref());
                    v.text = l.opt(b.text.as_ref());
                    v.more.eyebrow = l.opt(b.eyebrow.as_ref());
                    v.more.image = image(l, b.image.as_ref());
                    v.more.links = self.links(b.links.as_ref());
                    v.more.variant = known(b.side.as_ref(), page::SIDES);
                }
                KnownPageBlock::Banner(b) => {
                    v.title = l.opt(b.title.as_ref());
                    v.text = l.opt(b.text.as_ref());
                    v.more.image = image(l, b.image.as_ref());
                    v.more.links = b.link.iter().filter_map(|x| self.link(x)).collect();
                    v.more.variant = known(b.tone.as_ref(), page::TONES);
                }
                KnownPageBlock::Columns(b) => {
                    if depth > 0 {
                        continue;
                    }
                    let kids: Vec<PageBlock> = b
                        .blocks
                        .iter()
                        .take(page::limits::COLUMNS)
                        .filter(|c| {
                            c.known().is_some_and(|k| {
                                page::PAGE_COLUMN_CHILDREN.contains(&k.type_name())
                            })
                        })
                        .cloned()
                        .collect();
                    v.more.children = self.page(&kids, &format!("{at}/blocks"), 1);
                    if v.more.children.is_empty() {
                        continue;
                    }
                }
                KnownPageBlock::Divider(b) => v.title = l.opt(b.label.as_ref()),
                KnownPageBlock::Spacer(b) => {
                    v.more.variant = known(b.size.as_ref(), page::SPACER_SIZES);
                }
            }
            out.push(v);
        }
        out
    }
}

/// Preview cards (Studio): everything visible, icons as hashes.
pub struct PreviewCards<'a> {
    /// Server ID (empty in projects without a server).
    pub server_id: String,
    /// Texts.
    pub l: &'a Localizer,
}

impl CardSource for PreviewCards<'_> {
    fn card(&self, e: &EntrySummary) -> Card {
        Card {
            score: None,
            server_id: self.server_id.clone(),
            item_id: e.id.to_string(),
            name: self.l.text(&e.name),
            summary: self.l.text(&e.summary),
            kind: e.kind.to_string(),
            kind_supported: crate::view::kind_supported(&e.kind),
            game: e.is_game(),
            runs_here: true,
            icon: crate::view::icon_ref(&e.icon),
            access: e.access.to_string(),
            price: crate::view::price_text(e, self.l),
            installed: false,
            update_available: false,
            rating: None,
        }
    }

    fn visible(&self, _: &EntrySummary) -> bool {
        true
    }
}

/// Preview inputs.
pub struct PreviewInput<'a> {
    /// Server-ID.
    pub server_id: &'a str,
    /// Catalog entries.
    pub entries: &'a [EntrySummary],
    /// Catalog head (categories, filters).
    pub head: Option<&'a CatalogPart>,
    /// Languages.
    pub languages: &'a [String],
    /// Translations (`strings`) in fallback chain order.
    pub strings: &'a [fsip_protocol::Strings],
    /// Time (Unix seconds) for `visible`.
    pub now: i64,
}

/// Store page of a layout for Studio's preview, with positions (`at`).
pub fn preview_store(layout: &Layout, i: &PreviewInput<'_>) -> Vec<TabView> {
    let l = Localizer::new(i.languages).with_tables(i.strings.to_vec());
    let cards = PreviewCards {
        server_id: i.server_id.to_owned(),
        l: &l,
    };
    let b = Builder {
        cards: &cards,
        entries: i.entries,
        head: i.head,
        l: &l,
        now: i.now,
        tabs: layout
            .tabs
            .iter()
            .map(|t| (t.id.clone(), l.text(&t.title)))
            .collect(),
    };
    layout
        .tabs
        .iter()
        .enumerate()
        .map(|(n, t)| TabView {
            id: t.id.clone(),
            title: l.text(&t.title),
            blocks: b.blocks_at(&t.blocks, 0, Some(&format!("/tabs/{n}/blocks"))),
        })
        .collect()
}

/// Sections of a product page for Studio's preview.
pub fn preview_page(blocks: &[PageBlock], i: &PreviewInput<'_>) -> Vec<BlockView> {
    let l = Localizer::new(i.languages).with_tables(i.strings.to_vec());
    let cards = PreviewCards {
        server_id: i.server_id.to_owned(),
        l: &l,
    };
    let b = Builder {
        cards: &cards,
        entries: i.entries,
        head: i.head,
        l: &l,
        now: i.now,
        tabs: Vec::new(),
    };
    b.page(blocks, "/page_blocks", 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<EntrySummary> {
        let e = |id: &str, name: &str, kind: &str| {
            serde_json::from_value(serde_json::json!({
                "id": id, "kind": kind, "name": name, "summary": format!("About {name}"),
                "icon": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
                "access": "free", "categories": ["games"]
            }))
            .unwrap()
        };
        vec![
            e("de.a.snake", "Snake", "app"),
            e("de.a.tetra", "Tetra", "app"),
            e("de.a.box", "Box", "collection"),
        ]
    }

    fn input<'a>(entries: &'a [EntrySummary], langs: &'a [String], now: i64) -> PreviewInput<'a> {
        PreviewInput {
            server_id: "srv",
            entries,
            head: None,
            languages: langs,
            strings: &[],
            now,
        }
    }

    #[test]
    fn store_blocks_resolve() {
        let layout: Layout = serde_json::from_value(serde_json::json!({"tabs": [
            {"id": "start", "title": "Start", "blocks": [
                {"type": "masthead", "title": {"en": "Winter", "de": "Winter!"}, "eyebrow": "New",
                 "image": {"look": "key_art", "alt": "Hills"},
                 "links": [{"to": "tab", "id": "more"}, {"to": "url", "url": "https://example.org/blog"},
                           {"to": "url", "url": "https://x.org"}]},
                {"type": "poster", "item": "de.a.snake", "gap_before": "xl", "style": "glow"},
                {"type": "poster", "item": "de.a.missing"},
                {"type": "banner", "text": "Sale", "tone": "loud",
                 "link": {"to": "url", "url": "http://insecure.example"}},
                {"type": "collection", "title": "Picks", "source": {"ids": ["de.a.tetra", "de.a.nope"]},
                 "link": {"to": "query", "query": {"filter": {"category": "games"}}}},
                {"type": "mosaic", "cells": [{"item": "de.a.snake", "size": "l"},
                    {"link": {"to": "collection", "id": "de.a.box"}, "image": {"asset": "sha256:1111111111111111111111111111111111111111111111111111111111111111"}},
                    {"link": {"to": "item", "id": "de.a.gone"}}]},
                {"type": "columns", "blocks": [{"type": "text", "title": "A", "span": 8},
                    {"type": "notice", "text": "B"}, {"type": "row", "source": {"ids": ["de.a.snake"]}}]},
                {"type": "marquee", "texts": ["One", " "], "speed": "normal"},
                {"type": "divider", "label": "More"},
                {"type": "spacer", "size": "xl", "visible": {"until": "2000-01-01T00:00:00Z"}},
                {"type": "spacer", "hidden": true},
                {"type": "x-future", "a": 1}
            ]},
            {"id": "more", "title": "More", "blocks": []}
        ]}))
        .unwrap();
        let es = entries();
        let langs = vec!["en".to_owned()];
        let tabs = preview_store(&layout, &input(&es, &langs, 1_800_000_000));
        let b = &tabs[0].blocks;
        let kinds: Vec<&str> = b.iter().map(|x| x.kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "masthead",
                "poster",
                "banner",
                "collection",
                "mosaic",
                "columns",
                "marquee",
                "divider"
            ]
        );
        // Masthead: text, image, links (at most 2, tab with its title as label).
        assert_eq!(b[0].title.as_deref(), Some("Winter"));
        assert_eq!(
            b[0].more.image.as_ref().unwrap().look.as_deref(),
            Some("key_art")
        );
        assert_eq!(b[0].more.links.len(), 2);
        assert_eq!(b[0].more.links[0].label, "More");
        assert_eq!(b[0].more.links[1].host.as_deref(), Some("example.org"));
        assert_eq!(b[0].more.at.as_deref(), Some("/tabs/0/blocks/0"));
        // Poster with content; spacing and style.
        assert_eq!(b[1].items[0].item_id, "de.a.snake");
        assert_eq!(b[1].more.gap_before.as_deref(), Some("xl"));
        assert_eq!(b[1].more.style.as_deref(), Some("glow"));
        // Banner: an unsafe link is dropped, an unknown tone too.
        assert!(b[2].more.links.is_empty());
        assert!(b[2].more.variant.is_none());
        // Collection: only known content; query link with hits.
        assert_eq!(b[3].items.len(), 1);
        assert_eq!(b[3].more.links[0].items.len(), 3);
        // Mosaic: a cell with a missing target is dropped; an image without alt text is dropped.
        assert_eq!(b[4].more.cells.len(), 2);
        assert_eq!(b[4].more.cells[0].size, "l");
        assert!(b[4].more.cells[1].image.is_none());
        assert_eq!(b[4].more.cells[1].title, "Box");
        // Columns: `row` is not allowed in columns.
        assert_eq!(b[5].more.children.len(), 2);
        assert_eq!(b[5].more.children[0].more.span, Some(8));
        assert_eq!(
            b[5].more.children[1].more.at.as_deref(),
            Some("/tabs/0/blocks/6/blocks/1")
        );
        // Marquee: empty texts are dropped.
        assert_eq!(b[6].more.lines, vec!["One".to_owned()]);
        assert_eq!(b[6].more.variant.as_deref(), Some("normal"));
    }

    #[test]
    fn page_sections_resolve() {
        let blocks: Vec<PageBlock> = serde_json::from_value(serde_json::json!([
            {"type": "heading", "text": "Features", "level": 3},
            {"type": "paragraph", "text": "**Fast**"},
            {"type": "list", "items": ["a", "b"], "ordered": true},
            {"type": "quote", "text": "Great", "cite": "Mag"},
            {"type": "image", "image": {"look": "shot", "alt": ""}},
            {"type": "gallery", "images": [{"look": "a", "alt": "A"}, {"look": "b", "decorative": true}]},
            {"type": "columns", "blocks": [{"type": "paragraph", "text": "L", "span": 4},
                {"type": "gallery", "images": [{"look": "a", "alt": "A"}]},
                {"type": "banner", "title": "R", "link": {"to": "item", "id": "de.a.tetra"}}]},
            {"type": "banner", "title": "Later", "visible": {"from": "2100-01-01T00:00:00Z"}},
            {"type": "divider"}
        ]))
        .unwrap();
        let es = entries();
        let langs = vec!["en".to_owned()];
        let v = preview_page(&blocks, &input(&es, &langs, 1_800_000_000));
        let kinds: Vec<&str> = v.iter().map(|x| x.kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "heading",
                "paragraph",
                "list",
                "quote",
                "gallery",
                "columns",
                "divider"
            ]
        );
        assert_eq!(v[0].more.variant.as_deref(), Some("3"));
        assert_eq!(v[2].more.lines.len(), 2);
        assert_eq!(v[3].more.caption.as_deref(), Some("Mag"));
        assert_eq!(v[4].more.images.len(), 2);
        assert_eq!(v[5].more.children.len(), 2);
        assert_eq!(v[5].more.children[1].more.links[0].label, "Tetra");
        assert_eq!(
            v[5].more.children[1].more.at.as_deref(),
            Some("/page_blocks/6/blocks/1")
        );
    }

    /// Creates templates for screenshots: `FSIP_K1_FIXTURE=<file> cargo test … -- --ignored`.
    #[test]
    #[ignore = "only for creating templates"]
    fn dump_fixture() {
        let Ok(path) = std::env::var("FSIP_K1_FIXTURE") else {
            return;
        };
        let src: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let layout: Layout = serde_json::from_value(src["layout"].clone()).unwrap();
        let es: Vec<EntrySummary> = serde_json::from_value(src["entries"].clone()).unwrap();
        let blocks: Vec<PageBlock> = serde_json::from_value(src["page_blocks"].clone()).unwrap();
        let langs = vec!["en".to_owned()];
        let sid = src["server_id"].as_str().unwrap_or("srv").to_owned();
        let i = PreviewInput {
            server_id: &sid,
            ..input(&es, &langs, 1_800_000_000)
        };
        let out = serde_json::json!({
            "tabs": preview_store(&layout, &i),
            "page": preview_page(&blocks, &i),
        });
        std::fs::write(
            format!("{path}.out.json"),
            serde_json::to_vec_pretty(&out).unwrap(),
        )
        .unwrap();
    }
}
