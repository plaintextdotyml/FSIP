//! Markets (spec §6/§8, change 2027-01-F): in which countries an item or offer
//! is visible and available. Countries per ISO 3166-1 alpha-2 (uppercase),
//! groups `EU` (EU member states) and `*` (everywhere). No IP geolocation: the
//! country comes from the user's settings or from the order.
//!
//! *(Change 2027-01-I)* In addition there are market rules (`markets.rules` in the server manifest):
//! a store can restrict per country **what** is offered there (free items only,
//! only certain kinds, only demos, display only without selling, individual items included or
//! excluded), and block lists (`markets_exclude`). High-risk and embargoed countries
//! ([`HIGH_RISK`]) are excluded at the server as long as the operator does not
//! explicitly unlock them (`markets.unlocked`).

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

/// Member states of the European Union (as of 2026).
pub const EU: [&str; 27] = [
    "AT", "BE", "BG", "CY", "CZ", "DE", "DK", "EE", "ES", "FI", "FR", "GR", "HR", "HU", "IE", "IT",
    "LT", "LU", "LV", "MT", "NL", "PL", "PT", "RO", "SE", "SI", "SK",
];

/// Is `code` a valid entry (`*`, `EU` or two uppercase letters)?
pub fn is_valid_entry(code: &str) -> bool {
    code == "*" || code == "EU" || is_country(code)
}

/// Two uppercase letters A–Z.
pub fn is_country(code: &str) -> bool {
    code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())
}

/// Normalizes an input like `de, at,eu` to `["DE", "AT", "EU"]`; `None` for
/// invalid entries. Duplicates are dropped, the order stays.
pub fn parse_list(input: &str) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for part in input.split([',', ' ', ';']).filter(|s| !s.is_empty()) {
        let up = part.trim().to_ascii_uppercase();
        if !is_valid_entry(&up) {
            return None;
        }
        if !out.contains(&up) {
            out.push(up);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Is `country` covered by `markets`? A missing list means everywhere. An
/// unknown country (`None`) counts as covered: the client only hides what
/// it can assign with certainty.
pub fn includes(markets: Option<&[String]>, country: Option<&str>) -> bool {
    let (Some(list), Some(c)) = (markets, country) else {
        return true;
    };
    let c = c.to_ascii_uppercase();
    list.iter().any(|m| {
        let m = m.as_str();
        m == "*" || m.eq_ignore_ascii_case(&c) || (m == "EU" && EU.contains(&c.as_str()))
    })
}

/// Country from a BCP 47 tag (`de-AT` → `AT`, `en-US` → `US`, `de` → `None`).
pub fn country_of_locale(tag: &str) -> Option<String> {
    tag.split(['-', '_'])
        .skip(1)
        .find(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic()))
        .map(str::to_ascii_uppercase)
}

/// High-risk and embargoed countries: excluded without the operator's explicit
/// unlock (country profile RU with `risk_level: "high"`, plus the common
/// embargoed countries). No assessment of whether a delivery is allowed.
pub const HIGH_RISK: [&str; 6] = ["RU", "BY", "CU", "IR", "KP", "SY"];

/// Is `country` one of the high-risk or embargoed countries?
pub fn is_high_risk(country: &str) -> bool {
    HIGH_RISK.iter().any(|c| c.eq_ignore_ascii_case(country))
}

/// Is `country` on a block list (`markets_exclude`; groups as in [`includes`])?
/// An empty or missing list blocks nothing.
pub fn excluded(exclude: Option<&[String]>, country: Option<&str>) -> bool {
    match (exclude, country) {
        (Some(list), Some(c)) if !list.is_empty() => includes(Some(list), Some(c)),
        _ => false,
    }
}

/// Known editions of an item (`edition`).
pub const EDITIONS: [&str; 2] = ["full", "demo"];

/// `markets` block in the server manifest *(change 2027-01-I)*.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MarketsBlock {
    /// Restrictions per country or group.
    pub rules: Option<Vec<MarketRule>>,
    /// Explicitly unlocked high-risk countries (only after confirmation in Studio
    /// or `fsip markets enable --acknowledge`).
    pub unlocked: Option<Vec<String>>,
}

/// A market rule: in `regions` only what `allow` satisfies.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MarketRule {
    /// Countries and groups (`EU`, `*`) the rule applies to.
    pub regions: Vec<String>,
    /// What may be offered; if missing, every kind is allowed.
    pub allow: Option<MarketAllow>,
    /// `false`: display only, do not sell (free items stay available).
    pub sell: Option<bool>,
    /// These items are always allowed (take precedence over `allow`).
    pub include_items: Option<Vec<String>>,
    /// These items are never available.
    pub exclude_items: Option<Vec<String>>,
}

/// Allowed offers of a market rule; all set conditions must hold.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MarketAllow {
    /// `free` (free items only) or `any`.
    pub price: Option<String>,
    /// Item kinds (`kind`); the value `demo` additionally stands for demos of any kind.
    pub kinds: Option<Vec<String>>,
    /// Editions (`full`, `demo`).
    pub editions: Option<Vec<String>>,
}

/// What the rules need to know about an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemFacts<'a> {
    /// ID.
    pub id: &'a str,
    /// Kind (`app`, `document` …); `None` = unknown (a kind rule then blocks).
    pub kind: Option<&'a str>,
    /// Edition (`demo`); `None` = full version.
    pub edition: Option<&'a str>,
    /// Free (access `free` or price 0).
    pub free: bool,
}

/// Result of the market rules for an item in a country.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketVerdict {
    /// Visible and available.
    Available,
    /// Visible but not for sale ("Show but don't sell").
    NoSale,
    /// Not available in the country.
    NotAvailable,
}

fn region_rank(r: &str, country: &str) -> Option<u8> {
    if r.eq_ignore_ascii_case(country) {
        Some(0)
    } else if r == "EU" && EU.contains(&country) {
        Some(1)
    } else if r == "*" {
        Some(2)
    } else {
        None
    }
}

/// The rule for a country: exact country before group before `*`; on a tie, the first.
pub fn rule_for<'a>(rules: &'a [MarketRule], country: &str) -> Option<&'a MarketRule> {
    let c = country.to_ascii_uppercase();
    rules
        .iter()
        .filter_map(|r| {
            r.regions
                .iter()
                .filter_map(|x| region_rank(x, &c))
                .min()
                .map(|rank| (rank, r))
        })
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, r)| r)
}

/// Applies a rule to an item.
pub fn apply_rule(rule: &MarketRule, f: &ItemFacts<'_>) -> MarketVerdict {
    let listed = |l: &Option<Vec<String>>| l.as_ref().is_some_and(|v| v.iter().any(|x| x == f.id));
    if listed(&rule.exclude_items) {
        return MarketVerdict::NotAvailable;
    }
    let allowed = listed(&rule.include_items)
        || rule.allow.as_ref().is_none_or(|a| {
            let price_ok = a.price.as_deref() != Some("free") || f.free;
            let edition = f.edition.unwrap_or("full");
            let kind_ok = a.kinds.as_ref().is_none_or(|ks| {
                ks.iter()
                    .any(|k| f.kind.is_some_and(|x| x == k) || (k == "demo" && edition == "demo"))
            });
            let edition_ok = a
                .editions
                .as_ref()
                .is_none_or(|es| es.iter().any(|e| e == edition));
            price_ok && kind_ok && edition_ok
        });
    if !allowed {
        MarketVerdict::NotAvailable
    } else if rule.sell == Some(false) && !f.free {
        MarketVerdict::NoSale
    } else {
        MarketVerdict::Available
    }
}

/// Overall verdict for an item: block list, then market rule. Unknown country →
/// available (the client only hides what it can assign with certainty).
pub fn evaluate(
    block: Option<&MarketsBlock>,
    exclude: Option<&[String]>,
    country: Option<&str>,
    f: &ItemFacts<'_>,
) -> MarketVerdict {
    let Some(c) = country else {
        return MarketVerdict::Available;
    };
    if excluded(exclude, Some(c)) {
        return MarketVerdict::NotAvailable;
    }
    block
        .and_then(|b| b.rules.as_deref())
        .and_then(|rs| rule_for(rs, c))
        .map_or(MarketVerdict::Available, |r| apply_rule(r, f))
}

/// Additionally at the server: high-risk countries are blocked as long as they are not
/// in `markets.unlocked` (change 2027-01-I, 4.7 item 3).
pub fn blocked_by_default(block: Option<&MarketsBlock>, country: &str) -> bool {
    is_high_risk(country)
        && !block
            .and_then(|b| b.unlocked.as_ref())
            .is_some_and(|u| u.iter().any(|x| x.eq_ignore_ascii_case(country)))
}

/// Checks the form of market rules (Studio, CLI, server). Returns readable findings.
pub fn validate_rules(block: &MarketsBlock) -> Vec<String> {
    const KINDS: [&str; 10] = [
        "app",
        "package",
        "document",
        "collection",
        "feed",
        "media",
        "course",
        "link",
        "server-directory",
        "demo",
    ];
    let mut out = Vec::new();
    for (i, r) in block.rules.iter().flatten().enumerate() {
        if r.regions.is_empty() {
            out.push(format!("rules[{i}]: regions empty"));
        }
        for x in &r.regions {
            if !is_valid_entry(x) {
                out.push(format!("rules[{i}]: unknown region {x}"));
            }
        }
        if let Some(a) = &r.allow {
            if let Some(p) = &a.price {
                if p != "free" && p != "any" {
                    out.push(format!("rules[{i}]: price must be free or any"));
                }
            }
            for k in a.kinds.iter().flatten() {
                if !KINDS.contains(&k.as_str()) && !k.starts_with("x-") {
                    out.push(format!("rules[{i}]: unknown kind {k}"));
                }
            }
            for e in a.editions.iter().flatten() {
                if !EDITIONS.contains(&e.as_str()) {
                    out.push(format!("rules[{i}]: unknown edition {e}"));
                }
            }
        }
    }
    for c in block.unlocked.iter().flatten() {
        if !is_country(c) {
            out.push(format!("unlocked: {c} is not a country code"));
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_and_groups() {
        let m = parse_list("de, at,eu").unwrap();
        assert_eq!(m, ["DE", "AT", "EU"]);
        assert!(parse_list("DEU").is_none());
        assert!(parse_list("").is_none());
        assert!(includes(Some(&m), Some("FR")));
        assert!(includes(Some(&m), Some("de")));
        assert!(!includes(Some(&m), Some("CH")));
        assert!(includes(None, Some("CH")));
        assert!(includes(Some(&m), None));
        assert!(includes(Some(&["*".to_owned()]), Some("US")));
        assert_eq!(country_of_locale("de-AT").as_deref(), Some("AT"));
        assert_eq!(country_of_locale("zh-Hant-TW").as_deref(), Some("TW"));
        assert_eq!(country_of_locale("de"), None);
    }

    fn facts<'a>(
        id: &'a str,
        kind: &'a str,
        edition: Option<&'a str>,
        free: bool,
    ) -> ItemFacts<'a> {
        ItemFacts {
            id,
            kind: Some(kind),
            edition,
            free,
        }
    }

    #[test]
    fn market_rules() {
        let block: MarketsBlock = serde_json::from_value(serde_json::json!({
            "rules": [
                {"regions": ["JP"], "allow": {"price": "free", "kinds": ["document", "demo"]}},
                {"regions": ["EU"], "sell": false, "exclude_items": ["de.x.secret"]},
                {"regions": ["US"], "allow": {"editions": ["demo"]}, "include_items": ["de.x.full"]}
            ]
        }))
        .unwrap();
        assert!(validate_rules(&block).is_empty());
        let jp = Some("JP");
        // Japan: free items only and only documents or demos.
        assert_eq!(
            evaluate(Some(&block), None, jp, &facts("a", "document", None, true)),
            MarketVerdict::Available
        );
        assert_eq!(
            evaluate(Some(&block), None, jp, &facts("a", "document", None, false)),
            MarketVerdict::NotAvailable
        );
        assert_eq!(
            evaluate(
                Some(&block),
                None,
                jp,
                &facts("a", "app", Some("demo"), true)
            ),
            MarketVerdict::Available
        );
        assert_eq!(
            evaluate(Some(&block), None, jp, &facts("a", "app", None, true)),
            MarketVerdict::NotAvailable
        );
        // EU: display, do not sell; free items stay; excluded items are missing.
        assert_eq!(
            evaluate(
                Some(&block),
                None,
                Some("FR"),
                &facts("a", "app", None, false)
            ),
            MarketVerdict::NoSale
        );
        assert_eq!(
            evaluate(
                Some(&block),
                None,
                Some("FR"),
                &facts("a", "app", None, true)
            ),
            MarketVerdict::Available
        );
        assert_eq!(
            evaluate(
                Some(&block),
                None,
                Some("DE"),
                &facts("de.x.secret", "app", None, true)
            ),
            MarketVerdict::NotAvailable
        );
        // USA: demos only, but one item explicitly included.
        assert_eq!(
            evaluate(
                Some(&block),
                None,
                Some("US"),
                &facts("de.x.full", "app", None, false)
            ),
            MarketVerdict::Available
        );
        assert_eq!(
            evaluate(
                Some(&block),
                None,
                Some("US"),
                &facts("de.x.other", "app", None, false)
            ),
            MarketVerdict::NotAvailable
        );
        // Without a rule and without a country: available; the block list takes precedence.
        assert_eq!(
            evaluate(
                Some(&block),
                None,
                Some("CH"),
                &facts("a", "app", None, false)
            ),
            MarketVerdict::Available
        );
        assert_eq!(
            evaluate(Some(&block), None, None, &facts("a", "app", None, false)),
            MarketVerdict::Available
        );
        let ex = vec!["CH".to_owned()];
        assert_eq!(
            evaluate(
                Some(&block),
                Some(&ex),
                Some("CH"),
                &facts("a", "app", None, true)
            ),
            MarketVerdict::NotAvailable
        );
        // An exact country beats a group.
        let two: MarketsBlock = serde_json::from_value(serde_json::json!({"rules": [
            {"regions": ["*"], "sell": false}, {"regions": ["DE"]}]}))
        .unwrap();
        assert_eq!(
            evaluate(
                Some(&two),
                None,
                Some("DE"),
                &facts("a", "app", None, false)
            ),
            MarketVerdict::Available
        );
        assert_eq!(
            evaluate(
                Some(&two),
                None,
                Some("AT"),
                &facts("a", "app", None, false)
            ),
            MarketVerdict::NoSale
        );
    }

    #[test]
    fn high_risk_only_with_unlock() {
        assert!(blocked_by_default(None, "RU"));
        assert!(blocked_by_default(None, "ru"));
        assert!(!blocked_by_default(None, "DE"));
        let b = MarketsBlock {
            rules: None,
            unlocked: Some(vec!["RU".into()]),
        };
        assert!(!blocked_by_default(Some(&b), "RU"));
        assert!(blocked_by_default(Some(&b), "BY"));
        let bad: MarketsBlock = serde_json::from_value(serde_json::json!({"rules": [
            {"regions": ["XYZ"], "allow": {"price": "cheap", "kinds": ["game"], "editions": ["beta"]}}],
            "unlocked": ["Russia"]})).unwrap();
        assert_eq!(validate_rules(&bad).len(), 5);
    }
}
