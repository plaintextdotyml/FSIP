//! Structural check of a profile (`country@1`) against `schemas/country-profile.schema.json`.
//! Checks the required fields and enumerations that client and Studio evaluate; the full
//! schema check runs in the tests with a JSON Schema validator.

use serde_json::Value;

const STATUS: [&str; 4] = ["draft", "reviewed", "published", "withdrawn"];
const RISK: [&str; 3] = ["normal", "elevated", "high"];
const LEVEL: [&str; 3] = ["must", "should", "may"];
const CONFIDENCE: [&str; 3] = ["sure", "likely", "unclear"];
const ACTIONS: [&str; 6] = [
    "none",
    "show",
    "warn",
    "filter",
    "block_feature",
    "block_purchase",
];
const AREAS: [&str; 19] = [
    "operator_identity",
    "price",
    "order",
    "withdrawal",
    "subscription",
    "tax",
    "age_rating",
    "age_assurance",
    "privacy",
    "accessibility",
    "reports",
    "marketplace",
    "language",
    "dispute",
    "export_control",
    "sanctions",
    "product_security",
    "product_info",
    "install",
];

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// `^([A-Z]{2}|EU)(-[A-Z0-9]{1,3})?$`
pub fn is_profile_code(s: &str) -> bool {
    let (head, sub) = s.split_once('-').map_or((s, None), |(h, t)| (h, Some(t)));
    head.len() == 2
        && head.bytes().all(|b| b.is_ascii_uppercase())
        && sub.is_none_or(|t| {
            (1..=3).contains(&t.len())
                && t.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        })
}

fn is_text_map(v: Option<&Value>) -> bool {
    v.and_then(Value::as_object)
        .is_some_and(|m| m.values().all(Value::is_string))
}

/// Findings of the structural check (empty = fine).
pub fn validate_profile(v: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let Some(o) = v.as_object() else {
        return vec!["profile is not an object".into()];
    };
    for k in [
        "fsip_profile",
        "code",
        "name",
        "version",
        "as_of",
        "review_by",
        "status",
        "not_legal_advice",
        "risk_level",
        "rules",
        "sources",
    ] {
        if !o.contains_key(k) {
            out.push(format!("{k} missing"));
        }
    }
    let s = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("");
    if o.contains_key("fsip_profile") && s("fsip_profile") != "country@1" {
        out.push("fsip_profile must be country@1".into());
    }
    if o.contains_key("code") && !is_profile_code(s("code")) {
        out.push(format!("code {} invalid", s("code")));
    }
    if o.contains_key("name") && !is_text_map(o.get("name")) {
        out.push("name must be text per language".into());
    }
    for k in ["as_of", "review_by"] {
        if o.contains_key(k) && !is_date(s(k)) {
            out.push(format!("{k} must be YYYY-MM-DD"));
        }
    }
    if is_date(s("as_of")) && is_date(s("review_by")) && s("review_by") < s("as_of") {
        out.push("review_by before as_of".into());
    }
    if o.contains_key("status") && !STATUS.contains(&s("status")) {
        out.push("status invalid".into());
    }
    if o.contains_key("not_legal_advice") && o.get("not_legal_advice") != Some(&Value::Bool(true)) {
        out.push("not_legal_advice must be true".into());
    }
    if o.contains_key("risk_level") && !RISK.contains(&s("risk_level")) {
        out.push("risk_level invalid".into());
    }
    if s("risk_level") == "high" && !o.contains_key("high_risk") {
        out.push("risk_level high needs high_risk".into());
    }
    if let Some(inh) = o.get("inherits") {
        if !inh
            .as_array()
            .is_some_and(|a| a.iter().all(|x| x.as_str().is_some_and(is_profile_code)))
        {
            out.push("inherits must list profile codes".into());
        }
    }
    let mut ids = std::collections::BTreeSet::new();
    match o.get("rules").map(Value::as_array) {
        Some(Some(rules)) => {
            for (i, r) in rules.iter().enumerate() {
                let rs = |k: &str| r.get(k).and_then(Value::as_str);
                for k in [
                    "id",
                    "area",
                    "level",
                    "actor",
                    "basis",
                    "confidence",
                    "client_action",
                ] {
                    if rs(k).is_none() {
                        out.push(format!("rules[{i}].{k} missing"));
                    }
                }
                if !is_text_map(r.get("text")) {
                    out.push(format!("rules[{i}].text must be text per language"));
                }
                if !r.get("sources").is_some_and(Value::is_array) {
                    out.push(format!("rules[{i}].sources missing"));
                }
                let check = |k: &str, allowed: &[&str], out: &mut Vec<String>| {
                    if let Some(x) = rs(k) {
                        if !allowed.contains(&x) {
                            out.push(format!("rules[{i}].{k} {x} invalid"));
                        }
                    }
                };
                check("area", &AREAS, &mut out);
                check("level", &LEVEL, &mut out);
                check("confidence", &CONFIDENCE, &mut out);
                check("client_action", &ACTIONS, &mut out);
                if let Some(h) = r.get("hint") {
                    let lm = h.get("learn_more").and_then(Value::as_array);
                    if h.get("en").and_then(Value::as_str).is_none()
                        || !lm.is_some_and(|a| {
                            (1..=3).contains(&a.len()) && a.iter().all(Value::is_string)
                        })
                    {
                        out.push(format!("rules[{i}].hint needs en and 1 to 3 learn_more"));
                    }
                }
                if let Some(id) = rs("id") {
                    if !ids.insert(id.to_owned()) {
                        out.push(format!("rules: duplicate id {id}"));
                    }
                }
            }
        }
        Some(None) => out.push("rules must be a list".into()),
        None => {}
    }
    if let Some(c) = o.get("checklist") {
        for (i, q) in c.as_array().into_iter().flatten().enumerate() {
            if q.get("id").and_then(Value::as_str).is_none() || !is_text_map(q.get("ask")) {
                out.push(format!("checklist[{i}] needs id and ask"));
            }
        }
    }
    for (i, src) in o
        .get("sources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let ok = ["id", "title", "url"]
            .iter()
            .all(|k| src.get(*k).and_then(Value::as_str).is_some())
            && src.get("checked").is_some_and(Value::is_boolean);
        if !ok {
            out.push(format!("sources[{i}] needs id, title, url, checked"));
        }
    }
    out
}

/// Host of an `https` URL.
pub(crate) fn url_host(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    (!host.is_empty()).then_some(host)
}

/// Findings on a hint sentence (appendix B4): starts with "If you ", one sentence with a period,
/// at most 220 characters, no "must", "legal", "compliant", no exclamation mark;
/// the keyword matches the level ("you need", "you should", "check whether").
pub fn hint_sentence_problems(en: &str, level: &str, confidence: &str) -> Vec<String> {
    let mut out = Vec::new();
    if !en.starts_with("If you ") {
        out.push("hint must start with \"If you \"".into());
    }
    if en.chars().count() > 220 {
        out.push("hint longer than 220".into());
    }
    if !en.ends_with('.') || en.contains('!') || en.trim_end_matches('.').contains(". ") {
        out.push("hint must be one sentence ending with a full stop".into());
    }
    let lower = en.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    for bad in [
        "must",
        "legal",
        "legally",
        "compliant",
        "compliance",
        "guarantee",
    ] {
        if words.contains(&bad) {
            out.push(format!("hint uses \"{bad}\""));
        }
    }
    let check = lower.contains("check whether");
    let ok = match (level, confidence) {
        (_, "unclear") | ("may", _) => check,
        ("must", _) => lower.contains("you need") || check,
        ("should", _) => lower.contains("you should") || check,
        _ => false,
    };
    if !ok {
        out.push(format!("hint wording does not fit {level}/{confidence}"));
    }
    out
}
