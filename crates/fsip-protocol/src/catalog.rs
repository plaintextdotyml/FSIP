//! Catalog `catalog/0` (head) and `catalog/1…n` (parts) (spec §6).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::common::{ItemId, Price};
use crate::enums::{CatalogMode, ContentKind, ItemAccess, SortKey};
use crate::error::ProtocolError;
use crate::hash::Sha256Hash;
use crate::text::LocalizedText;
use crate::time::UtcTime;

/// SHA-256 of the placeholder icon the packaging tool `fsip` sets when no icon
/// is given. Clients MAY replace it with their own rendering.
pub const PLACEHOLDER_ICON_SHA256: &str =
    "fe82101cdf3b25c3c2aea1a5dc551f4b3ddb11e4f170e54676fda6b9257e727a";

/// Is `icon` the packaging tool's placeholder icon?
pub fn is_placeholder_icon(icon: &Sha256Hash) -> bool {
    icon.to_hex() == PLACEHOLDER_ICON_SHA256
}

/// Value of a filter on an entry: single value or list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FacetValue {
    /// Single value.
    One(serde_json::Value),
    /// List.
    Many(Vec<serde_json::Value>),
}

/// Price or free text for the list (schema assumption).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PriceHint {
    /// Structured price.
    Price(Price),
    /// Text.
    Text(LocalizedText),
}

/// Fields shared by catalog entry and product page (spec §6).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntrySummary {
    /// ID.
    pub id: ItemId,
    /// Item kind.
    pub kind: ContentKind,
    /// Name.
    pub name: LocalizedText,
    /// Short description.
    pub summary: LocalizedText,
    /// Icon.
    pub icon: Sha256Hash,
    /// Access.
    pub access: ItemAccess,
    /// Categories.
    pub categories: Option<Vec<String>>,
    /// Tags.
    pub tags: Option<Vec<LocalizedText>>,
    /// Filter values.
    pub facets: Option<BTreeMap<String, FacetValue>>,
    /// Updated.
    pub updated: Option<UtcTime>,
    /// Published.
    pub released: Option<UtcTime>,
    /// Price information.
    pub price_hint: Option<PriceHint>,
    /// Minimum age for the list.
    pub rating_age: Option<u8>,
    /// Platforms (catalog: for filters without a product page).
    pub platforms: Option<Vec<crate::common::PlatformTarget>>,
    /// Markets: countries (ISO 3166-1 alpha-2) and groups (`EU`, `*`) in which the
    /// item is visible and available; if the field is missing, `*` applies (change 2027-01-F).
    pub markets: Option<Vec<String>>,
    /// Countries in which the item is never available (takes precedence over `markets`;
    /// change 2027-01-I).
    pub markets_exclude: Option<Vec<String>>,
    /// Edition: `full` (default) or `demo` (change 2027-01-I).
    pub edition: Option<String>,
    /// With `edition: "demo"`: ID of the full product.
    pub demo_of: Option<ItemId>,
    /// Base this item extends (add-on; list with at most one item,
    /// change 2027-01-J1). The product page has the same under `relations`.
    pub extends: Option<Vec<ItemId>>,
    /// Extra for these items (change 2027-01-J1).
    pub companion_of: Option<Vec<ItemId>>,
}

impl EntrySummary {
    /// A game? (category `game`, `games` or `games/…`): the launch button is then called
    /// "Play", otherwise "Open" (decision 2027-01).
    pub fn is_game(&self) -> bool {
        self.categories.iter().flatten().any(|c| {
            let c = c.to_ascii_lowercase();
            c == "game" || c == "games" || c.starts_with("games/") || c.starts_with("game/")
        })
    }

    /// Is the item a demo?
    pub fn is_demo(&self) -> bool {
        self.edition.as_deref() == Some("demo")
    }

    /// Base of an add-on according to the catalog entry.
    pub fn base(&self) -> Option<&ItemId> {
        self.extends.as_ref()?.first()
    }

    /// Main entry: neither add-on nor extra nor demo (spec §6 "Layout", start view).
    pub fn is_main(&self) -> bool {
        self.base().is_none()
            && self.companion_of.as_ref().is_none_or(Vec::is_empty)
            && !self.is_demo()
    }
}

/// Category.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    /// ID.
    pub id: String,
    /// Name.
    pub name: LocalizedText,
    /// Parent category.
    pub parent: Option<String>,
    /// Icon.
    pub icon: Option<Sha256Hash>,
}

/// Filter with values (source for `repeat`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Facet {
    /// ID.
    pub id: String,
    /// Name.
    pub name: Option<LocalizedText>,
    /// Values.
    #[serde(default)]
    pub values: Vec<FacetOption>,
}

/// One value of a filter.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FacetOption {
    /// Value (string or number).
    pub value: serde_json::Value,
    /// Display name.
    pub label: Option<LocalizedText>,
}

/// Catalog head (`part: 0`) or part (`part ≥ 1`).
///
/// Only the head carries `mode`, `parts`, `categories`, `facets`, `sorts`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogPart {
    /// Part number.
    pub part: u32,
    /// Version.
    pub version: Option<u64>,
    /// Load mode (head only, default `full`).
    pub mode: Option<CatalogMode>,
    /// Number of further parts (head only).
    pub parts: Option<u32>,
    /// Categories (head only).
    pub categories: Option<Vec<Category>>,
    /// Filters (head only).
    pub facets: Option<Vec<Facet>>,
    /// Sort orders (head only; missing = all five).
    pub sorts: Option<Vec<SortKey>>,
    /// Entries.
    pub entries: Option<Vec<EntrySummary>>,
    /// The store's feed (spec §6 "News" item 6, head only).
    pub news: Option<ItemId>,
    /// Title of an area (only `catalog/0` of an access area, `spaces@1`).
    pub title: Option<crate::text::LocalizedText>,
}

impl CatalogPart {
    /// Is this the head `catalog/0`?
    pub fn is_head(&self) -> bool {
        self.part == 0
    }

    /// Effective load mode.
    pub fn effective_mode(&self) -> CatalogMode {
        self.mode.clone().unwrap_or(CatalogMode::Full)
    }

    /// Effective sort orders (missing = all five, spec §6).
    pub fn effective_sorts(&self) -> Vec<SortKey> {
        self.sorts.clone().unwrap_or_else(|| {
            vec![
                SortKey::Title,
                SortKey::Updated,
                SortKey::Released,
                SortKey::Price,
                SortKey::Popularity,
            ]
        })
    }

    /// Parts from 1 carry no head fields and MUST have `entries`.
    pub fn validate_structure(&self) -> Result<(), ProtocolError> {
        if self.is_head() {
            return Ok(());
        }
        let head_fields = self.mode.is_some()
            || self.parts.is_some()
            || self.categories.is_some()
            || self.facets.is_some()
            || self.sorts.is_some();
        if head_fields || self.entries.is_none() {
            return Err(ProtocolError::Invalid(format!(
                "catalog/{}: a part must not carry head fields and needs entries",
                self.part
            )));
        }
        Ok(())
    }
}
