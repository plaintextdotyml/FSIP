//! Designed pages (spec §6 "Layout", change 2027-01-K1): common fields of all
//! layout blocks, the new blocks with `look@1`, typed references,
//! image references and custom sections of product pages (`page_blocks`).
//!
//! Everything is data from fixed lists: no markup, no CSS, no code. The client
//! sets texts only as text; images come only from the look's `assets`
//! (`look`) or as a content-addressed file (`asset`); external URLs only
//! with `https` and a confirmation dialog.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::common::ItemId;
use crate::hash::Sha256Hash;
use crate::layout::{KnownLayoutBlock, Layout, LayoutBlock, LayoutSource, Query};
use crate::tagged::{KnownTags, OpenTagged};
use crate::text::LocalizedText;
use crate::time::UtcTime;

/// Limits (change 2027-01-K1).
pub mod limits {
    /// Title, heading.
    pub const TITLE: usize = 120;
    /// Short text (layout blocks, quote).
    pub const TEXT: usize = 600;
    /// Paragraph of a product page.
    pub const PARAGRAPH: usize = 2000;
    /// Eyebrow, label of a reference, source of a quote.
    pub const LABEL: usize = 40;
    /// Alt-Text.
    pub const ALT: usize = 300;
    /// References per block.
    pub const LINKS: usize = 2;
    /// Columns in `columns` (at least 2).
    pub const COLUMNS: usize = 4;
    /// Tiles in `mosaic` (at least 2).
    pub const MOSAIC: usize = 7;
    /// Texts in `marquee`.
    pub const MARQUEE: usize = 12;
    /// Length of a text in `marquee`.
    pub const MARQUEE_TEXT: usize = 60;
    /// Blocks per tab (including the contents of `columns`).
    pub const TAB_BLOCKS: usize = 80;
    /// Sections of a product page (top level).
    pub const PAGE_BLOCKS: usize = 40;
    /// Sections of a product page in total (including the contents of `columns`).
    pub const PAGE_BLOCKS_TOTAL: usize = 80;
    /// Images in `gallery`.
    pub const GALLERY: usize = 12;
    /// Entries in `list`.
    pub const LIST_ITEMS: usize = 20;
    /// Images per product page in `page_blocks`.
    pub const PAGE_IMAGES: usize = 24;
    /// Column grid for `span`.
    pub const GRID: u8 = 12;
}

/// Values of `gap_before`.
pub const GAPS: &[&str] = &["none", "s", "m", "l", "xl"];
/// Values of `align` (`masthead`, `poster`).
pub const ALIGNS: &[&str] = &["start", "center"];
/// Values of `side` (`media_text`).
pub const SIDES: &[&str] = &["start", "end"];
/// Values of `tone` (`banner`).
pub const TONES: &[&str] = &["neutral", "accent", "inverse"];
/// Values of `size` (`mosaic` tile).
pub const CELL_SIZES: &[&str] = &["s", "m", "l"];
/// Values of `size` (`spacer`).
pub const SPACER_SIZES: &[&str] = &["s", "m", "l", "xl"];
/// Values of `speed` (`marquee`).
pub const SPEEDS: &[&str] = &["slow", "normal"];
/// Targets of references.
pub const LINK_TARGETS: &[&str] = &["item", "tab", "collection", "query", "url"];
/// Blocks that may appear in `columns` (layout).
pub const COLUMN_CHILDREN: &[&str] = &[
    "text",
    "notice",
    "media_text",
    "banner",
    "poster",
    "list",
    "divider",
    "spacer",
];
/// Sections that may appear in `columns` of a product page.
pub const PAGE_COLUMN_CHILDREN: &[&str] = &[
    "heading",
    "paragraph",
    "list",
    "quote",
    "image",
    "media_text",
    "banner",
    "divider",
    "spacer",
];

/// Time window `visible`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Window {
    /// From (inclusive).
    pub from: Option<UtcTime>,
    /// Until (exclusive).
    pub until: Option<UtcTime>,
}

impl Window {
    /// Is `now` (Unix seconds, secured time) inside the window?
    pub fn contains(&self, now: i64) -> bool {
        self.from.is_none_or(|f| now >= f.unix()) && self.until.is_none_or(|u| now < u.unix())
    }
}

/// Common fields of all blocks and sections.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BlockCommon {
    /// ID `^[a-z0-9][a-z0-9_-]{0,63}$`, unique within the document.
    pub id: Option<String>,
    /// Name of a style from the look's `styles`.
    pub style: Option<String>,
    /// Name of a tile style from the look's `tiles`.
    pub tile: Option<String>,
    /// Gap before: `none`, `s`, `m`, `l`, `xl`.
    pub gap_before: Option<String>,
    /// Time window.
    pub visible: Option<Window>,
    /// Draft: do not show.
    pub hidden: Option<bool>,
    /// Width in `columns` (1–12 of 12).
    pub span: Option<u8>,
}

impl BlockCommon {
    /// Does the client show the block at the secured time `now`?
    pub fn shown_at(&self, now: i64) -> bool {
        self.hidden != Some(true) && self.visible.as_ref().is_none_or(|w| w.contains(now))
    }
}

/// Image reference: exactly one of `look` (key in the look's `assets`) and
/// `asset` (content-addressed file under `{pub}/assets/`), plus `alt` or
/// `decorative: true`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ImageRef {
    /// Key in the look's `assets` (kind `image`).
    pub look: Option<String>,
    /// Content-addressed file.
    pub asset: Option<Sha256Hash>,
    /// Alt-Text.
    pub alt: Option<LocalizedText>,
    /// Decoration only (no alt text).
    pub decorative: Option<bool>,
}

/// Typed reference. No reference triggers a purchase, an installation or a
/// sign-in.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LinkRef {
    /// `item`, `tab`, `collection`, `query`, `url`.
    pub to: String,
    /// Item (`item`, `collection`) or tab (`tab`).
    pub id: Option<String>,
    /// URL (`url`, `https` only).
    pub url: Option<String>,
    /// Query (`query`) as with sources.
    pub query: Option<Query>,
    /// Label (at most 40 characters).
    pub label: Option<LocalizedText>,
}

/// `masthead`: page header on the `masthead` surface.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MastheadBlock {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Title (default: name of the store).
    pub title: Option<LocalizedText>,
    /// Eyebrow.
    pub eyebrow: Option<LocalizedText>,
    /// Text.
    pub text: Option<LocalizedText>,
    /// Image.
    pub image: Option<ImageRef>,
    /// References (at most 2).
    pub links: Option<Vec<LinkRef>>,
    /// `start` or `center`.
    pub align: Option<String>,
}

/// `poster`: one item large, with an image and the client's primary button.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PosterBlock {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Item.
    pub item: ItemId,
    /// Eyebrow.
    pub eyebrow: Option<LocalizedText>,
    /// Title (default: name of the item).
    pub title: Option<LocalizedText>,
    /// Text (default: short text of the item).
    pub text: Option<LocalizedText>,
    /// Image (default: icon of the item).
    pub image: Option<ImageRef>,
    /// `start` or `center`.
    pub align: Option<String>,
}

/// `media_text`: image next to text.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MediaTextBlock {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Eyebrow.
    pub eyebrow: Option<LocalizedText>,
    /// Title.
    pub title: Option<LocalizedText>,
    /// Text.
    pub text: Option<LocalizedText>,
    /// Image.
    pub image: Option<ImageRef>,
    /// Image `start` (default) or `end`.
    pub side: Option<String>,
    /// References (at most 2).
    pub links: Option<Vec<LinkRef>>,
}

/// `banner`: narrow strip with text and one reference.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BannerBlock {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Title.
    pub title: Option<LocalizedText>,
    /// Text.
    pub text: Option<LocalizedText>,
    /// Image (small, at the start).
    pub image: Option<ImageRef>,
    /// Reference.
    pub link: Option<LinkRef>,
    /// `neutral` (Standard), `accent`, `inverse`.
    pub tone: Option<String>,
}

/// `collection`: curated group with a header (title, text, image) and tiles.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CollectionBlock {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Title.
    pub title: Option<LocalizedText>,
    /// Text.
    pub text: Option<LocalizedText>,
    /// Header image.
    pub image: Option<ImageRef>,
    /// Source of the tiles (`ids` or `query`).
    pub source: LayoutSource,
    /// "See all" reference.
    pub link: Option<LinkRef>,
}

/// Tile of a `mosaic`: an item or a reference.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MosaicCell {
    /// Item.
    pub item: Option<ItemId>,
    /// Reference (instead of `item`).
    pub link: Option<LinkRef>,
    /// Title (default: name of the item or the label).
    pub title: Option<LocalizedText>,
    /// Text.
    pub text: Option<LocalizedText>,
    /// Image.
    pub image: Option<ImageRef>,
    /// `s` (1 × 1, Standard), `m` (2 × 1), `l` (2 × 2).
    pub size: Option<String>,
}

/// `mosaic`: 2 to 7 tiles of different sizes.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MosaicBlock {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Title.
    pub title: Option<LocalizedText>,
    /// Tiles.
    pub cells: Vec<MosaicCell>,
}

/// `columns`: 2 to 4 blocks side by side (width via `span`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ColumnsBlock {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Title.
    pub title: Option<LocalizedText>,
    /// Blocks (only [`COLUMN_CHILDREN`]).
    pub blocks: Vec<LayoutBlock>,
}

/// `marquee`: scrolling strip of texts or tiles.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MarqueeBlock {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Title (only for assistive technology and Studio, not visible).
    pub title: Option<LocalizedText>,
    /// Texts (1–12).
    pub texts: Option<Vec<LocalizedText>>,
    /// Tiles (instead of `texts`).
    pub source: Option<LayoutSource>,
    /// `slow` (default) or `normal`.
    pub speed: Option<String>,
}

/// `divider`: line, optionally with a label.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DividerBlock {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Label.
    pub label: Option<LocalizedText>,
}

/// `spacer`: whitespace.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SpacerBlock {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// `s`, `m` (Standard), `l`, `xl`.
    pub size: Option<String>,
}

/// Heading of a product page.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadingSection {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Text.
    pub text: LocalizedText,
    /// 2 (default) or 3.
    pub level: Option<u8>,
}

/// Paragraph (inline markup as in description blocks).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParagraphSection {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Text.
    pub text: LocalizedText,
}

/// List.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ListSection {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Entries.
    pub items: Vec<LocalizedText>,
    /// Numbered.
    pub ordered: Option<bool>,
}

/// Quote.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuoteSection {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Text.
    pub text: LocalizedText,
    /// Source.
    pub cite: Option<LocalizedText>,
}

/// Image.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ImageSection {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Image.
    pub image: ImageRef,
    /// Caption.
    pub caption: Option<LocalizedText>,
    /// `normal` (default) or `wide`.
    pub width: Option<String>,
}

/// Gallery (2–12 images).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GallerySection {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Images.
    pub images: Vec<ImageRef>,
}

/// `columns` on a product page.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PageColumns {
    /// Common fields.
    #[serde(flatten)]
    pub common: BlockCommon,
    /// Sections (only [`PAGE_COLUMN_CHILDREN`]).
    pub blocks: Vec<PageBlock>,
}

/// Known section of a product page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum KnownPageBlock {
    /// Heading.
    Heading(HeadingSection),
    /// Paragraph.
    Paragraph(ParagraphSection),
    /// List.
    List(ListSection),
    /// Quote.
    Quote(QuoteSection),
    /// Image.
    Image(ImageSection),
    /// Gallery.
    Gallery(GallerySection),
    /// Image next to text.
    MediaText(MediaTextBlock),
    /// Columns.
    Columns(PageColumns),
    /// Band.
    Banner(BannerBlock),
    /// Line.
    Divider(DividerBlock),
    /// Whitespace.
    Spacer(SpacerBlock),
}

impl KnownPageBlock {
    /// Common fields.
    pub fn common(&self) -> &BlockCommon {
        match self {
            Self::Heading(b) => &b.common,
            Self::Paragraph(b) => &b.common,
            Self::List(b) => &b.common,
            Self::Quote(b) => &b.common,
            Self::Image(b) => &b.common,
            Self::Gallery(b) => &b.common,
            Self::MediaText(b) => &b.common,
            Self::Columns(b) => &b.common,
            Self::Banner(b) => &b.common,
            Self::Divider(b) => &b.common,
            Self::Spacer(b) => &b.common,
        }
    }

    /// Value of `type`.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Heading(_) => "heading",
            Self::Paragraph(_) => "paragraph",
            Self::List(_) => "list",
            Self::Quote(_) => "quote",
            Self::Image(_) => "image",
            Self::Gallery(_) => "gallery",
            Self::MediaText(_) => "media_text",
            Self::Columns(_) => "columns",
            Self::Banner(_) => "banner",
            Self::Divider(_) => "divider",
            Self::Spacer(_) => "spacer",
        }
    }
}

impl KnownTags for KnownPageBlock {
    fn is_known_tag(tag: &str) -> bool {
        matches!(
            tag,
            "heading"
                | "paragraph"
                | "list"
                | "quote"
                | "image"
                | "gallery"
                | "media_text"
                | "columns"
                | "banner"
                | "divider"
                | "spacer"
        )
    }
}

/// Section of a product page; the client skips unknown ones.
pub type PageBlock = OpenTagged<KnownPageBlock>;

// ------------------------------------------------------------------ Validation

/// A finding of the check: JSON Pointer and text (English, for tools).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    /// JSON Pointer.
    pub path: String,
    /// What is wrong and what to do.
    pub text: String,
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path, self.text)
    }
}

/// What the check knows about the store (all optional).
#[derive(Debug, Clone, Default)]
pub struct Known<'a> {
    /// IDs of all items; `None`: do not check.
    pub items: Option<&'a BTreeSet<String>>,
    /// IDs of the tabs; `None`: do not check.
    pub tabs: Option<&'a BTreeSet<String>>,
    /// Keys of the images in the look; `None`: do not check.
    pub look_assets: Option<&'a BTreeSet<String>>,
}

struct V<'a> {
    out: Vec<Issue>,
    ids: BTreeSet<String>,
    known: Known<'a>,
    images: usize,
}

fn chars(t: &LocalizedText) -> usize {
    match t {
        LocalizedText::Plain(s) => s.chars().count(),
        LocalizedText::Map(m) => m.values().map(|s| s.chars().count()).max().unwrap_or(0),
    }
}

/// Valid ID of a block.
pub fn is_block_id(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

/// Valid key of a look asset.
fn is_asset_key(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

/// Allowed external URL: `https`, with a host, without credentials.
pub fn is_safe_url(u: &str) -> bool {
    url::Url::parse(u).is_ok_and(|x| {
        x.scheme() == "https"
            && x.host_str().is_some_and(|h| !h.is_empty())
            && x.username().is_empty()
            && x.password().is_none()
    }) && u.len() <= 2048
}

impl V<'_> {
    fn err(&mut self, path: &str, text: impl Into<String>) {
        self.out.push(Issue {
            path: path.to_owned(),
            text: text.into(),
        });
    }

    fn text(&mut self, path: &str, field: &str, t: Option<&LocalizedText>, max: usize) {
        if let Some(t) = t {
            let n = chars(t);
            if n > max {
                self.err(
                    &format!("{path}/{field}"),
                    format!("{field} has {n} characters. The limit is {max}."),
                );
            }
        }
    }

    fn one_of(&mut self, path: &str, field: &str, v: Option<&String>, allowed: &[&str]) {
        if let Some(v) = v {
            if !allowed.contains(&v.as_str()) {
                self.err(
                    &format!("{path}/{field}"),
                    format!(
                        "{field} '{v}' is not allowed. Use one of: {}.",
                        allowed.join(", ")
                    ),
                );
            }
        }
    }

    fn item(&mut self, path: &str, id: &str) {
        if let Some(items) = self.known.items {
            if !items.contains(id) {
                self.err(path, format!("Item {id} does not exist in this store."));
            }
        }
    }

    fn common(&mut self, path: &str, c: &BlockCommon, in_columns: bool) {
        if let Some(id) = &c.id {
            if !is_block_id(id) {
                self.err(
                    &format!("{path}/id"),
                    "id uses lowercase letters, digits, '-' and '_' (at most 64).",
                );
            } else if !self.ids.insert(id.clone()) {
                self.err(&format!("{path}/id"), format!("id '{id}' is used twice."));
            }
        }
        self.one_of(path, "gap_before", c.gap_before.as_ref(), GAPS);
        if let Some(w) = &c.visible {
            if w.from.is_none() && w.until.is_none() {
                self.err(&format!("{path}/visible"), "visible needs from or until.");
            }
            if let (Some(f), Some(u)) = (w.from, w.until) {
                if f >= u {
                    self.err(
                        &format!("{path}/visible"),
                        "visible: until must be after from.",
                    );
                }
            }
        }
        if let Some(s) = c.span {
            if !in_columns {
                self.err(
                    &format!("{path}/span"),
                    "span is only allowed inside columns.",
                );
            } else if s == 0 || s > limits::GRID {
                self.err(&format!("{path}/span"), "span is 1 to 12.");
            }
        }
        for (f, v) in [("style", &c.style), ("tile", &c.tile)] {
            if v.as_ref().is_some_and(|s| !is_block_id(s)) {
                self.err(&format!("{path}/{f}"), format!("{f} names a look entry."));
            }
        }
    }

    fn image(&mut self, path: &str, i: &ImageRef) {
        self.images += 1;
        match (&i.look, &i.asset) {
            (Some(k), None) => {
                if !is_asset_key(k) {
                    self.err(
                        &format!("{path}/look"),
                        "look names a key of the look's assets.",
                    );
                } else if let Some(keys) = self.known.look_assets {
                    if !keys.contains(k) {
                        self.err(
                            &format!("{path}/look"),
                            format!("The look has no image '{k}'. Add it to the look or pick another image."),
                        );
                    }
                }
            }
            (None, Some(_)) => {}
            _ => self.err(path, "An image needs exactly one of look and asset."),
        }
        let decorative = i.decorative == Some(true);
        match &i.alt {
            Some(a) if a.is_blank() && !decorative => self.err(
                &format!("{path}/alt"),
                "Describe the image (alt) or mark it decorative.",
            ),
            None if !decorative => self.err(
                &format!("{path}/alt"),
                "Describe the image (alt) or mark it decorative.",
            ),
            _ => {}
        }
        self.text(path, "alt", i.alt.as_ref(), limits::ALT);
    }

    fn link(&mut self, path: &str, l: &LinkRef) {
        self.text(path, "label", l.label.as_ref(), limits::LABEL);
        match l.to.as_str() {
            "item" | "collection" => match &l.id {
                Some(id) => self.item(&format!("{path}/id"), id),
                None => self.err(path, "This link needs the item (id)."),
            },
            "tab" => match &l.id {
                Some(id) => {
                    if let Some(tabs) = self.known.tabs {
                        if !tabs.contains(id) {
                            self.err(&format!("{path}/id"), format!("There is no tab '{id}'."));
                        }
                    }
                }
                None => self.err(path, "This link needs the tab (id)."),
            },
            "query" => match &l.query {
                Some(q) => self.query(&format!("{path}/query"), q),
                None => self.err(path, "This link needs a query."),
            },
            "url" => match &l.url {
                Some(u) if is_safe_url(u) => {}
                _ => self.err(
                    &format!("{path}/url"),
                    "Links to websites use https:// with a host name.",
                ),
            },
            other => self.err(
                &format!("{path}/to"),
                format!(
                    "Link target '{other}' is not allowed. Use one of: {}.",
                    LINK_TARGETS.join(", ")
                ),
            ),
        }
    }

    fn links(&mut self, path: &str, ls: Option<&Vec<LinkRef>>) {
        let Some(ls) = ls else { return };
        if ls.len() > limits::LINKS {
            self.err(
                &format!("{path}/links"),
                format!("At most {} links.", limits::LINKS),
            );
        }
        for (i, l) in ls.iter().enumerate() {
            self.link(&format!("{path}/links/{i}"), l);
        }
    }

    fn query(&mut self, path: &str, q: &Query) {
        if q.limit.is_some_and(|l| l == 0 || l > 100) {
            self.err(&format!("{path}/limit"), "limit is 1 to 100.");
        }
    }

    fn source(&mut self, path: &str, s: &LayoutSource) {
        if let Some(ids) = &s.ids {
            for (i, id) in ids.iter().enumerate() {
                self.item(&format!("{path}/ids/{i}"), id.as_str());
            }
        }
        if let Some(q) = s.effective_query() {
            self.query(path, &q);
        }
        if s.ids.is_none() && s.effective_query().is_none() {
            self.err(path, "The source needs ids or a query.");
        }
    }

    fn opt_image(&mut self, path: &str, i: Option<&ImageRef>) {
        if let Some(i) = i {
            self.image(&format!("{path}/image"), i);
        }
    }

    fn media_text(&mut self, path: &str, b: &MediaTextBlock) {
        self.text(path, "eyebrow", b.eyebrow.as_ref(), limits::LABEL);
        self.text(path, "title", b.title.as_ref(), limits::TITLE);
        self.text(path, "text", b.text.as_ref(), limits::TEXT);
        self.opt_image(path, b.image.as_ref());
        self.one_of(path, "side", b.side.as_ref(), SIDES);
        self.links(path, b.links.as_ref());
        if b.title.is_none() && b.text.is_none() {
            self.err(path, "media_text needs a title or a text.");
        }
    }

    fn banner(&mut self, path: &str, b: &BannerBlock) {
        self.text(path, "title", b.title.as_ref(), limits::TITLE);
        self.text(path, "text", b.text.as_ref(), limits::TEXT);
        self.opt_image(path, b.image.as_ref());
        if let Some(l) = &b.link {
            self.link(&format!("{path}/link"), l);
        }
        self.one_of(path, "tone", b.tone.as_ref(), TONES);
        if b.title.is_none() && b.text.is_none() {
            self.err(path, "banner needs a title or a text.");
        }
    }

    fn layout_block(&mut self, path: &str, b: &LayoutBlock, in_columns: bool, count: &mut usize) {
        *count += 1;
        let OpenTagged::Known(k) = b else { return };
        if in_columns {
            let t = layout_type(k);
            if !COLUMN_CHILDREN.contains(&t) {
                self.err(path, format!("{t} cannot stand inside columns."));
            }
        }
        self.common(path, layout_common(k), in_columns);
        match k {
            KnownLayoutBlock::Hero(c)
            | KnownLayoutBlock::Featured(c)
            | KnownLayoutBlock::Row(c)
            | KnownLayoutBlock::Grid(c)
            | KnownLayoutBlock::List(c)
            | KnownLayoutBlock::CategoryTiles(c)
            | KnownLayoutBlock::Search(c)
            | KnownLayoutBlock::Text(c)
            | KnownLayoutBlock::Notice(c) => {
                self.text(path, "title", c.title.as_ref(), limits::TITLE);
                self.text(path, "text", c.text.as_ref(), limits::PARAGRAPH);
                if let Some(s) = &c.source {
                    if let Some(ids) = &s.ids {
                        for (i, id) in ids.iter().enumerate() {
                            self.item(&format!("{path}/source/ids/{i}"), id.as_str());
                        }
                    }
                }
            }
            KnownLayoutBlock::News(n) => self.text(path, "title", n.title.as_ref(), limits::TITLE),
            KnownLayoutBlock::Repeat(_) => {}
            KnownLayoutBlock::Masthead(b) => {
                self.text(path, "title", b.title.as_ref(), limits::TITLE);
                self.text(path, "eyebrow", b.eyebrow.as_ref(), limits::LABEL);
                self.text(path, "text", b.text.as_ref(), limits::TEXT);
                self.opt_image(path, b.image.as_ref());
                self.links(path, b.links.as_ref());
                self.one_of(path, "align", b.align.as_ref(), ALIGNS);
            }
            KnownLayoutBlock::Poster(b) => {
                self.item(&format!("{path}/item"), b.item.as_str());
                self.text(path, "title", b.title.as_ref(), limits::TITLE);
                self.text(path, "eyebrow", b.eyebrow.as_ref(), limits::LABEL);
                self.text(path, "text", b.text.as_ref(), limits::TEXT);
                self.opt_image(path, b.image.as_ref());
                self.one_of(path, "align", b.align.as_ref(), ALIGNS);
            }
            KnownLayoutBlock::MediaText(b) => self.media_text(path, b),
            KnownLayoutBlock::Banner(b) => self.banner(path, b),
            KnownLayoutBlock::Collection(b) => {
                self.text(path, "title", b.title.as_ref(), limits::TITLE);
                self.text(path, "text", b.text.as_ref(), limits::TEXT);
                self.opt_image(path, b.image.as_ref());
                self.source(&format!("{path}/source"), &b.source);
                if let Some(l) = &b.link {
                    self.link(&format!("{path}/link"), l);
                }
            }
            KnownLayoutBlock::Mosaic(b) => {
                self.text(path, "title", b.title.as_ref(), limits::TITLE);
                if b.cells.len() < 2 || b.cells.len() > limits::MOSAIC {
                    self.err(
                        &format!("{path}/cells"),
                        format!("mosaic has 2 to {} cells.", limits::MOSAIC),
                    );
                }
                for (i, c) in b.cells.iter().enumerate() {
                    let p = format!("{path}/cells/{i}");
                    match (&c.item, &c.link) {
                        (Some(id), None) => self.item(&format!("{p}/item"), id.as_str()),
                        (None, Some(l)) => self.link(&format!("{p}/link"), l),
                        _ => self.err(&p, "A cell needs exactly one of item and link."),
                    }
                    self.text(&p, "title", c.title.as_ref(), limits::TITLE);
                    self.text(&p, "text", c.text.as_ref(), limits::TEXT);
                    self.opt_image(&p, c.image.as_ref());
                    self.one_of(&p, "size", c.size.as_ref(), CELL_SIZES);
                }
            }
            KnownLayoutBlock::Columns(b) => {
                self.text(path, "title", b.title.as_ref(), limits::TITLE);
                if in_columns {
                    self.err(path, "columns cannot stand inside columns.");
                }
                self.columns_count(path, b.blocks.len());
                let mut sum = 0u32;
                for (i, c) in b.blocks.iter().enumerate() {
                    if let OpenTagged::Known(k) = c {
                        sum += u32::from(layout_common(k).span.unwrap_or(0));
                    }
                    self.layout_block(&format!("{path}/blocks/{i}"), c, true, count);
                }
                if sum > u32::from(limits::GRID) {
                    self.err(
                        &format!("{path}/blocks"),
                        "The spans add up to more than 12.",
                    );
                }
            }
            KnownLayoutBlock::Marquee(b) => {
                match (&b.texts, &b.source) {
                    (Some(t), None) => {
                        if t.is_empty() || t.len() > limits::MARQUEE {
                            self.err(
                                &format!("{path}/texts"),
                                format!("marquee has 1 to {} texts.", limits::MARQUEE),
                            );
                        }
                        for (i, x) in t.iter().enumerate() {
                            let n = chars(x);
                            if n > limits::MARQUEE_TEXT {
                                self.err(
                                    &format!("{path}/texts/{i}"),
                                    format!(
                                        "Text has {n} characters. The limit is {}.",
                                        limits::MARQUEE_TEXT
                                    ),
                                );
                            }
                        }
                    }
                    (None, Some(s)) => self.source(&format!("{path}/source"), s),
                    _ => self.err(path, "marquee needs exactly one of texts and source."),
                }
                self.text(path, "title", b.title.as_ref(), limits::TITLE);
                self.one_of(path, "speed", b.speed.as_ref(), SPEEDS);
            }
            KnownLayoutBlock::Divider(b) => {
                self.text(path, "label", b.label.as_ref(), limits::LABEL)
            }
            KnownLayoutBlock::Spacer(b) => self.one_of(path, "size", b.size.as_ref(), SPACER_SIZES),
        }
    }

    fn columns_count(&mut self, path: &str, n: usize) {
        if !(2..=limits::COLUMNS).contains(&n) {
            self.err(
                &format!("{path}/blocks"),
                format!("columns holds 2 to {} blocks.", limits::COLUMNS),
            );
        }
    }

    fn page_block(&mut self, path: &str, b: &PageBlock, in_columns: bool, count: &mut usize) {
        *count += 1;
        let OpenTagged::Known(k) = b else { return };
        if in_columns && !PAGE_COLUMN_CHILDREN.contains(&k.type_name()) {
            self.err(
                path,
                format!("{} cannot stand inside columns.", k.type_name()),
            );
        }
        self.common(path, k.common(), in_columns);
        if k.common().tile.is_some() {
            self.err(
                &format!("{path}/tile"),
                "Sections of a product page have no tiles.",
            );
        }
        match k {
            KnownPageBlock::Heading(b) => {
                self.required(path, "text", &b.text);
                self.text(path, "text", Some(&b.text), limits::TITLE);
                if b.level.is_some_and(|l| !(2..=3).contains(&l)) {
                    self.err(&format!("{path}/level"), "level is 2 or 3.");
                }
            }
            KnownPageBlock::Paragraph(b) => {
                self.required(path, "text", &b.text);
                self.text(path, "text", Some(&b.text), limits::PARAGRAPH);
            }
            KnownPageBlock::List(b) => {
                if b.items.is_empty() || b.items.len() > limits::LIST_ITEMS {
                    self.err(
                        &format!("{path}/items"),
                        format!("list has 1 to {} entries.", limits::LIST_ITEMS),
                    );
                }
                for (i, x) in b.items.iter().enumerate() {
                    self.text(
                        &format!("{path}/items"),
                        &i.to_string(),
                        Some(x),
                        limits::TEXT,
                    );
                }
            }
            KnownPageBlock::Quote(b) => {
                self.required(path, "text", &b.text);
                self.text(path, "text", Some(&b.text), limits::TEXT);
                self.text(path, "cite", b.cite.as_ref(), limits::LABEL * 2);
            }
            KnownPageBlock::Image(b) => {
                self.image(&format!("{path}/image"), &b.image);
                self.text(path, "caption", b.caption.as_ref(), limits::ALT);
                self.one_of(path, "width", b.width.as_ref(), &["normal", "wide"]);
            }
            KnownPageBlock::Gallery(b) => {
                if b.images.len() < 2 || b.images.len() > limits::GALLERY {
                    self.err(
                        &format!("{path}/images"),
                        format!("gallery has 2 to {} images.", limits::GALLERY),
                    );
                }
                for (i, x) in b.images.iter().enumerate() {
                    self.image(&format!("{path}/images/{i}"), x);
                }
            }
            KnownPageBlock::MediaText(b) => self.media_text(path, b),
            KnownPageBlock::Banner(b) => self.banner(path, b),
            KnownPageBlock::Columns(b) => {
                if in_columns {
                    self.err(path, "columns cannot stand inside columns.");
                }
                self.columns_count(path, b.blocks.len());
                let mut sum = 0u32;
                for (i, c) in b.blocks.iter().enumerate() {
                    if let OpenTagged::Known(k) = c {
                        sum += u32::from(k.common().span.unwrap_or(0));
                    }
                    self.page_block(&format!("{path}/blocks/{i}"), c, true, count);
                }
                if sum > u32::from(limits::GRID) {
                    self.err(
                        &format!("{path}/blocks"),
                        "The spans add up to more than 12.",
                    );
                }
            }
            KnownPageBlock::Divider(b) => self.text(path, "label", b.label.as_ref(), limits::LABEL),
            KnownPageBlock::Spacer(b) => self.one_of(path, "size", b.size.as_ref(), SPACER_SIZES),
        }
    }

    fn required(&mut self, path: &str, field: &str, t: &LocalizedText) {
        if t.is_blank() {
            self.err(&format!("{path}/{field}"), format!("{field} is empty."));
        }
    }
}

/// Value of `type` of a known layout block.
pub fn layout_type(k: &KnownLayoutBlock) -> &'static str {
    match k {
        KnownLayoutBlock::Hero(_) => "hero",
        KnownLayoutBlock::Featured(_) => "featured",
        KnownLayoutBlock::Row(_) => "row",
        KnownLayoutBlock::Grid(_) => "grid",
        KnownLayoutBlock::List(_) => "list",
        KnownLayoutBlock::CategoryTiles(_) => "category_tiles",
        KnownLayoutBlock::Search(_) => "search",
        KnownLayoutBlock::Text(_) => "text",
        KnownLayoutBlock::Notice(_) => "notice",
        KnownLayoutBlock::Repeat(_) => "repeat",
        KnownLayoutBlock::News(_) => "news",
        KnownLayoutBlock::Masthead(_) => "masthead",
        KnownLayoutBlock::Poster(_) => "poster",
        KnownLayoutBlock::MediaText(_) => "media_text",
        KnownLayoutBlock::Banner(_) => "banner",
        KnownLayoutBlock::Collection(_) => "collection",
        KnownLayoutBlock::Mosaic(_) => "mosaic",
        KnownLayoutBlock::Columns(_) => "columns",
        KnownLayoutBlock::Marquee(_) => "marquee",
        KnownLayoutBlock::Divider(_) => "divider",
        KnownLayoutBlock::Spacer(_) => "spacer",
    }
}

static EMPTY: BlockCommon = BlockCommon {
    id: None,
    style: None,
    tile: None,
    gap_before: None,
    visible: None,
    hidden: None,
    span: None,
};

/// Common fields of a known layout block.
pub fn layout_common(k: &KnownLayoutBlock) -> &BlockCommon {
    match k {
        KnownLayoutBlock::Hero(c)
        | KnownLayoutBlock::Featured(c)
        | KnownLayoutBlock::Row(c)
        | KnownLayoutBlock::Grid(c)
        | KnownLayoutBlock::List(c)
        | KnownLayoutBlock::CategoryTiles(c)
        | KnownLayoutBlock::Search(c)
        | KnownLayoutBlock::Text(c)
        | KnownLayoutBlock::Notice(c) => &c.common,
        KnownLayoutBlock::News(n) => &n.common,
        KnownLayoutBlock::Repeat(_) => &EMPTY,
        KnownLayoutBlock::Masthead(b) => &b.common,
        KnownLayoutBlock::Poster(b) => &b.common,
        KnownLayoutBlock::MediaText(b) => &b.common,
        KnownLayoutBlock::Banner(b) => &b.common,
        KnownLayoutBlock::Collection(b) => &b.common,
        KnownLayoutBlock::Mosaic(b) => &b.common,
        KnownLayoutBlock::Columns(b) => &b.common,
        KnownLayoutBlock::Marquee(b) => &b.common,
        KnownLayoutBlock::Divider(b) => &b.common,
        KnownLayoutBlock::Spacer(b) => &b.common,
    }
}

/// Checks a layout per change 2027-01-K1 (tools before publishing).
/// The function checks tab IDs itself; `known.tabs` is overwritten.
pub fn validate_layout(l: &Layout, known: &Known<'_>) -> Vec<Issue> {
    let tabs: BTreeSet<String> = l.tabs.iter().map(|t| t.id.clone()).collect();
    let mut v = V {
        out: Vec::new(),
        ids: BTreeSet::new(),
        known: Known {
            tabs: Some(&tabs),
            ..known.clone()
        },
        images: 0,
    };
    let mut seen = BTreeSet::new();
    for (ti, t) in l.tabs.iter().enumerate() {
        let tp = format!("/tabs/{ti}");
        if !seen.insert(t.id.clone()) {
            v.err(
                &format!("{tp}/id"),
                format!("Tab id '{}' is used twice.", t.id),
            );
        }
        v.text(&tp, "title", Some(&t.title), limits::LABEL);
        let mut count = 0;
        for (bi, b) in t.blocks.iter().enumerate() {
            v.layout_block(&format!("{tp}/blocks/{bi}"), b, false, &mut count);
        }
        if count > limits::TAB_BLOCKS {
            v.err(
                &format!("{tp}/blocks"),
                format!(
                    "This tab has {count} blocks. The limit is {}.",
                    limits::TAB_BLOCKS
                ),
            );
        }
    }
    v.out
}

/// Checks the sections of a product page (`page_blocks`).
pub fn validate_page_blocks(blocks: &[PageBlock], known: &Known<'_>) -> Vec<Issue> {
    let mut v = V {
        out: Vec::new(),
        ids: BTreeSet::new(),
        known: known.clone(),
        images: 0,
    };
    if blocks.len() > limits::PAGE_BLOCKS {
        v.err(
            "/page_blocks",
            format!(
                "There are {} sections. The limit is {}.",
                blocks.len(),
                limits::PAGE_BLOCKS
            ),
        );
    }
    let mut count = 0;
    for (i, b) in blocks.iter().enumerate() {
        v.page_block(&format!("/page_blocks/{i}"), b, false, &mut count);
    }
    if count > limits::PAGE_BLOCKS_TOTAL {
        v.err(
            "/page_blocks",
            format!(
                "There are {count} sections with columns. The limit is {}.",
                limits::PAGE_BLOCKS_TOTAL
            ),
        );
    }
    if v.images > limits::PAGE_IMAGES {
        v.err(
            "/page_blocks",
            format!(
                "There are {} images. The limit is {}.",
                v.images,
                limits::PAGE_IMAGES
            ),
        );
    }
    v.out
}

/// All content-addressed images (`asset`) in sections of a product page.
pub fn page_assets(blocks: &[PageBlock]) -> Vec<Sha256Hash> {
    let mut out = Vec::new();
    fn img(out: &mut Vec<Sha256Hash>, i: Option<&ImageRef>) {
        if let Some(h) = i.and_then(|i| i.asset.as_ref()) {
            out.push(*h);
        }
    }
    for b in blocks {
        let OpenTagged::Known(k) = b else { continue };
        match k {
            KnownPageBlock::Image(x) => img(&mut out, Some(&x.image)),
            KnownPageBlock::Gallery(x) => x.images.iter().for_each(|i| img(&mut out, Some(i))),
            KnownPageBlock::MediaText(x) => img(&mut out, x.image.as_ref()),
            KnownPageBlock::Banner(x) => img(&mut out, x.image.as_ref()),
            KnownPageBlock::Columns(x) => out.extend(page_assets(&x.blocks)),
            _ => {}
        }
    }
    out
}

/// All content-addressed images (`asset`) in a layout.
pub fn layout_assets(l: &Layout) -> Vec<Sha256Hash> {
    fn img(out: &mut Vec<Sha256Hash>, i: Option<&ImageRef>) {
        if let Some(h) = i.and_then(|i| i.asset.as_ref()) {
            out.push(*h);
        }
    }
    fn walk(out: &mut Vec<Sha256Hash>, blocks: &[LayoutBlock]) {
        for b in blocks {
            let OpenTagged::Known(k) = b else { continue };
            match k {
                KnownLayoutBlock::Masthead(x) => img(out, x.image.as_ref()),
                KnownLayoutBlock::Poster(x) => img(out, x.image.as_ref()),
                KnownLayoutBlock::MediaText(x) => img(out, x.image.as_ref()),
                KnownLayoutBlock::Banner(x) => img(out, x.image.as_ref()),
                KnownLayoutBlock::Collection(x) => img(out, x.image.as_ref()),
                KnownLayoutBlock::Mosaic(x) => {
                    x.cells.iter().for_each(|c| img(out, c.image.as_ref()))
                }
                KnownLayoutBlock::Columns(x) => walk(out, &x.blocks),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for t in &l.tabs {
        walk(&mut out, &t.blocks);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(blocks: serde_json::Value) -> Layout {
        serde_json::from_value(serde_json::json!({
            "tabs": [{"id": "start", "title": "Start", "blocks": blocks},
                     {"id": "games", "title": "Games", "blocks": []}]
        }))
        .unwrap()
    }

    fn items() -> BTreeSet<String> {
        ["de.a.one", "de.a.two"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect()
    }

    #[test]
    fn all_new_blocks_read_and_pass() {
        let l = layout(serde_json::json!([
            {"type": "masthead", "id": "top", "title": "Winter", "eyebrow": "New",
             "image": {"look": "key_art", "alt": "Snowy hills"}, "align": "center",
             "links": [{"to": "tab", "id": "games", "label": "Games"},
                       {"to": "url", "url": "https://example.org/x", "label": "Blog"}]},
            {"type": "poster", "item": "de.a.one", "style": "glow", "gap_before": "l"},
            {"type": "media_text", "title": "Made here", "text": "Story", "side": "end",
             "image": {"asset": "sha256:0000000000000000000000000000000000000000000000000000000000000000", "decorative": true}},
            {"type": "banner", "text": "Sale ends Sunday", "tone": "accent",
             "link": {"to": "query", "query": {"sort": "updated", "limit": 12}, "label": "See all"}},
            {"type": "collection", "title": "Picks", "source": {"ids": ["de.a.one", "de.a.two"]},
             "link": {"to": "collection", "id": "de.a.two"}, "tile": "poster"},
            {"type": "mosaic", "cells": [{"item": "de.a.one", "size": "l"}, {"link": {"to": "item", "id": "de.a.two"}}]},
            {"type": "columns", "blocks": [
                {"type": "text", "title": "A", "text": "x", "span": 8},
                {"type": "notice", "text": "y", "span": 4}]},
            {"type": "marquee", "texts": ["One", "Two"], "speed": "slow"},
            {"type": "divider", "label": "More"},
            {"type": "spacer", "size": "xl",
             "visible": {"from": "2027-01-01T00:00:00Z", "until": "2027-02-01T00:00:00Z"}}
        ]));
        let ids = items();
        let keys: BTreeSet<String> = ["key_art".to_owned()].into();
        let issues = validate_layout(
            &l,
            &Known {
                items: Some(&ids),
                look_assets: Some(&keys),
                ..Known::default()
            },
        );
        assert!(issues.is_empty(), "{issues:?}");
        // Round trip without loss.
        let back: Layout = serde_json::from_value(serde_json::to_value(&l).unwrap()).unwrap();
        assert_eq!(back, l);
        assert_eq!(layout_assets(&l).len(), 1);
    }

    #[test]
    fn layout_errors_are_found() {
        let l = layout(serde_json::json!([
            {"type": "masthead", "id": "Top", "links": [
                {"to": "url", "url": "http://example.org"},
                {"to": "buy", "id": "x"},
                {"to": "tab", "id": "nope"}]},
            {"type": "poster", "item": "de.a.missing"},
            {"type": "media_text", "image": {"look": "nope"}},
            {"type": "text", "title": "x", "span": 4},
            {"type": "columns", "blocks": [{"type": "row", "span": 13}]},
            {"type": "mosaic", "cells": [{"item": "de.a.one", "link": {"to": "item", "id": "de.a.one"}}]},
            {"type": "marquee"},
            {"type": "spacer", "size": "huge", "gap_before": "xxl",
             "visible": {"from": "2027-02-01T00:00:00Z", "until": "2027-01-01T00:00:00Z"}},
            {"type": "text", "id": "a"}, {"type": "text", "id": "a"}
        ]));
        let ids = items();
        let keys = BTreeSet::new();
        let issues = validate_layout(
            &l,
            &Known {
                items: Some(&ids),
                look_assets: Some(&keys),
                ..Known::default()
            },
        );
        let text = issues
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        for want in [
            "/tabs/0/blocks/0/id",
            "/tabs/0/blocks/0/links",
            "/tabs/0/blocks/0/links/0/url",
            "/tabs/0/blocks/0/links/1/to",
            "/tabs/0/blocks/0/links/2/id",
            "/tabs/0/blocks/1/item",
            "/tabs/0/blocks/2/image/look",
            "/tabs/0/blocks/2/image/alt",
            "/tabs/0/blocks/2: media_text needs",
            "/tabs/0/blocks/3/span",
            "/tabs/0/blocks/4/blocks/0: row cannot",
            "/tabs/0/blocks/4/blocks/0/span",
            "/tabs/0/blocks/4/blocks: columns holds",
            "/tabs/0/blocks/5/cells: mosaic",
            "/tabs/0/blocks/5/cells/0: A cell",
            "/tabs/0/blocks/6: marquee",
            "/tabs/0/blocks/7/size",
            "/tabs/0/blocks/7/gap_before",
            "/tabs/0/blocks/7/visible",
            "/tabs/0/blocks/9/id: id 'a' is used twice",
        ] {
            assert!(text.contains(want), "missing {want} in\n{text}");
        }
    }

    #[test]
    fn page_blocks_validate() {
        let ok: Vec<PageBlock> = serde_json::from_value(serde_json::json!([
            {"type": "heading", "text": "Features", "level": 2},
            {"type": "paragraph", "text": "**Fast** and small.", "style": "card"},
            {"type": "list", "items": ["One", "Two"], "ordered": true},
            {"type": "quote", "text": "Great game", "cite": "A magazine"},
            {"type": "image", "image": {"asset": "sha256:1111111111111111111111111111111111111111111111111111111111111111", "alt": "Map"}, "width": "wide"},
            {"type": "gallery", "images": [{"look": "a", "alt": "A"}, {"look": "b", "alt": "B"}]},
            {"type": "columns", "blocks": [{"type": "paragraph", "text": "L"}, {"type": "quote", "text": "R"}]},
            {"type": "banner", "title": "Soundtrack", "link": {"to": "item", "id": "de.a.two"}},
            {"type": "divider"}, {"type": "spacer"},
            {"type": "x-unknown", "foo": 1}
        ]))
        .unwrap();
        let ids = items();
        let k = Known {
            items: Some(&ids),
            ..Known::default()
        };
        assert!(validate_page_blocks(&ok, &k).is_empty());
        assert_eq!(page_assets(&ok).len(), 1);

        let many: Vec<PageBlock> = (0..41)
            .map(|_| serde_json::from_value(serde_json::json!({"type": "divider"})).unwrap())
            .collect();
        assert!(
            validate_page_blocks(&many, &k)[0]
                .text
                .contains("limit is 40")
        );

        let bad: Vec<PageBlock> = serde_json::from_value(serde_json::json!([
            {"type": "heading", "text": "", "level": 1},
            {"type": "paragraph", "text": "x".repeat(2001)},
            {"type": "gallery", "images": [{"look": "a"}]},
            {"type": "columns", "blocks": [{"type": "gallery", "images": []}, {"type": "columns", "blocks": []}]},
            {"type": "banner", "text": "x", "tile": "t", "link": {"to": "url", "url": "javascript:alert(1)"}}
        ]))
        .unwrap();
        let text = validate_page_blocks(&bad, &k)
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        for want in [
            "/page_blocks/0/text: text is empty",
            "/page_blocks/0/level",
            "/page_blocks/1/text: text has 2001",
            "/page_blocks/2/images: gallery has",
            "/page_blocks/2/images/0/alt",
            "/page_blocks/3/blocks/0: gallery cannot",
            "/page_blocks/3/blocks/1: columns cannot",
            "/page_blocks/4/tile",
            "/page_blocks/4/link/url",
        ] {
            assert!(text.contains(want), "missing {want} in\n{text}");
        }
    }

    #[test]
    fn windows_and_hidden() {
        let c: BlockCommon = serde_json::from_value(serde_json::json!({
            "visible": {"from": "2027-01-01T00:00:00Z", "until": "2027-01-02T00:00:00Z"}
        }))
        .unwrap();
        let from = "2027-01-01T00:00:00Z".parse::<UtcTime>().unwrap().unix();
        assert!(!c.shown_at(from - 1));
        assert!(c.shown_at(from));
        assert!(!c.shown_at(from + 86_400));
        let h = BlockCommon {
            hidden: Some(true),
            ..BlockCommon::default()
        };
        assert!(!h.shown_at(from));
    }

    #[test]
    fn urls() {
        assert!(is_safe_url("https://example.org/a?b=c"));
        assert!(!is_safe_url("http://example.org"));
        assert!(!is_safe_url("https://user:pw@example.org"));
        assert!(!is_safe_url("javascript:alert(1)"));
        assert!(!is_safe_url("fsip://x"));
    }
}
