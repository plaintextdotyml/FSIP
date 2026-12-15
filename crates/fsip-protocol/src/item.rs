//! Product page `{pub}/items/{hash}.json` (spec §6, §8, §10, §11) and age ratings.

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::blocks::Blocks;
use crate::catalog::EntrySummary;
use crate::common::{ItemId, OneOrMany, Seller};
use crate::enums::{AgeRatingType, MediaType, RatingBinding, RatingSourceMethod};
use crate::hash::Sha256Hash;
use crate::text::LocalizedText;
use crate::time::UtcTime;

/// Product page: catalog fields plus full details.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// Fields shared with the catalog entry.
    #[serde(flatten)]
    pub entry: EntrySummary,
    /// Version of the file.
    pub version: Option<u64>,
    /// Publisher.
    pub publisher: String,
    /// Developer.
    pub developer: String,
    /// Description.
    pub description: Blocks,
    /// Images and videos.
    pub media: Option<Vec<MediaItem>>,
    /// System requirements (structure not defined).
    pub requirements: Option<serde_json::Value>,
    /// Relations.
    pub relations: Option<Relations>,
    /// Age rating(s) in schema form (`age_rating`).
    pub age_rating: Option<OneOrMany<AgeRating>>,
    /// Age ratings in spec form (`age_ratings`, spec §10).
    pub age_ratings: Option<Vec<AgeRating>>,
    /// Audience (spec §10).
    pub target_audience: Option<TargetAudience>,
    /// Legal details.
    pub legal: Option<ItemLegal>,
    /// Attestations (DSSE envelopes, spec §11).
    pub attestations: Option<Vec<serde_json::Value>>,
    /// Offers (IDs).
    pub offers: Option<Vec<String>>,
    /// External DRM (spec §11).
    pub drm: Option<Drm>,
    /// Target for kind `link`.
    pub url: Option<String>,
    /// Purchase without a backend (spec §8).
    pub external_purchase_url: Option<String>,
    /// Adults only.
    pub adult_only: Option<bool>,
    /// Install target relative to the base app with `relations.extends` (spec §7).
    pub target_dir: Option<String>,
    /// Contained items for kind `collection` (at most 200; change 2027-01-J1).
    pub contains: Option<Vec<ItemId>>,
    /// Posts of a news feed on this page (spec §6 "News" item 6).
    pub news: Option<crate::news::ItemNews>,
    /// Turn off ratings for this item (`feedback: false`, spec §16).
    pub feedback: Option<bool>,
    /// Custom sections below the header (change 2027-01-K1, at most 40).
    pub page_blocks: Option<Vec<crate::page::PageBlock>>,
}

impl Item {
    /// All age ratings, whether given as `age_rating` or `age_ratings`.
    pub fn all_age_ratings(&self) -> Vec<&AgeRating> {
        let mut out: Vec<&AgeRating> = Vec::new();
        if let Some(r) = &self.age_rating {
            out.extend(r.as_slice());
        }
        if let Some(r) = &self.age_ratings {
            out.extend(r.iter());
        }
        out
    }
}

/// Image or video.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaItem {
    /// Kind.
    #[serde(rename = "type")]
    pub media_type: MediaType,
    /// Asset.
    pub asset: Sha256Hash,
    /// Thumbnail.
    pub poster: Option<Sha256Hash>,
    /// Alt text (REQUIRED for images).
    pub alt: Option<LocalizedText>,
    /// Caption.
    pub caption: Option<LocalizedText>,
}

/// Relations to other items.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Relations {
    /// Requires.
    pub requires: Option<Vec<ItemId>>,
    /// Extends.
    pub extends: Option<Vec<ItemId>>,
    /// Conflicts with.
    pub conflicts: Option<Vec<ItemId>>,
    /// Add-ons this base acknowledges (ordered, at most 500; change 2027-01-J1).
    pub addons: Option<Vec<ItemId>>,
    /// Extra for these items, usable on its own (at most 8).
    pub companion_of: Option<Vec<ItemId>>,
    /// Editorial hints without technical effect (at most 12).
    pub related: Option<Vec<ItemId>>,
}

/// Legal details of the item (spec §10).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ItemLegal {
    /// Different seller.
    pub seller: Option<Seller>,
    /// License.
    pub license: Option<LocalizedText>,
    /// License URL.
    pub license_url: Option<String>,
    /// Updates promised until.
    pub support_until: Option<UtcTime>,
    /// SBOM.
    pub sbom_url: Option<String>,
}

/// External DRM (spec §11).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drm {
    /// System, z. B. `widevine`.
    pub system: String,
    /// License server.
    pub license_url: Option<String>,
    /// Stream.
    pub stream: Option<DrmStream>,
}

/// Stream details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrmStream {
    /// Format, z. B. `dash`.
    pub format: String,
    /// URL.
    pub url: String,
}

/// Audience (spec §10), not an age limit.
#[skip_serializing_none]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TargetAudience {
    /// Minimum age.
    pub min_age: Option<u8>,
    /// Maximum age.
    pub max_age: Option<u8>,
}

/// Age rating. Combines the spec form (spec §10) and the short schema form
/// (`system` + `rating`); all fields except `system` are optional.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgeRating {
    /// System, z. B. `USK`, `PEGI`, `usk`, `x-…`.
    pub system: String,
    /// Short schema form: rating as a number or text.
    pub rating: Option<serde_json::Value>,
    /// Country codes, groups (`EU`) or `*`.
    pub regions: Option<Vec<String>>,
    /// Item kind (e.g. `game`).
    pub content_kind: Option<String>,
    /// Kind.
    #[serde(rename = "type")]
    pub rating_type: Option<AgeRatingType>,
    /// Original label.
    pub value: Option<String>,
    /// Minimum age.
    pub min_age: Option<u8>,
    /// Maximum age.
    pub max_age: Option<u8>,
    /// Accompanied from.
    pub accompanied: Option<u8>,
    /// Bindingness.
    pub binding: Option<RatingBinding>,
    /// Descriptors.
    pub descriptors: Option<Vec<String>>,
    /// Interactive elements.
    pub interactive_elements: Option<Vec<String>>,
    /// Origin.
    pub source: Option<AgeRatingSource>,
    /// Display.
    pub label: Option<AgeRatingLabel>,
    /// Adults only (short schema form).
    pub adult_only: Option<bool>,
}

/// Origin of an age rating.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgeRatingSource {
    /// Procedure.
    pub method: RatingSourceMethod,
    /// Certificate.
    pub certificate: Option<String>,
    /// Issued.
    pub issued: Option<String>,
    /// Bound release manifest.
    pub manifest: Option<Sha256Hash>,
}

/// Display of an age rating; the text is required (spec §10, B.6).
///
/// The former `icon` field is gone: it is tolerated and ignored when reading and
/// never written again.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgeRatingLabel {
    /// Text.
    pub text: LocalizedText,
    /// Image of the official rating label, provided by the server (MAY).
    pub badge: Option<RatingBadge>,
    /// Deprecated (`label.icon`): only read so that `fsip inspect` can warn.
    #[serde(default, skip_serializing)]
    pub icon: Option<serde_json::Value>,
}

/// Hash-referenced image of the official rating label (`label.badge`, B.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatingBadge {
    /// Hash of a PNG file under `assets/` of the same tree.
    pub asset: Sha256Hash,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Alt text; MUST name the system and level.
    pub alt: LocalizedText,
}

/// Largest edge length of a rating label image (B.6).
pub const BADGE_MAX_PIXELS: u32 = 512;
/// Largest file size of a rating label image (B.6).
pub const BADGE_MAX_BYTES: u64 = 256 * 1024;

/// May the client show the label image of a rating? Rules 1 and 2 from
/// B.6 (without checking the image file itself, see [`check_badge_png`]).
pub fn badge_allowed(r: &AgeRating) -> bool {
    let Some(badge) = r.label.as_ref().and_then(|l| l.badge.as_ref()) else {
        return false;
    };
    let source_ok = r.source.as_ref().is_some_and(|s| {
        matches!(
            s.method,
            RatingSourceMethod::Authority | RatingSourceMethod::Iarc
        ) && s
            .certificate
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty())
    });
    let type_ok = !matches!(
        r.rating_type,
        Some(
            AgeRatingType::Pending
                | AgeRatingType::Unrated
                | AgeRatingType::Refused
                | AgeRatingType::Exempt
        )
    );
    let alt_ok = !badge.alt.is_blank();
    let size_ok = (1..=BADGE_MAX_PIXELS).contains(&badge.width)
        && (1..=BADGE_MAX_PIXELS).contains(&badge.height);
    source_ok && type_ok && alt_ok && size_ok
}

/// Errors of a rating label image file (B.6).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BadgeImageError {
    /// Not a PNG.
    #[error("not a PNG")]
    NotPng,
    /// File too large.
    #[error("file too large: {0} bytes (at most 256 KiB)")]
    TooLarge(u64),
    /// Image too large.
    #[error("image too large: {0} × {1} pixels (at most 512 × 512)")]
    TooManyPixels(u32, u32),
}

/// Checks a rating label image file: PNG signature, IHDR, size. Returns width and height.
pub fn check_badge_png(bytes: &[u8]) -> Result<(u32, u32), BadgeImageError> {
    const SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    let len = bytes.len() as u64;
    if len > BADGE_MAX_BYTES {
        return Err(BadgeImageError::TooLarge(len));
    }
    if bytes.len() < 24 || &bytes[..8] != SIG || &bytes[12..16] != b"IHDR" {
        return Err(BadgeImageError::NotPng);
    }
    let dim = |o: usize| {
        bytes
            .get(o..o + 4)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map(u32::from_be_bytes)
            .unwrap_or(0)
    };
    let (w, h) = (dim(16), dim(20));
    if w == 0 || h == 0 {
        return Err(BadgeImageError::NotPng);
    }
    if w > BADGE_MAX_PIXELS || h > BADGE_MAX_PIXELS {
        return Err(BadgeImageError::TooManyPixels(w, h));
    }
    Ok((w, h))
}

/// Picks the matching age rating for a country (spec §10, "Selection in the client").
///
/// Order: exactly the country, then a group from `groups` (e.g. `EU`), then `*`.
/// With several matches `legal` wins over `advisory` and authority over IARC over
/// self-assessment. `None` means "not rated" (`unrated`).
pub fn select_age_rating<'a>(
    ratings: &[&'a AgeRating],
    country: &str,
    groups: &[&str],
) -> Option<&'a AgeRating> {
    type Matcher<'m> = Box<dyn Fn(&str) -> bool + 'm>;
    let tiers: [Matcher<'_>; 3] = [
        Box::new(|r: &str| r.eq_ignore_ascii_case(country)),
        Box::new(|r: &str| groups.iter().any(|g| g.eq_ignore_ascii_case(r))),
        Box::new(|r: &str| r == "*"),
    ];
    let rank = |r: &AgeRating| {
        let binding = match r.binding {
            Some(RatingBinding::Legal) => 0,
            _ => 1,
        };
        let source = match r.source.as_ref().map(|s| &s.method) {
            Some(RatingSourceMethod::Authority) => 0,
            Some(RatingSourceMethod::Iarc) => 1,
            Some(RatingSourceMethod::SelfRated) => 3,
            _ => 2,
        };
        (binding, source)
    };
    tiers.iter().find_map(|matches| {
        ratings
            .iter()
            .copied()
            .filter(|r| {
                r.regions
                    .as_ref()
                    .is_some_and(|rs| rs.iter().any(|x| matches(x)))
            })
            .min_by_key(|r| rank(r))
    })
}
