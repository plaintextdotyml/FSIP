//! Description blocks (spec §6). Field names inside the blocks follow the schema
//! (marked there as an "assumption"; the spec only names the types).

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::enums::DescriptionBlockType;
use crate::hash::Sha256Hash;
use crate::tagged::{KnownTags, OpenTagged};
use crate::text::LocalizedText;

/// A known description block.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum KnownBlock {
    /// Heading.
    Heading {
        /// Text.
        text: LocalizedText,
        /// Level 1–3.
        level: Option<u8>,
    },
    /// Paragraph (bold, italic, link as light markup, no HTML).
    Paragraph {
        /// Text.
        text: LocalizedText,
    },
    /// List.
    List {
        /// Numbered?
        ordered: Option<bool>,
        /// Entries.
        items: Vec<LocalizedText>,
    },
    /// Image (alt text REQUIRED).
    Image {
        /// Asset.
        asset: Sha256Hash,
        /// Alt-Text.
        alt: LocalizedText,
        /// Caption.
        caption: Option<LocalizedText>,
    },
    /// Video.
    Video {
        /// Asset.
        asset: Sha256Hash,
        /// Thumbnail.
        poster: Option<Sha256Hash>,
        /// Alt-Text.
        alt: Option<LocalizedText>,
        /// Caption.
        caption: Option<LocalizedText>,
    },
    /// Table.
    Table {
        /// Header row.
        header: Option<Vec<LocalizedText>>,
        /// Rows.
        rows: Vec<Vec<LocalizedText>>,
    },
    /// Code.
    Code {
        /// Source code.
        code: String,
        /// Language.
        language: Option<String>,
    },
    /// Callout.
    Notice {
        /// Text.
        text: LocalizedText,
        /// Level, e.g. `info`.
        level: Option<String>,
    },
    /// Link.
    Link {
        /// Target.
        url: String,
        /// Text.
        text: Option<LocalizedText>,
    },
}

impl KnownTags for KnownBlock {
    fn is_known_tag(tag: &str) -> bool {
        DescriptionBlockType::parse(tag).is_known()
    }
}

/// Description block; the client skips unknown types.
pub type DescriptionBlock = OpenTagged<KnownBlock>;

/// List of blocks.
pub type Blocks = Vec<DescriptionBlock>;
