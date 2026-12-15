//! Start page layout `{pub}/layout/{hash}.json` incl. `repeat` (spec §6).

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::common::{Filter, ItemId};
use crate::enums::SortKey;
use crate::hash::Sha256Hash;
use crate::page::{
    BannerBlock, BlockCommon, CollectionBlock, ColumnsBlock, DividerBlock, MarqueeBlock,
    MastheadBlock, MediaTextBlock, MosaicBlock, PosterBlock, SpacerBlock,
};
use crate::tagged::{KnownTags, OpenTagged};
use crate::text::LocalizedText;

/// Maximum number of repetitions with `repeat` (spec §6).
pub const REPEAT_MAX: u32 = 500;

/// Placeholder for the ID of a filter value.
pub const PLACEHOLDER_VALUE_ID: &str = "{value.id}";
/// Placeholder for the (translated) name of a filter value.
pub const PLACEHOLDER_VALUE_NAME: &str = "{value.name}";

/// Layout (role `targets`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    /// Version.
    pub version: Option<u64>,
    /// Design.
    pub style: Option<Style>,
    /// Tabs.
    pub tabs: Vec<Tab>,
    /// Start view (change 2027-01-J1): product page of an item or a tab.
    pub start: Option<StartRef>,
    /// Tiles: `{"rating": true}` shows ratings on tiles (`feedback@1`).
    pub tile: Option<TileOptions>,
}

/// Typed reference of the start view: `{"to": "item"|"tab", "id": …}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartRef {
    /// `item` or `tab`.
    pub to: String,
    /// ID of the item or tab.
    pub id: String,
}

impl Layout {
    /// Item of the start view (`start.to == "item"`).
    pub fn start_item(&self) -> Option<&str> {
        self.start
            .as_ref()
            .filter(|s| s.to == "item")
            .map(|s| s.id.as_str())
    }
}

/// Design: only `accent`, `logo`, `hero_image`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Style {
    /// Accent color `#rrggbb` (the client enforces contrast).
    pub accent: Option<String>,
    /// Logo.
    pub logo: Option<Sha256Hash>,
    /// Hero image.
    pub hero_image: Option<Sha256Hash>,
}

/// Ein Tab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    /// ID.
    pub id: String,
    /// Title.
    pub title: LocalizedText,
    /// Blocks.
    pub blocks: Vec<LayoutBlock>,
}

/// Data source of a block.
///
/// The schema nests `query` as an object; the spec example for `repeat`
/// uses `kind: "query"` with fields next to it. Both forms are read.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LayoutSource {
    /// Art (Spec-Form): `ids`, `query`, `facet`, `personal`.
    pub kind: Option<String>,
    /// Fixed list.
    pub ids: Option<Vec<ItemId>>,
    /// Query (schema form).
    pub query: Option<Query>,
    /// All values of a filter.
    pub facet: Option<String>,
    /// Personal list from `{me}/feeds`.
    pub personal: Option<String>,
    /// Filter (Spec-Form).
    pub filter: Option<Filter>,
    /// Sort order (spec form).
    pub sort: Option<SortKey>,
    /// Count (spec form).
    pub limit: Option<u32>,
}

impl LayoutSource {
    /// Query in schema form, even if given in spec form.
    pub fn effective_query(&self) -> Option<Query> {
        if let Some(q) = &self.query {
            return Some(q.clone());
        }
        (self.kind.as_deref() == Some("query")).then(|| Query {
            filter: self.filter.clone(),
            sort: self.sort.clone(),
            limit: self.limit,
        })
    }
}

/// Query: filter, sort order, count.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Query {
    /// Filter.
    pub filter: Option<Filter>,
    /// Sort order.
    pub sort: Option<SortKey>,
    /// Count 1–100.
    pub limit: Option<u32>,
}

/// Repetition over the values of a filter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForEach {
    /// Filter ID from the catalog head.
    pub facet: String,
}

/// Known block.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum KnownLayoutBlock {
    /// Large hero.
    Hero(ContentBlock),
    /// Highlighted.
    Featured(ContentBlock),
    /// Row.
    Row(ContentBlock),
    /// Raster.
    Grid(ContentBlock),
    /// List.
    List(ContentBlock),
    /// Category tiles.
    CategoryTiles(ContentBlock),
    /// Search field.
    Search(ContentBlock),
    /// Text.
    Text(ContentBlock),
    /// Notice.
    Notice(ContentBlock),
    /// Repeated block.
    Repeat(RepeatBlock),
    /// Latest posts of a news feed (change 2027-01-J; older clients skip it).
    News(NewsBlock),
    /// Page header (change 2027-01-K1).
    Masthead(MastheadBlock),
    /// One item large with an image.
    Poster(PosterBlock),
    /// Image next to text.
    MediaText(MediaTextBlock),
    /// Narrow banner.
    Banner(BannerBlock),
    /// Curated group with a header.
    Collection(CollectionBlock),
    /// Tiles of different sizes.
    Mosaic(MosaicBlock),
    /// Blocks side by side.
    Columns(ColumnsBlock),
    /// Marquee.
    Marquee(MarqueeBlock),
    /// Line.
    Divider(DividerBlock),
    /// Whitespace.
    Spacer(SpacerBlock),
}

/// Tile options.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TileOptions {
    /// Rating as a short form on tiles.
    pub rating: Option<bool>,
}

/// `news`: latest posts of a feed.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewsBlock {
    /// Common fields (change 2027-01-K1).
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Title (client default: "News").
    pub title: Option<LocalizedText>,
    /// Feed.
    pub feed: crate::common::ItemId,
    /// Number of posts (1–10, default 3).
    pub limit: Option<u32>,
}

/// Common fields of content blocks.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ContentBlock {
    /// Common fields (change 2027-01-K1).
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Title.
    pub title: Option<LocalizedText>,
    /// Source.
    pub source: Option<LayoutSource>,
    /// Text (for `text`, `notice`).
    pub text: Option<LocalizedText>,
}

/// `repeat`: template per value of a filter.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepeatBlock {
    /// Source of the values.
    pub for_each: ForEach,
    /// Sort order of the values.
    pub sort: Option<SortKey>,
    /// Maximum count (≤ 500).
    pub max: Option<u32>,
    /// Template.
    pub template: Box<LayoutBlock>,
}

impl RepeatBlock {
    /// Effective maximum count (default and upper limit 500).
    pub fn effective_max(&self) -> u32 {
        self.max.unwrap_or(REPEAT_MAX).min(REPEAT_MAX)
    }

    /// Generates the blocks for the values `(id, translated name)`.
    ///
    /// Replaces only `{value.id}` and `{value.name}` in all strings of the template
    /// (spec §6: further logic is deliberately not provided). A nested `repeat`
    /// in the template is not expanded.
    pub fn expand(&self, values: &[(String, String)]) -> Vec<LayoutBlock> {
        let template = match serde_json::to_value(self.template.as_ref()) {
            Ok(v) => v,
            Err(_) => return Vec::new(),
        };
        values
            .iter()
            .take(self.effective_max() as usize)
            .filter_map(|(id, name)| {
                let replaced = replace_placeholders(template.clone(), id, name);
                serde_json::from_value(replaced).ok()
            })
            .collect()
    }
}

fn replace_placeholders(v: serde_json::Value, id: &str, name: &str) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::String(s) => Value::String(
            s.replace(PLACEHOLDER_VALUE_ID, id)
                .replace(PLACEHOLDER_VALUE_NAME, name),
        ),
        Value::Array(a) => Value::Array(
            a.into_iter()
                .map(|x| replace_placeholders(x, id, name))
                .collect(),
        ),
        Value::Object(o) => Value::Object(
            o.into_iter()
                .map(|(k, x)| {
                    let k = k.replace(PLACEHOLDER_VALUE_ID, id);
                    (k, replace_placeholders(x, id, name))
                })
                .collect(),
        ),
        other => other,
    }
}

impl KnownTags for KnownLayoutBlock {
    fn is_known_tag(tag: &str) -> bool {
        matches!(
            tag,
            "hero"
                | "featured"
                | "row"
                | "grid"
                | "list"
                | "category_tiles"
                | "search"
                | "text"
                | "notice"
                | "repeat"
                | "news"
                | "masthead"
                | "poster"
                | "media_text"
                | "banner"
                | "collection"
                | "mosaic"
                | "columns"
                | "marquee"
                | "divider"
                | "spacer"
        )
    }
}

/// Block; the client skips unknown ones.
pub type LayoutBlock = OpenTagged<KnownLayoutBlock>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeat_from_spec_expands() {
        let json = r#"{"type": "repeat", "for_each": {"facet": "faculty"},
            "sort": "title", "max": 200,
            "template": {"type": "row", "title": "{value.name}",
                "source": {"kind": "query", "filter": {"facet": {"faculty": "{value.id}"}},
                           "limit": 12}}}"#;
        let b: LayoutBlock = serde_json::from_str(json).unwrap();
        let OpenTagged::Known(KnownLayoutBlock::Repeat(r)) = b else {
            panic!("no repeat")
        };
        assert_eq!(r.effective_max(), 200);
        let out = r.expand(&[
            ("inf".into(), "Informatik".into()),
            ("bio".into(), "Biologie".into()),
        ]);
        assert_eq!(out.len(), 2);
        let Some(KnownLayoutBlock::Row(row)) = out[0].known() else {
            panic!("no row")
        };
        assert_eq!(row.title, Some(LocalizedText::Plain("Informatik".into())));
        let q = row.source.as_ref().unwrap().effective_query().unwrap();
        assert_eq!(q.limit, Some(12));
        let crate::common::OneOrMany::One(term) = q.filter.unwrap() else {
            panic!()
        };
        assert_eq!(term.facet.unwrap()["faculty"], "inf");
    }
}
