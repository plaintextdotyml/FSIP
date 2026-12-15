//! Country profiles (appendix B4) and age rating selection (spec §10).

use fsip_protocol::item::select_age_rating;
use fsip_protocol::{AgeRating, AgeRatingType, Item, RatingSourceMethod};
use serde::Serialize;

use crate::text::Localizer;

/// EU member states (for the group `EU`).
pub const EU: &[&str] = &[
    "AT", "BE", "BG", "HR", "CY", "CZ", "DK", "EE", "FI", "FR", "DE", "GR", "HU", "IE", "IT", "LV",
    "LT", "LU", "MT", "NL", "PL", "PT", "RO", "SK", "SI", "ES", "SE",
];

/// Country profile details for display (appendix B4, change 2027-01-I). Display rules
/// always apply; blocks and required flows only with an activated profile
/// ([`crate::legal`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CountryProfile {
    /// Country code.
    pub country: String,
    /// Profile code (`DE`, `EU`), if there is one.
    pub code: Option<String>,
    /// Groups the country belongs to.
    pub groups: Vec<&'static str>,
    /// Systems with precedence (DE: USK, FSK).
    pub preferred_systems: Vec<String>,
    /// Treat `unrated` as this age (DE: 18).
    pub unrated_min_age: Option<u8>,
}

/// Profile for a country from the bundled, signed profiles; without a profile (or
/// if the profiles could not be verified) a neutral one.
pub fn profile_for(country: &str) -> CountryProfile {
    let c = country.to_ascii_uppercase();
    let groups = if EU.contains(&c.as_str()) {
        vec!["EU"]
    } else {
        vec![]
    };
    let p = fsip_profiles::bundled().ok().and_then(|s| s.resolve(&c));
    CountryProfile {
        code: p.as_ref().map(|p| p.code().to_owned()),
        preferred_systems: p
            .as_ref()
            .map(fsip_profiles::Profile::preferred_systems)
            .unwrap_or_default(),
        unrated_min_age: p.as_ref().and_then(fsip_profiles::Profile::unrated_min_age),
        country: c,
        groups,
    }
}

/// Result of the selection for display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgeDecision {
    /// Displayed text (always present, symbols only with a license).
    pub label: String,
    /// System (USK, PEGI …), if found.
    pub system: Option<String>,
    /// Age limit for filters.
    pub min_age: Option<u8>,
    /// Not rated.
    pub unrated: bool,
    /// Prohibited in the country – never offer.
    pub refused: bool,
    /// Self-rating (MUST be shown as such).
    pub self_rated: bool,
    /// Legally binding.
    pub legal: bool,
    /// Descriptors and features (e.g. in-game purchases).
    pub descriptors: Vec<String>,
    /// Label for the badge (`None`: no rating → no badge).
    pub rating: Option<crate::ratings::RatingView>,
    /// Notice if treated differently than shown (e.g. unrated in DE treated as 18).
    pub note: Option<String>,
    /// Verified server image (`data:` URL), product page only.
    pub badge_image: Option<String>,
}

fn regions_include(r: &AgeRating, codes: &[&str]) -> bool {
    r.regions.as_ref().is_some_and(|rs| {
        rs.iter()
            .any(|x| codes.iter().any(|c| c.eq_ignore_ascii_case(x)))
    })
}

/// Chooses the rating by country (spec §10) and country profile (appendix B4: DE first USK/FSK, then IARC, then `*`).
pub fn decide(item: &Item, profile: &CountryProfile, l: &Localizer) -> AgeDecision {
    decide_with(item, profile, l, false)
}

/// Like [`decide`]; `with_badge` allows the server's label image (only
/// on the product page, if policy and settings allow it).
pub fn decide_with(
    item: &Item,
    profile: &CountryProfile,
    l: &Localizer,
    with_badge: bool,
) -> AgeDecision {
    let all = item.all_age_ratings();
    let mut codes = vec![profile.country.as_str()];
    codes.extend(profile.groups.iter().copied());
    let preferred: Vec<&AgeRating> = all
        .iter()
        .copied()
        .filter(|r| {
            profile
                .preferred_systems
                .iter()
                .any(|s| s.eq_ignore_ascii_case(&r.system))
                && regions_include(r, &[profile.country.as_str()])
        })
        .collect();
    let iarc: Vec<&AgeRating> = all
        .iter()
        .copied()
        .filter(|r| {
            r.source.as_ref().map(|s| &s.method) == Some(&RatingSourceMethod::Iarc)
                && regions_include(r, &codes)
        })
        .collect();
    let chosen = if !profile.preferred_systems.is_empty() && !preferred.is_empty() {
        select_age_rating(&preferred, &profile.country, &profile.groups)
    } else if !profile.preferred_systems.is_empty() && !iarc.is_empty() {
        select_age_rating(&iarc, &profile.country, &profile.groups)
    } else {
        select_age_rating(&all, &profile.country, &profile.groups)
    };
    let adult = item.adult_only.unwrap_or(false);
    let Some(r) = chosen else {
        return AgeDecision {
            label: "not rated".into(),
            system: None,
            min_age: if adult {
                Some(18)
            } else {
                profile.unrated_min_age
            },
            unrated: true,
            refused: false,
            self_rated: false,
            legal: false,
            descriptors: vec![],
            rating: None,
            note: profile
                .unrated_min_age
                .map(|a| format!("No rating for this country. FSIP treats the content as {a}+.")),
            badge_image: None,
        };
    };
    let ty = r.rating_type.clone().unwrap_or(AgeRatingType::MinAge);
    let unrated = matches!(ty, AgeRatingType::Unrated | AgeRatingType::Pending) || !ty.is_known();
    let refused = ty == AgeRatingType::Refused;
    let self_rated = r.source.as_ref().map(|s| &s.method) == Some(&RatingSourceMethod::SelfRated);
    let mut label = l
        .opt(r.label.as_ref().map(|lb| &lb.text))
        .unwrap_or_else(|| {
            format!("{} {}", r.system, r.value.clone().unwrap_or_default())
                .trim()
                .to_owned()
        });
    if unrated {
        label = "not rated".into();
    }
    if self_rated {
        label.push_str(" (self-rated)");
    }
    let min_age = if unrated {
        profile.unrated_min_age
    } else if ty == AgeRatingType::AdultOnly || adult || r.adult_only == Some(true) {
        Some(18)
    } else {
        r.min_age
    };
    let mut descriptors = r.descriptors.clone().unwrap_or_default();
    descriptors.extend(r.interactive_elements.clone().unwrap_or_default());
    let rating = crate::ratings::is_label(r).then(|| crate::ratings::rating_view(r, l, with_badge));
    let min_age = match (&rating, min_age) {
        (Some(v), m) if !unrated => m.max(v.min_age),
        (_, m) => m,
    };
    AgeDecision {
        label,
        system: Some(r.system.clone()),
        min_age,
        unrated,
        refused,
        self_rated,
        legal: r.binding == Some(fsip_protocol::RatingBinding::Legal),
        descriptors,
        note: (unrated && profile.unrated_min_age.is_some()).then(|| {
            format!(
                "No rating for this country. FSIP treats the content as {}+.",
                profile.unrated_min_age.unwrap_or(18)
            )
        }),
        rating,
        badge_image: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(ratings: serde_json::Value) -> Item {
        serde_json::from_value(serde_json::json!({
            "id": "de.indie.game", "kind": "app", "name": "Game", "summary": "x",
            "icon": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
            "access": "free", "publisher": "P", "developer": "D", "description": [],
            "age_ratings": ratings
        }))
        .unwrap()
    }

    #[test]
    fn germany_prefers_usk_then_iarc_then_star() {
        let l = Localizer::new(&["de".into()]);
        let de = profile_for("DE");
        let spec = item(serde_json::json!([
          {"system": "USK", "regions": ["DE"], "type": "min_age", "value": "16", "min_age": 16, "binding": "legal",
           "source": {"method": "iarc"}, "label": {"text": {"de": "USK ab 16 Jahren"}, "icon": "client"}},
          {"system": "PEGI", "regions": ["EU", "GB"], "type": "min_age", "value": "12", "min_age": 12,
           "binding": "advisory", "source": {"method": "iarc"}, "label": {"text": {"en": "PEGI 12"}}}
        ]));
        let d = decide(&spec, &de, &l);
        assert_eq!(d.label, "USK ab 16 Jahren");
        assert_eq!(d.min_age, Some(16));
        // Without USK: IARC entry for the EU.
        let pegi = item(serde_json::json!([
          {"system": "PEGI", "regions": ["EU"], "type": "min_age", "value": "12", "min_age": 12, "source": {"method": "iarc"}},
          {"system": "x-self", "regions": ["*"], "type": "min_age", "min_age": 6, "source": {"method": "self"}}
        ]));
        assert_eq!(decide(&pegi, &de, &l).min_age, Some(12));
        // In the USA only `*` applies (self-rating, marked).
        let us = decide(&pegi, &profile_for("US"), &l);
        assert!(us.self_rated && us.label.contains("self-rated"));
        // Not rated → treated as 18 in DE.
        let none = decide(&item(serde_json::json!([])), &de, &l);
        assert!(none.unrated);
        assert_eq!(none.min_age, Some(18));
        // Prohibited.
        let refused =
            item(serde_json::json!([{"system": "USK", "regions": ["DE"], "type": "refused"}]));
        assert!(decide(&refused, &de, &l).refused);
    }

    #[test]
    fn self_rated_educational_content_is_not_18_in_de() {
        let l = Localizer::new(&["de".into()]);
        let demo = item(serde_json::json!([
          {"system": "x-selbst", "regions": ["*"], "type": "exempt", "min_age": 0,
           "binding": "advisory", "source": {"method": "self"},
           "label": {"text": {"de": "Info- und Lehrprogramm"}}}
        ]));
        let d = decide(&demo, &profile_for("DE"), &l);
        assert!(!d.unrated && d.self_rated && !d.legal);
        assert_eq!(d.min_age, Some(0));
        assert_eq!(d.label, "Info- und Lehrprogramm (self-rated)");
    }
}
