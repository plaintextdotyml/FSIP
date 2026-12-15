//! Age badges (spec §10, server guide §6, decision 6, the client's requirements).
//!
//! - The client shows a badge **only when a rating exists**. Without a
//!   rating there is no badge (internally `unrated` in DE still counts as 18).
//! - Image source in this order: the UI's local label pack
//!   (`ui/ratings/`, never in the repository) → the server's image (`label.badge`, signed
//!   via the hash, only with `authority`/`iarc` with a certificate, alt text required) →
//!   our own neutral text badge ("USK 16"), no imitation of official marks.
//! - The level's text always comes from the structured fields, never from the image.
//! - Descriptors (`descriptors`) and usage risks as stable codes with German texts;
//!   unknown codes appear as the server's free text.

use fsip_protocol::item::badge_allowed;
use fsip_protocol::{AgeRating, AgeRatingType, RatingSourceMethod};
use serde::Serialize;

use crate::text::Localizer;

/// Known levels of a system (table `rating-systems.json`, embedded).
#[derive(Debug, Clone, Copy)]
pub struct SystemInfo {
    /// ID (`USK`).
    pub id: &'static str,
    /// Levels: (value, minimum age); `None` = rating pending.
    pub levels: &'static [(&'static str, Option<u8>)],
}

/// Tier 1 (MUST) and tier 2 of the systems (section A 6.3 of the decisions).
pub const SYSTEMS: &[SystemInfo] = &[
    SystemInfo {
        id: "USK",
        levels: &[
            ("0", Some(0)),
            ("6", Some(6)),
            ("12", Some(12)),
            ("16", Some(16)),
            ("18", Some(18)),
        ],
    },
    SystemInfo {
        id: "FSK",
        levels: &[
            ("0", Some(0)),
            ("6", Some(6)),
            ("12", Some(12)),
            ("16", Some(16)),
            ("18", Some(18)),
        ],
    },
    SystemInfo {
        id: "PEGI",
        levels: &[
            ("3", Some(3)),
            ("7", Some(7)),
            ("12", Some(12)),
            ("16", Some(16)),
            ("18", Some(18)),
        ],
    },
    SystemInfo {
        id: "ESRB",
        levels: &[
            ("E", Some(0)),
            ("E10+", Some(10)),
            ("T", Some(13)),
            ("M", Some(17)),
            ("AO", Some(18)),
            ("RP", None),
        ],
    },
    SystemInfo {
        id: "IARC",
        levels: &[
            ("3+", Some(3)),
            ("7+", Some(7)),
            ("12+", Some(12)),
            ("16+", Some(16)),
            ("18+", Some(18)),
        ],
    },
    SystemInfo {
        id: "ACB",
        levels: &[
            ("G", Some(0)),
            ("PG", Some(0)),
            ("M", Some(15)),
            ("MA 15+", Some(15)),
            ("R 18+", Some(18)),
        ],
    },
    SystemInfo {
        id: "CERO",
        levels: &[
            ("A", Some(0)),
            ("B", Some(12)),
            ("C", Some(15)),
            ("D", Some(17)),
            ("Z", Some(18)),
        ],
    },
    SystemInfo {
        id: "BBFC",
        levels: &[
            ("U", Some(0)),
            ("PG", Some(0)),
            ("12A", Some(12)),
            ("12", Some(12)),
            ("15", Some(15)),
            ("18", Some(18)),
            ("R18", Some(18)),
        ],
    },
    SystemInfo {
        id: "KIJKWIJZER",
        levels: &[
            ("AL", Some(0)),
            ("6", Some(6)),
            ("9", Some(9)),
            ("12", Some(12)),
            ("14", Some(14)),
            ("16", Some(16)),
            ("18", Some(18)),
        ],
    },
    SystemInfo {
        id: "RARS",
        levels: &[
            ("0+", Some(0)),
            ("6+", Some(6)),
            ("12+", Some(12)),
            ("16+", Some(16)),
            ("18+", Some(18)),
        ],
    },
    SystemInfo {
        id: "GSRR",
        levels: &[
            ("0+", Some(0)),
            ("6+", Some(6)),
            ("12+", Some(12)),
            ("15+", Some(15)),
            ("18+", Some(18)),
        ],
    },
    SystemInfo {
        id: "MPA",
        levels: &[
            ("G", Some(0)),
            ("PG", Some(0)),
            ("PG-13", Some(13)),
            ("R", Some(17)),
            ("NC-17", Some(18)),
        ],
    },
    SystemInfo {
        id: "CLASSIND",
        levels: &[
            ("L", Some(0)),
            ("10", Some(10)),
            ("12", Some(12)),
            ("14", Some(14)),
            ("16", Some(16)),
            ("18", Some(18)),
        ],
    },
    SystemInfo {
        id: "GRAC",
        levels: &[
            ("ALL", Some(0)),
            ("12", Some(12)),
            ("15", Some(15)),
            ("18", Some(18)),
        ],
    },
];

/// USK descriptors and usage risks as stable codes (usk.de), plus
/// PEGI content descriptors and the spec's interactive elements.
pub const DESCRIPTORS: &[(&str, &str)] = &[
    ("usk:pressure_to_act", "Pressure to act"),
    ("usk:purchase_incentives", "Increased purchase incentives"),
    ("usk:pressure_to_play", "Pressure to play"),
    ("usk:communication_risks", "Increased communication risks"),
    ("usk:contact_risks", "Contact risks"),
    ("usk:gambling_theme", "Gambling themes"),
    ("usk:implied_violence", "Implied violence"),
    ("usk:comic_violence", "Comic violence"),
    ("usk:fantasy_violence", "Fantasy violence"),
    ("usk:violence", "Violence"),
    ("usk:drastic_violence", "Drastic violence"),
    ("usk:sexualised_violence", "Sexualised violence"),
    ("usk:war_theme", "War themes"),
    ("usk:jump_scares", "Jump scares"),
    ("usk:dark_atmosphere", "Dark atmosphere"),
    ("usk:horror", "Horror"),
    ("usk:distressing_themes", "Distressing themes"),
    ("usk:sexual_innuendo", "Sexual innuendo"),
    ("usk:sexual_content", "Sexual content"),
    ("usk:swear_words", "Swear words"),
    ("usk:crude_language", "Crude language"),
    ("usk:tobacco", "Tobacco"),
    ("usk:drugs", "Drugs"),
    ("usk:alcohol", "Alcohol"),
    ("usk:problematic_advertising", "Problematic advertising"),
    ("usk:criminal_role_models", "Criminal role models"),
    ("usk:sexualised_role_models", "Sexualised role models"),
    ("usk:in_game_purchases", "In-game purchases"),
    ("usk:chats", "Chats"),
    (
        "usk:in_game_purchases_random",
        "In-game purchases (random items)",
    ),
    ("usk:location_sharing", "Location sharing"),
    ("pegi:violence", "Violence"),
    ("pegi:bad_language", "Bad language"),
    ("pegi:fear", "Fear"),
    ("pegi:gambling", "Gambling"),
    ("pegi:sex", "Sex"),
    ("pegi:drugs", "Drugs"),
    ("pegi:discrimination", "Discrimination"),
    ("pegi:in_game_purchases", "In-game purchases"),
    ("in_app_purchases", "In-app purchases"),
    ("random_items", "Random items"),
    ("chat", "Chat"),
    ("location_sharing", "Location sharing"),
];

/// German text of a code; unknown codes stay the server's free text.
pub fn descriptor_text(code: &str) -> String {
    DESCRIPTORS
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(code))
        .map(|(_, t)| (*t).to_owned())
        .unwrap_or_else(|| code.to_owned())
}

/// Known system?
pub fn system_info(system: &str) -> Option<&'static SystemInfo> {
    SYSTEMS.iter().find(|s| s.id.eq_ignore_ascii_case(system))
}

/// Fill of the neutral badge (graded only by fill).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fill {
    /// Under 12.
    Outline,
    /// 12 to 15.
    Half,
    /// Ab 16.
    Full,
}

/// Descriptor or usage risk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DescriptorView {
    /// Code (`usk:violence`) or free text.
    pub code: String,
    /// German text.
    pub text: String,
}

/// The server's image (`label.badge`), reference only: the core loads and verifies it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BadgeView {
    /// Hash of the PNG file.
    pub asset: String,
    /// Alt-Text.
    pub alt: String,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

/// Rating for display (server guide §4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RatingView {
    /// System (`USK`, …), in uppercase.
    pub system: String,
    /// Level (`value`), e.g. `16`, `E10+`.
    pub value: String,
    /// Minimum age for filters (the higher one if it differs from the table).
    pub min_age: Option<u8>,
    /// Art (`min_age`, `adult_only`, `exempt`, …).
    pub rating_type: String,
    /// Origin: `authority`, `iarc`, `self`, `store_survey`.
    pub source: String,
    /// Origin as text.
    pub source_text: String,
    /// Self-generated text from the fields ("USK ab 16").
    pub text: String,
    /// The server's text (`label.text`), if present.
    pub label: Option<String>,
    /// Fill.
    pub fill: Fill,
    /// Adults only.
    pub adult_only: bool,
    /// Descriptors.
    pub descriptors: Vec<DescriptorView>,
    /// Usage risks.
    pub interactive: Vec<DescriptorView>,
    /// Date of the rating.
    pub issued: Option<String>,
    /// `value` does not match the system's table (raw value shown).
    pub raw_value: bool,
    /// The server's image (product page only, only if allowed).
    pub badge: Option<BadgeView>,
    /// Key for the local label pack (`usk-16`).
    pub local_key: String,
}

fn source_text(m: Option<&RatingSourceMethod>) -> (&'static str, &'static str) {
    match m {
        Some(RatingSourceMethod::Authority) => ("authority", "Rated by an authority"),
        Some(RatingSourceMethod::Iarc) => ("iarc", "Via IARC"),
        Some(RatingSourceMethod::SelfRated) => ("self", "Self-rated"),
        Some(RatingSourceMethod::StoreSurvey) => ("store_survey", "Store questionnaire"),
        _ => ("unknown", "Source unknown"),
    }
}

/// Is this a label that appears as a badge? (`unrated`, `pending`,
/// `refused` are not.)
pub fn is_label(r: &AgeRating) -> bool {
    !matches!(
        r.rating_type,
        Some(AgeRatingType::Unrated | AgeRatingType::Pending | AgeRatingType::Refused)
    ) && r.rating_type.as_ref().is_none_or(|t| t.is_known())
}

/// Builds the view of a rating. `with_badge`: allow the server's image (only
/// on the product page and if policy/setting allow it).
pub fn rating_view(r: &AgeRating, l: &Localizer, with_badge: bool) -> RatingView {
    let system = r.system.to_ascii_uppercase();
    let ty = r.rating_type.clone().unwrap_or(AgeRatingType::MinAge);
    let mut value = r
        .value
        .clone()
        .or_else(|| {
            r.rating
                .as_ref()
                .map(|v| v.to_string().trim_matches('"').to_owned())
        })
        .or_else(|| r.min_age.map(|a| a.to_string()))
        .unwrap_or_default();
    if ty == AgeRatingType::Exempt && value.is_empty() {
        value = "0".into();
    }
    let table = system_info(&system).and_then(|s| {
        s.levels
            .iter()
            .find(|(v, _)| v.eq_ignore_ascii_case(&value))
            .map(|(_, a)| *a)
    });
    let raw_value = system_info(&system).is_some() && table.is_none();
    // Differing `min_age`: the higher age for filters.
    let min_age = match (r.min_age, table.flatten()) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    let adult_only = ty == AgeRatingType::AdultOnly || r.adult_only == Some(true);
    let min_age = if adult_only { Some(18) } else { min_age };
    let fill = match min_age.unwrap_or(0) {
        0..=11 => Fill::Outline,
        12..=15 => Fill::Half,
        _ => Fill::Full,
    };
    let (src, src_text) = source_text(r.source.as_ref().map(|s| &s.method));
    let numeric = value.chars().all(|c| c.is_ascii_digit()) && !value.is_empty();
    let text = if ty == AgeRatingType::Exempt {
        format!("{system}: no age restriction")
    } else if numeric && value == "0" {
        format!("{system} no age restriction")
    } else if numeric {
        format!("{system} {value}+")
    } else {
        format!("{system} {value}")
    };
    let codes = |v: &Option<Vec<String>>| -> Vec<DescriptorView> {
        v.iter()
            .flatten()
            .map(|c| DescriptorView {
                code: c.clone(),
                text: descriptor_text(c),
            })
            .collect()
    };
    let badge = (with_badge && badge_allowed(r))
        .then(|| r.label.as_ref().and_then(|lb| lb.badge.as_ref()))
        .flatten()
        .map(|b| BadgeView {
            asset: b.asset.to_string(),
            alt: l.text(&b.alt),
            width: b.width,
            height: b.height,
        });
    RatingView {
        local_key: format!(
            "{}-{}",
            system.to_ascii_lowercase(),
            value.to_ascii_lowercase().replace([' ', '+'], "")
        ),
        system,
        value,
        min_age,
        rating_type: ty.to_string(),
        source: src.into(),
        source_text: src_text.into(),
        text,
        label: l.opt(r.label.as_ref().map(|lb| &lb.text)),
        fill,
        adult_only,
        descriptors: codes(&r.descriptors),
        interactive: codes(&r.interactive_elements),
        issued: r.source.as_ref().and_then(|s| s.issued.clone()),
        raw_value,
        badge,
    }
}

/// Checks the image file of a `badge`: hash matches (caller), PNG, limits, and the
/// size matches the details. Returns a `data:` URL.
pub fn badge_data_url(bytes: &[u8], b: &BadgeView) -> Option<String> {
    let (w, h) = fsip_protocol::check_badge_png(bytes).ok()?;
    if (w, h) != (b.width, b.height) {
        return None;
    }
    Some(format!("data:image/png;base64,{}", crate::core::b64(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(v: serde_json::Value) -> AgeRating {
        serde_json::from_value(v).unwrap()
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend([8, 6, 0, 0, 0]);
        b
    }

    fn badge() -> serde_json::Value {
        serde_json::json!({"text": {"de": "USK ab 16 Jahren"},
            "badge": {"asset": format!("sha256:{}", "a".repeat(64)), "width": 256, "height": 256,
                      "alt": {"de": "Offizielles Alterskennzeichen: USK ab 16 Jahren"}}})
    }

    #[test]
    fn neutral_badge_and_texts() {
        let l = Localizer::new(&["de".into()]);
        let usk = r(
            serde_json::json!({"system": "USK", "regions": ["DE"], "type": "min_age",
            "value": "16", "min_age": 16, "descriptors": ["usk:violence", "x-new"],
            "interactive_elements": ["in_app_purchases"],
            "source": {"method": "authority", "certificate": "c-1"}, "label": badge()}),
        );
        let v = rating_view(&usk, &l, true);
        assert_eq!(v.text, "USK 16+");
        assert_eq!(v.fill, Fill::Full);
        assert_eq!(v.descriptors[0].text, "Violence");
        assert_eq!(v.descriptors[1].text, "x-new", "unknown as free text");
        assert_eq!(v.interactive[0].text, "In-app purchases");
        assert!(v.badge.is_some());
        assert_eq!(v.local_key, "usk-16");
        // Cards and lists never get the image.
        assert!(rating_view(&usk, &l, false).badge.is_none());
        let pegi =
            r(serde_json::json!({"system": "PEGI", "value": "7", "source": {"method": "iarc"}}));
        assert_eq!(rating_view(&pegi, &l, true).fill, Fill::Outline);
        let esrb = r(serde_json::json!({"system": "ESRB", "value": "RP", "type": "pending"}));
        assert!(!is_label(&esrb));
        let unk = r(serde_json::json!({"system": "x-land", "value": "A7", "min_age": 7}));
        let v = rating_view(&unk, &l, true);
        assert_eq!(v.text, "X-LAND A7");
        assert!(!v.raw_value);
        // Differing min_age → higher age.
        let odd = r(serde_json::json!({"system": "USK", "value": "12", "min_age": 14}));
        assert_eq!(rating_view(&odd, &l, true).min_age, Some(14));
        let raw = r(serde_json::json!({"system": "USK", "value": "15", "min_age": 15}));
        assert!(rating_view(&raw, &l, true).raw_value);
    }

    #[test]
    fn image_only_with_authority_and_alt_text() {
        let l = Localizer::new(&["de".into()]);
        let selbst = r(serde_json::json!({"system": "USK", "value": "16",
            "source": {"method": "self"}, "label": badge()}));
        assert!(rating_view(&selbst, &l, true).badge.is_none());
        let ohne_zert = r(serde_json::json!({"system": "USK", "value": "16",
            "source": {"method": "authority"}, "label": badge()}));
        assert!(rating_view(&ohne_zert, &l, true).badge.is_none());
        let mut lb = badge();
        lb["badge"]["alt"] = serde_json::json!({"de": " "});
        let ohne_alt = r(serde_json::json!({"system": "USK", "value": "16",
            "source": {"method": "iarc", "certificate": "c"}, "label": lb}));
        assert!(rating_view(&ohne_alt, &l, true).badge.is_none());
        // File: PNG with matching size; too large, not PNG, wrong dimensions → no.
        let b = BadgeView {
            asset: String::new(),
            alt: "a".into(),
            width: 256,
            height: 256,
        };
        assert!(badge_data_url(&png(256, 256), &b).is_some());
        assert!(
            badge_data_url(
                &png(600, 600),
                &BadgeView {
                    width: 600,
                    height: 600,
                    ..b.clone()
                }
            )
            .is_none()
        );
        assert!(badge_data_url(b"\xff\xd8\xff jpeg", &b).is_none());
        assert!(badge_data_url(&png(128, 128), &b).is_none());
        let mut big = png(256, 256);
        big.resize(300 * 1024, 0);
        assert!(badge_data_url(&big, &b).is_none());
    }
}
