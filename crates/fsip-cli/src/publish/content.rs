//! Building `targets` files from the project templates: product pages, release lists,
//! catalog (head + parts), default layout, translations, search data (spec §6, §7).

use std::collections::{BTreeMap, BTreeSet};

use fsip_protocol::catalog::EntrySummary;
use fsip_protocol::content::SearchIndexEntry;
use fsip_protocol::layout::{ContentBlock, LayoutSource, Query, Tab};
use fsip_protocol::snapshot::names;
use fsip_protocol::{
    CatalogMode, CatalogPart, Category, Item, ItemId, KnownLayoutBlock, Layout, LocalizedText,
    OpenTagged, PayloadKind, PlatformTarget, ReleaseList, SearchIndex, SortKey, Strings,
};
use serde::Serialize;
use serde_json::Value;

use crate::error::{Result, json_err};
use crate::fsutil;
use crate::project::Project;

/// Maximum number of entries per catalog part.
pub const CATALOG_PART_SIZE: usize = 1000;

/// A `targets` file to sign.
#[derive(Debug, Clone)]
pub struct Doc {
    /// Logical name in the snapshot.
    pub name: String,
    /// File kind.
    pub kind: PayloadKind,
    /// Folder under `{pub}`.
    pub dir: &'static str,
    /// Content without a valid `version` (set when signing).
    pub value: Value,
}

/// Templates read.
#[derive(Debug, Clone)]
pub struct Sources {
    /// Product pages.
    pub items: Vec<Item>,
    /// Release lists per item.
    pub releases: BTreeMap<ItemId, ReleaseList>,
    /// Own layout (`layout.json` in the project), otherwise the default.
    pub layout: Option<Layout>,
    /// Design (`look.json` or template from `[look]`), profile `look@1`.
    pub look: Option<Value>,
    /// Posts per news feed (`items/<feed>/news.json`, spec §6 "News").
    pub news: BTreeMap<ItemId, Vec<fsip_protocol::news::Post>>,
}

/// Reads all templates.
pub fn load_sources(p: &Project) -> Result<Sources> {
    let mut items = Vec::new();
    let mut releases = BTreeMap::new();
    let mut news = BTreeMap::new();
    for id in p.item_ids()? {
        let item: Item = fsutil::read_json(&p.item_path(&id))?;
        if item.entry.kind == fsip_protocol::ContentKind::Feed {
            news.insert(id.clone(), crate::news::load(p, &id)?.posts);
        }
        if let Some(list) = fsutil::read_json_opt::<ReleaseList>(&p.releases_path(&id))? {
            releases.insert(id.clone(), list);
        }
        items.push(item);
    }
    let layout = fsutil::read_json_opt(&p.path("layout.json"))?;
    Ok(Sources {
        items,
        releases,
        layout,
        look: crate::look::source(p)?,
        news,
    })
}

pub(crate) fn doc<T: Serialize>(
    name: String,
    kind: PayloadKind,
    dir: &'static str,
    v: &T,
) -> Result<Doc> {
    let value = serde_json::to_value(v).map_err(json_err(name.clone()))?;
    Ok(Doc {
        name,
        kind,
        dir,
        value,
    })
}

/// Supported platforms from all non-blocked releases.
fn platforms(list: &ReleaseList) -> Vec<PlatformTarget> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for r in list.releases.iter().filter(|r| !list.is_revoked(r.seq)) {
        for t in &r.targets {
            if seen.insert((t.os.to_string(), t.arch.to_string())) {
                out.push(PlatformTarget {
                    os: t.os.clone(),
                    arch: t.arch.clone(),
                    min_os: None,
                });
            }
        }
    }
    out
}

/// Product page with derived fields (`platforms`, `updated`, `released`).
pub fn effective_item(item: &Item, list: Option<&ReleaseList>) -> Item {
    let mut it = item.clone();
    // The catalog entry carries `extends` and `companion_of` like the product page (spec §6
    // "Relations"; older projects had them only under `relations`).
    if let Some(r) = &item.relations {
        it.entry.extends = r.extends.clone().filter(|v| !v.is_empty());
        it.entry.companion_of = r.companion_of.clone().filter(|v| !v.is_empty());
    }
    if let Some(list) = list {
        let p = platforms(list);
        it.entry.platforms = (!p.is_empty()).then_some(p);
        let times: Vec<_> = list
            .releases
            .iter()
            .filter(|r| !list.is_revoked(r.seq))
            .filter_map(|r| r.released_at)
            .collect();
        it.entry.updated = times.iter().max().copied().or(it.entry.updated);
        it.entry.released = it.entry.released.or(times.iter().min().copied());
    }
    it
}

/// Builds all documents.
pub fn build_docs(p: &Project, s: &Sources) -> Result<Vec<Doc>> {
    let mut docs = Vec::new();
    let mut entries: Vec<EntrySummary> = Vec::new();
    let look = &p.config.look;
    // Product pages show the posts of their feed (spec §6 "News" item 6): the feed itself
    // and every item a post names.
    let mut news_of: BTreeMap<ItemId, ItemId> = BTreeMap::new();
    for (feed, posts) in &s.news {
        news_of.entry(feed.clone()).or_insert_with(|| feed.clone());
        for x in posts {
            if let Some(i) = &x.head.item {
                news_of.entry(i.clone()).or_insert_with(|| feed.clone());
            }
        }
    }
    for item in &s.items {
        let mut it = effective_item(item, s.releases.get(&item.entry.id));
        if it.news.is_none() {
            it.news = news_of
                .get(&it.entry.id)
                .map(|f| fsip_protocol::news::ItemNews { feed: f.clone() });
        }
        add_facets(&mut it.entry, look);
        docs.push(doc(
            names::item(it.entry.id.as_str()),
            PayloadKind::Item,
            "items",
            &it,
        )?);
        entries.push(it.entry);
    }
    for (id, list) in &s.releases {
        docs.push(doc(
            names::releases(id.as_str()),
            PayloadKind::Releases,
            "releases",
            list,
        )?);
    }
    docs.extend(catalog_docs(&entries, look, s.news.keys().next())?);
    for (feed, posts) in &s.news {
        docs.extend(crate::news::docs(feed, posts)?);
    }
    let layout = match &s.layout {
        Some(l) => l.clone(),
        None => default_layout_with(&entries, &p.config.look),
    };
    let mut layout_doc = doc(names::LAYOUT.into(), PayloadKind::Layout, "layout", &layout)?;
    // Older stores: literal default headings ("Neu", "All content") become
    // `t:` keys on publishing (texts in `strings`).
    keyify_titles(&mut layout_doc.value);
    docs.push(layout_doc);
    if let Some(look) = &s.look {
        docs.push(Doc {
            name: names::LOOK.into(),
            kind: PayloadKind::Look,
            dir: "look",
            value: look.clone(),
        });
    }
    for lang in &string_languages(&p.config.server.languages) {
        docs.push(doc(
            names::strings(lang),
            PayloadKind::Strings,
            "strings",
            &strings_for(lang, &entries),
        )?);
    }
    docs.push(doc(
        names::SEARCH_INDEX.into(),
        PayloadKind::SearchIndex,
        "search-index",
        &search_index(&entries),
    )?);
    Ok(docs)
}

/// Facet values of an entry for the selected filters (`[look] filters`).
fn add_facets(e: &mut EntrySummary, look: &crate::config::LookSection) {
    use fsip_protocol::catalog::FacetValue;
    let mut m = e.facets.clone().unwrap_or_default();
    if look.filter("kind") {
        m.insert(
            "kind".into(),
            FacetValue::One(Value::from(e.kind.to_string())),
        );
    }
    if look.filter("platform") {
        let mut os: Vec<String> = e
            .platforms
            .iter()
            .flatten()
            .map(|p| p.os.to_string())
            .collect();
        os.sort();
        os.dedup();
        if !os.is_empty() {
            m.insert(
                "platform".into(),
                FacetValue::Many(os.into_iter().map(Value::from).collect()),
            );
        }
    }
    if look.filter("tag") {
        let tags: Vec<Value> = e
            .tags
            .iter()
            .flatten()
            .filter_map(|t| {
                t.resolve(&["en", "de"])
                    .map(|s| Value::from(s.to_lowercase()))
            })
            .collect();
        if !tags.is_empty() {
            m.insert("tag".into(), FacetValue::Many(tags));
        }
    }
    e.facets = (!m.is_empty()).then_some(m);
}

/// Values of the selected filters across all entries (catalog head).
fn facets_of(
    entries: &[EntrySummary],
    look: &crate::config::LookSection,
) -> Vec<fsip_protocol::catalog::Facet> {
    use fsip_protocol::catalog::{Facet, FacetOption, FacetValue};
    let mut out = Vec::new();
    for f in crate::config::LOOK_FILTERS {
        if !look.filter(f) {
            continue;
        }
        let mut vals: BTreeSet<String> = BTreeSet::new();
        for e in entries {
            match e.facets.as_ref().and_then(|m| m.get(f)) {
                Some(FacetValue::One(v)) => {
                    vals.extend(v.as_str().map(str::to_owned));
                }
                Some(FacetValue::Many(vs)) => {
                    vals.extend(vs.iter().filter_map(|v| v.as_str().map(str::to_owned)));
                }
                None => {}
            }
        }
        if vals.is_empty() {
            continue;
        }
        out.push(Facet {
            id: f.to_owned(),
            name: Some(LocalizedText::Plain(format!("t:layout.filter.{f}"))),
            values: vals
                .into_iter()
                .map(|v| FacetOption {
                    label: match f {
                        "kind" => Some(LocalizedText::Plain(format!("t:kind.{v}"))),
                        "platform" => Some(LocalizedText::Plain(format!("t:os.{v}"))),
                        _ => None,
                    },
                    value: Value::from(v),
                })
                .collect(),
        });
    }
    out
}

fn catalog_docs(
    entries: &[EntrySummary],
    look: &crate::config::LookSection,
    store_feed: Option<&ItemId>,
) -> Result<Vec<Doc>> {
    let mut cats: BTreeSet<String> = BTreeSet::new();
    for e in entries {
        cats.extend(e.categories.iter().flatten().cloned());
    }
    let categories: Vec<Category> = cats
        .into_iter()
        .map(|c| Category {
            name: LocalizedText::Plain(format!("t:category.{c}")),
            id: c,
            parent: None,
            icon: None,
        })
        .collect();
    let chunks: Vec<&[EntrySummary]> = entries.chunks(CATALOG_PART_SIZE).collect();
    let single = chunks.len() <= 1;
    let head = CatalogPart {
        part: 0,
        version: Some(0),
        mode: Some(CatalogMode::Full),
        parts: Some(if single {
            0
        } else {
            u32::try_from(chunks.len()).unwrap_or(u32::MAX)
        }),
        categories: (!categories.is_empty()).then_some(categories),
        facets: Some(facets_of(entries, look)).filter(|f| !f.is_empty()),
        sorts: Some(vec![SortKey::Title, SortKey::Updated, SortKey::Released]),
        entries: single.then(|| entries.to_vec()),
        news: store_feed.cloned(),
        title: None,
    };
    let mut out = vec![doc(
        names::catalog(0),
        PayloadKind::Catalog,
        "catalog",
        &head,
    )?];
    if !single {
        for (i, c) in chunks.iter().enumerate() {
            let n = u32::try_from(i + 1).unwrap_or(u32::MAX);
            let part = CatalogPart {
                part: n,
                version: Some(0),
                mode: None,
                parts: None,
                categories: None,
                facets: None,
                sorts: None,
                entries: Some(c.to_vec()),
                news: None,
                title: None,
            };
            part.validate_structure()?;
            out.push(doc(
                names::catalog(n),
                PayloadKind::Catalog,
                "catalog",
                &part,
            )?);
        }
    }
    Ok(out)
}

fn query_block(
    kind: fn(ContentBlock) -> KnownLayoutBlock,
    title: &str,
    q: Query,
) -> OpenTagged<KnownLayoutBlock> {
    OpenTagged::Known(kind(ContentBlock {
        title: Some(LocalizedText::Plain(format!("t:{title}"))),
        source: Some(LayoutSource {
            query: Some(q),
            ..LayoutSource::default()
        }),
        text: None,
        ..ContentBlock::default()
    }))
}

/// Default layout: new items, one row per item kind, everything as a grid, categories.
pub fn default_layout(entries: &[EntrySummary]) -> Layout {
    default_layout_with(entries, &crate::config::LookSection::default())
}

/// Default layout per `[look]` (color, sections).
pub fn default_layout_with(entries: &[EntrySummary], look: &crate::config::LookSection) -> Layout {
    let mut blocks = Vec::new();
    if look.has("search") {
        blocks.push(OpenTagged::Known(KnownLayoutBlock::Search(ContentBlock {
            title: None,
            source: None,
            text: None,
            ..ContentBlock::default()
        })));
    }
    if look.has("new") {
        blocks.push(query_block(
            KnownLayoutBlock::Featured,
            "layout.new",
            Query {
                filter: None,
                sort: Some(SortKey::Updated),
                limit: Some(6),
            },
        ));
    }
    let kinds: BTreeSet<String> = entries.iter().map(|e| e.kind.to_string()).collect();
    if kinds.len() > 1 && look.has("kinds") {
        for k in &kinds {
            blocks.push(query_block(
                KnownLayoutBlock::Row,
                &format!("kind.{k}"),
                Query {
                    filter: Some(fsip_protocol::OneOrMany::One(fsip_protocol::FilterTerm {
                        kind: Some(k.clone()),
                        ..Default::default()
                    })),
                    sort: Some(SortKey::Updated),
                    limit: Some(12),
                },
            ));
        }
    }
    if look.has("categories") && entries.iter().any(|e| e.categories.is_some()) {
        blocks.push(OpenTagged::Known(KnownLayoutBlock::CategoryTiles(
            ContentBlock {
                title: Some("t:layout.categories".into()),
                source: None,
                text: None,
                ..ContentBlock::default()
            },
        )));
    }
    for f in crate::config::LOOK_FILTERS {
        let has_values = entries
            .iter()
            .any(|e| e.facets.as_ref().is_some_and(|m| m.contains_key(f)));
        if look.filter(f) && has_values {
            blocks.push(OpenTagged::Known(KnownLayoutBlock::CategoryTiles(
                ContentBlock {
                    title: Some(LocalizedText::Plain(format!("t:layout.filter.{f}"))),
                    source: Some(LayoutSource {
                        facet: Some(f.to_owned()),
                        ..LayoutSource::default()
                    }),
                    text: None,
                    ..ContentBlock::default()
                },
            )));
        }
    }
    if look.has("all")
        || blocks
            .iter()
            .all(|b| matches!(b, OpenTagged::Known(KnownLayoutBlock::Search(_))))
    {
        blocks.push(query_block(
            KnownLayoutBlock::Grid,
            "layout.all",
            Query {
                filter: None,
                sort: Some(SortKey::Title),
                limit: Some(100),
            },
        ));
    }
    Layout {
        version: Some(0),
        style: look.accent.as_ref().map(|a| fsip_protocol::layout::Style {
            accent: Some(a.clone()),
            logo: None,
            hero_image: None,
        }),
        tabs: vec![Tab {
            id: "start".into(),
            title: "t:layout.start".into(),
            blocks,
        }],
        start: look
            .start_item
            .as_ref()
            .map(|id| fsip_protocol::layout::StartRef {
                to: "item".into(),
                id: id.clone(),
            }),
        tile: None,
    }
}

fn builtin_text(lang: &str, key: &str) -> Option<&'static str> {
    let de = lang.starts_with("de");
    Some(match key {
        "layout.start" => {
            if de {
                "Start"
            } else {
                "Home"
            }
        }
        "layout.new" => {
            if de {
                "Neu"
            } else {
                "New"
            }
        }
        "layout.all" => {
            if de {
                "Alle Inhalte"
            } else {
                "All items"
            }
        }
        "layout.categories" => {
            if de {
                "Kategorien"
            } else {
                "Categories"
            }
        }
        "kind.app" => {
            if de {
                "Programme"
            } else {
                "Apps"
            }
        }
        "kind.document" => {
            if de {
                "Dokumente"
            } else {
                "Documents"
            }
        }
        "kind.package" => {
            if de {
                "Pakete"
            } else {
                "Packages"
            }
        }
        "kind.media" => {
            if de {
                "Medien"
            } else {
                "Media"
            }
        }
        "kind.course" => {
            if de {
                "Kurse"
            } else {
                "Courses"
            }
        }
        "layout.filter.kind" => {
            if de {
                "Nach Art"
            } else {
                "By type"
            }
        }
        "layout.filter.platform" => {
            if de {
                "Nach System"
            } else {
                "By system"
            }
        }
        "layout.filter.tag" => {
            if de {
                "Nach Schlagwort"
            } else {
                "By tag"
            }
        }
        "os.windows" => "Windows",
        "os.macos" => "macOS",
        "os.linux" => "Linux",
        "os.android" => "Android",
        "os.ios" => "iOS",
        "os.any" => {
            if de {
                "Alle Systeme"
            } else {
                "Any system"
            }
        }
        "kind.game" => {
            if de {
                "Spiele"
            } else {
                "Games"
            }
        }
        "kind.collection" => {
            if de {
                "Sammlungen"
            } else {
                "Collections"
            }
        }
        _ => return None,
    })
}

/// Languages for which `strings/<language>` is generated: those of the project, plus always
/// English (texts of the default sections). German texts exist for projects that list `de`.
pub fn string_languages(configured: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in configured.iter().map(String::as_str).chain(["en"]) {
        if !out.iter().any(|x| x.eq_ignore_ascii_case(l)) {
            out.push(l.to_owned());
        }
    }
    out
}

const BUILTIN_KEYS: [&str; 10] = [
    "layout.start",
    "layout.new",
    "layout.all",
    "layout.categories",
    "kind.app",
    "kind.document",
    "kind.package",
    "kind.media",
    "kind.course",
    "kind.collection",
];

/// Key of a literal default heading (German or English).
fn builtin_key_of(text: &str) -> Option<&'static str> {
    BUILTIN_KEYS.into_iter().find(|k| {
        ["de", "en"]
            .iter()
            .any(|l| builtin_text(l, k) == Some(text))
    })
}

/// Replaces `title` texts that exactly match a default heading with
/// their key (`"Neu"` → `"t:layout.new"`); everything else stays.
pub fn keyify_titles(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if k == "title" {
                    if let Value::String(s) = x {
                        if let Some(key) = builtin_key_of(s) {
                            *s = format!("t:{key}");
                        }
                        continue;
                    }
                }
                keyify_titles(x);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(keyify_titles),
        _ => {}
    }
}

fn strings_for(lang: &str, entries: &[EntrySummary]) -> Strings {
    let mut keys: BTreeSet<String> = [
        "layout.start",
        "layout.new",
        "layout.all",
        "layout.categories",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    for e in entries {
        keys.insert(format!("kind.{}", e.kind));
        for p in e.platforms.iter().flatten() {
            keys.insert(format!("os.{}", p.os));
        }
    }
    for f in crate::config::LOOK_FILTERS {
        keys.insert(format!("layout.filter.{f}"));
    }
    let mut strings = BTreeMap::new();
    for k in keys {
        if let Some(t) = builtin_text(lang, &k) {
            strings.insert(k, t.to_owned());
        }
    }
    for e in entries {
        for c in e.categories.iter().flatten() {
            strings.insert(format!("category.{c}"), c.clone());
        }
    }
    Strings {
        version: Some(0),
        language: lang.to_owned(),
        strings,
    }
}

fn search_index(entries: &[EntrySummary]) -> SearchIndex {
    SearchIndex {
        version: Some(0),
        entries: entries
            .iter()
            .map(|e| SearchIndexEntry {
                id: e.id.clone(),
                title: e.name.clone(),
                tags: e.tags.clone(),
                text: Some(e.summary.clone()),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_titles_become_keys() {
        let mut v = serde_json::json!({"tabs": [{"id": "start", "title": "Start",
            "blocks": [{"type": "featured", "title": "Neu"},
                       {"type": "grid", "title": "Alle Inhalte"},
                       {"type": "row", "title": "Meine Spiele"},
                       {"type": "category_tiles", "title": "t:layout.categories"}]}]});
        keyify_titles(&mut v);
        let b = &v["tabs"][0]["blocks"];
        assert_eq!(v["tabs"][0]["title"], "t:layout.start");
        assert_eq!(b[0]["title"], "t:layout.new");
        assert_eq!(b[1]["title"], "t:layout.all");
        assert_eq!(b[2]["title"], "Meine Spiele");
        assert_eq!(b[3]["title"], "t:layout.categories");
    }

    #[test]
    fn filter_and_search_from_look() {
        let mut e: EntrySummary = serde_json::from_value(serde_json::json!({
            "id": "de.x.snake", "kind": "app", "name": "Snake", "summary": "s",
            "icon": format!("sha256:{}", "0".repeat(64)), "access": "free",
            "platforms": [{"os": "linux", "arch": "x64"}, {"os": "macos", "arch": "arm64"}],
            "tags": ["Arcade"]
        }))
        .unwrap();
        let look = crate::config::LookSection {
            sections: vec!["search".into(), "all".into()],
            filters: vec!["kind".into(), "platform".into(), "tag".into()],
            ..Default::default()
        };
        add_facets(&mut e, &look);
        let f = facets_of(std::slice::from_ref(&e), &look);
        let ids: Vec<&str> = f.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["kind", "platform", "tag"]);
        assert_eq!(f[1].values.len(), 2);
        let layout = serde_json::to_value(default_layout_with(&[e], &look)).unwrap();
        let blocks = layout["tabs"][0]["blocks"].as_array().unwrap();
        assert_eq!(blocks[0]["type"], "search");
        assert_eq!(blocks[1]["type"], "category_tiles");
        assert_eq!(blocks[1]["source"]["facet"], "kind");
        assert_eq!(blocks.last().unwrap()["title"], "t:layout.all");
        // Without a selection: unchanged (no facets).
        let mut plain = e_clone();
        add_facets(&mut plain, &crate::config::LookSection::default());
        assert!(plain.facets.is_none());
    }

    fn e_clone() -> EntrySummary {
        serde_json::from_value(serde_json::json!({
            "id": "de.x.a", "kind": "app", "name": "A", "summary": "s",
            "icon": format!("sha256:{}", "0".repeat(64)), "access": "free"
        }))
        .unwrap()
    }

    #[test]
    fn strings_always_en() {
        assert_eq!(string_languages(&["de".into()]), vec!["de", "en"]);
        assert_eq!(string_languages(&["fr".into()]), vec!["fr", "en"]);
        assert_eq!(string_languages(&[]), vec!["en"]);
        let en = strings_for("en", &[]);
        assert_eq!(
            en.strings.get("layout.new").map(String::as_str),
            Some("New")
        );
        let de = strings_for("de", &[]);
        assert_eq!(
            de.strings.get("layout.all").map(String::as_str),
            Some("Alle Inhalte")
        );
    }
}
