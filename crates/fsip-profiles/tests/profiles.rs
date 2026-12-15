//! Bundled country profiles: signature, hash, schema, inheritance, evaluation.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use fsip_profiles::*;

fn en() -> Vec<String> {
    vec!["en".into()]
}

#[test]
fn all_profiles_signed_and_schema_valid() {
    let set = bundled().unwrap();
    assert_eq!(set.codes().len(), 11);
    assert_eq!(set.index().bundle, "2027-01-draft.2");
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../schemas/country-profile.schema.json")).unwrap();
    let v = jsonschema::draft202012::new(&schema).unwrap();
    for (name, bytes) in FILES {
        let p: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        let errs: Vec<String> = v.iter_errors(&p).map(|e| e.to_string()).collect();
        assert!(errs.is_empty(), "{name}: {errs:?}");
        assert!(validate_profile(&p).is_empty(), "{name}");
        assert_eq!(p["not_legal_advice"], serde_json::json!(true));
    }
}

#[test]
fn changed_file_or_foreign_key_is_rejected() {
    let files = |name: &str| {
        FILES.iter().find(|(n, _)| *n == name).map(|(n, b)| {
            let mut v = b.to_vec();
            if *n == "DE.json" {
                // Change one byte in the text.
                let i = v.iter().position(|c| *c == b'Z').unwrap();
                v[i] = b'Y';
            }
            v
        })
    };
    let e = ProfileSet::load(INDEX, &files, &PUBLISHER_KEYS).unwrap_err();
    assert!(
        matches!(e, ProfileError::File(ref c, _) if c == "DE"),
        "{e}"
    );
    let other = "0".repeat(64);
    let ok = |name: &str| {
        FILES
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, b)| b.to_vec())
    };
    let e = ProfileSet::load(INDEX, &ok, &[other.as_str()]).unwrap_err();
    assert!(matches!(e, ProfileError::Signature(_)), "{e}");
}

#[test]
fn germany_inherits_from_eu_and_names_german_required_texts() {
    let set = bundled().unwrap();
    let de = set.resolve("DE").unwrap();
    assert_eq!(de.code(), "DE");
    // UI in English, statutory text still German (only German in the profile).
    assert_eq!(
        de.confirm_label("order_with_obligation_to_pay", &en())
            .unwrap()
            .text,
        "Zahlungspflichtig bestellen"
    );
    let w = de.withdrawal(&en());
    assert_eq!(w.right, "true");
    let f = w.function.unwrap();
    assert_eq!(f.label.unwrap().text, "Vertrag widerrufen");
    assert_eq!(f.confirm_label.unwrap().text, "Widerruf bestätigen");
    assert!(f.two_step);
    let c = de.cancel_function(&en()).unwrap();
    assert_eq!(c.level, "must");
    assert_eq!(c.label.unwrap().text, "Verträge hier kündigen");
    assert_eq!(c.confirm_label.unwrap().text, "jetzt kündigen");
    assert_eq!(de.consumer_price(), "gross");
    assert_eq!(de.tax_included_note(&en()).unwrap().text, "inkl. MwSt.");
    assert_eq!(de.preferred_systems(), ["USK", "FSK"]);
    assert_eq!(de.unrated_min_age(), Some(18));
    let ids: Vec<String> = de.rules().into_iter().map(|r| r.id).collect();
    assert!(ids.iter().any(|i| i == "de.imprint") && ids.iter().any(|i| i.starts_with("eu.")));
    // Member state without its own profile: EU.
    let at = set.resolve("AT").unwrap();
    assert_eq!(at.code(), "EU");
    assert!(set.resolve("CH").is_none());
}

#[test]
fn usa_net_california_license_notice_russia_high_risk() {
    let set = bundled().unwrap();
    let us = set.resolve("US").unwrap();
    assert!(us.net_prices());
    assert!(us.subdivision_required());
    assert!(us.client_collects().contains(&"region".to_owned()));
    let lic = us.license_disclosure(&en()).unwrap();
    assert_eq!(lic.regions, ["US-CA"]);
    assert_eq!(lic.consent_type, "license_not_ownership");
    assert!(lic.text.unwrap().text.contains("license"));
    let ca = set.resolve("CA-QC").unwrap();
    assert_eq!(ca.code(), "CA");
    let jp = set.resolve("JP").unwrap();
    assert_eq!(
        jp.confirm_label("order_with_obligation_to_pay", &en())
            .unwrap()
            .lang,
        "ja"
    );
    assert!(
        jp.rules()
            .iter()
            .any(|r| r.fields.contains(&"legal.commerce_disclosure_url".into()))
    );
    let ru = set.resolve("RU").unwrap();
    assert_eq!(ru.risk_level(), "high");
    let h = ru.high_risk(&en()).unwrap();
    assert!(h.default_excluded && h.requires_acknowledgement);
    assert!(h.notice.unwrap().text.contains("sanctions"));
    // Outdated after review_by.
    assert!(!us.is_stale("2027-01-01"));
    assert!(us.is_stale("2027-07-01"));
}

#[test]
fn resigning_yields_loadable_bundle() {
    let tmp = std::env::temp_dir().join(format!("fsip-profiles-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    for (n, b) in FILES {
        std::fs::write(tmp.join(n), b).unwrap();
    }
    let key = fsip_trust::KeyPair::generate();
    let env = sign_dir(&tmp, &key, "test", "2026-12-14", "Test").unwrap();
    let pubhex = hex::encode(key.public_key().to_bytes());
    let read = |n: &str| std::fs::read(tmp.join(n)).ok();
    let set = ProfileSet::load(&env, &read, &[pubhex.as_str()]).unwrap();
    assert_eq!(set.codes().len(), 11);
    std::fs::remove_dir_all(&tmp).unwrap();
}

/// Operator hints (appendix B4, change 2027-01-J): every rule of every profile has a
/// hint following the pattern; official sources only from hosts in the signed index.
#[test]
fn every_rule_has_a_note_with_source() {
    let set = bundled().unwrap();
    let hosts = set.index().official_hosts.clone();
    assert!(hosts.iter().any(|h| h == "eur-lex.europa.eu"));
    let mut warnings = Vec::new();
    let mut rules = 0;
    for code in set.codes() {
        let p = set.resolve(&code).unwrap();
        let (err, warn) = p.hint_findings(&hosts);
        assert!(err.is_empty(), "{code}: {err:?}");
        warnings.extend(warn);
        rules += p.rules().len();
    }
    assert!(
        rules >= 72,
        "62 rules plus ten new ones, more with inheritance: {rules}"
    );
    // Only the four Russian rules without an established official reference.
    warnings.sort();
    warnings.dedup();
    assert_eq!(warnings.len(), 4, "{warnings:?}");
    assert!(
        warnings
            .iter()
            .all(|w| w.starts_with("ru.") && w.contains("source pending"))
    );
    // Display without an official source: only as "check whether".
    let ru = set.resolve("RU").unwrap();
    let r = ru.rules().into_iter().find(|r| r.id == "ru.age").unwrap();
    let h = r.hint.unwrap();
    assert!(h.source_pending);
    assert!(h.shown(false).contains("check whether you need"));
    // New sources are official.
    let de = set.resolve("DE").unwrap();
    let w = de
        .rules()
        .into_iter()
        .find(|r| r.id == "de.withdraw.button")
        .unwrap();
    let first = de.source_info(&w.hint.unwrap().learn_more[0]).unwrap();
    assert!(first.official && first.url.contains("gesetze-im-internet.de/bgb/__356a"));
    assert!(de.rules().iter().any(|r| r.id == "de.news.editorial"));
    let gb = set.resolve("GB").unwrap();
    assert!(gb.rules().iter().any(|r| r.id == "gb.feedback.osa"));
}

#[test]
fn sentence_pattern_and_wrong_official_source() {
    assert!(
        hint_sentence_problems(
            "If you sell in the EU, you need an imprint.",
            "must",
            "sure"
        )
        .is_empty()
    );
    let bad = hint_sentence_problems(
        "If you sell in the EU, you must comply with the law.",
        "must",
        "sure",
    );
    assert!(bad.iter().any(|p| p.contains("must")), "{bad:?}");
    assert!(!hint_sentence_problems("You need an imprint.", "must", "sure").is_empty());
    assert!(!hint_sentence_problems("If you sell, you need X!", "must", "sure").is_empty());
    assert!(!hint_sentence_problems("If you sell, you need X. Also Y.", "must", "sure").is_empty());
    // `unclear` only as "check whether".
    assert!(!hint_sentence_problems("If you sell, you need X.", "must", "unclear").is_empty());
    assert!(
        hint_sentence_problems(
            "If you sell, check whether X applies to you.",
            "must",
            "unclear"
        )
        .is_empty()
    );
    // A host marked official outside the list is an error.
    let p = Profile::from_value(serde_json::json!({
        "rules": [{"id": "xx.a", "level": "must", "confidence": "sure", "text": {"en": "x"},
                   "hint": {"en": "If you sell, you need X.", "learn_more": ["s"]}, "sources": ["s"]}],
        "sources": [{"id": "s", "title": "Blog", "url": "https://blog.example/law", "official": true, "checked": true}]
    }));
    let (err, _) = p.hint_findings(&["eur-lex.europa.eu".to_owned()]);
    assert!(
        err.iter().any(|e| e.contains("not in official_hosts")),
        "{err:?}"
    );
    // Only a secondary source with `must`: warning, shown as "check whether".
    let p = Profile::from_value(serde_json::json!({
        "rules": [{"id": "xx.b", "level": "must", "confidence": "sure", "text": {"en": "x"},
                   "hint": {"en": "If you sell, you need X.", "learn_more": ["s"]}, "sources": ["s"]}],
        "sources": [{"id": "s", "title": "Blog", "url": "https://blog.example/law", "official": false, "checked": true}]
    }));
    let (err, warn) = p.hint_findings(&[]);
    assert!(err.is_empty() && warn.len() == 1);
}
