//! Translations, search data, search, feeds (spec §6, §3).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::common::ItemId;
use crate::enums::SortKey;
use crate::text::LocalizedText;

/// Translations `{pub}/strings/{hash}.json` for one language.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Strings {
    /// Version.
    pub version: Option<u64>,
    /// BCP-47-Tag.
    pub language: String,
    /// Key (without `t:`) → text.
    pub strings: BTreeMap<String, String>,
}

impl Strings {
    /// Resolves a text: `t:…` via this table, otherwise the fallback chain.
    pub fn resolve<'a>(&'a self, text: &'a LocalizedText, preferred: &[&str]) -> Option<&'a str> {
        match text.string_key() {
            Some(key) => self.strings.get(key).map(String::as_str),
            None => text.resolve(preferred),
        }
    }
}

/// Resolves a text via several translation tables (in fallback chain order).
pub fn resolve_text<'a>(
    text: &'a LocalizedText,
    tables: &[&'a Strings],
    preferred: &[&str],
) -> Option<&'a str> {
    match text.string_key() {
        Some(key) => tables
            .iter()
            .find_map(|t| t.strings.get(key).map(String::as_str)),
        None => text.resolve(preferred),
    }
}

/// Search data `{pub}/search-index/{hash}.json`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchIndex {
    /// Version.
    pub version: Option<u64>,
    /// Entries.
    pub entries: Vec<SearchIndexEntry>,
}

/// Entry in the search data.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchIndexEntry {
    /// ID.
    pub id: ItemId,
    /// Title.
    pub title: LocalizedText,
    /// Tags.
    pub tags: Option<Vec<LocalizedText>>,
    /// Full text.
    pub text: Option<LocalizedText>,
}

/// Query parameters of `GET {pub}/search` (closed: unknown parameters → 400).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchRequest {
    /// Search text.
    pub q: Option<String>,
    /// Filter as base64url JSON (see [`crate::common::encode_filter`]).
    pub filter: Option<String>,
    /// Sort order.
    pub sort: Option<SortKey>,
    /// Count 1–100, default 20.
    pub limit: Option<u32>,
    /// Cursor.
    pub cursor: Option<String>,
}

/// Default search count.
pub const SEARCH_DEFAULT_LIMIT: u32 = 20;
/// Maximum search count.
pub const SEARCH_MAX_LIMIT: u32 = 100;

/// Search response.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResponse {
    /// Hits.
    pub ids: Vec<ItemId>,
    /// Next cursor.
    pub next_cursor: Option<String>,
    /// Total count.
    pub total: Option<u64>,
}

/// Personal list `GET {me}/feeds/{id}`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feed {
    /// ID.
    pub id: String,
    /// Title.
    pub title: Option<LocalizedText>,
    /// Items.
    pub items: Vec<ItemId>,
    /// Next cursor.
    pub next_cursor: Option<String>,
}
