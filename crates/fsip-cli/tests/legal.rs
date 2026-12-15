//! `fsip profile`, `fsip legal check`, `fsip markets` (change 2027-01-I).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use fsip_cli::commands::legal as lg;
use fsip_protocol::Legal;
use fsip_protocol::markets::MarketsBlock;

#[test]
fn check_profiles_check_legal_unlock_markets() {
    let tmp = tempfile::tempdir().unwrap();
    let p = common::new_store(tmp.path(), common::ORIGIN, vec![]);
    assert!(lg::profile_list().unwrap().contains("DE "));
    assert!(
        lg::profile_verify(None, &[])
            .unwrap()
            .starts_with("11 profiles")
    );
    assert!(lg::profile_show("AT").unwrap().contains("\"code\": \"EU\""));
    assert!(lg::profile_show("CH").is_err());
    // Folder signed with a foreign key: valid only with that key.
    let dir = tmp.path().join("profiles");
    std::fs::create_dir_all(&dir).unwrap();
    for (n, b) in fsip_profiles::FILES {
        std::fs::write(dir.join(n), b).unwrap();
    }
    let key = fsip_trust::KeyPair::generate();
    std::fs::write(tmp.path().join("k"), hex::encode(*key.secret_bytes())).unwrap();
    lg::profile_sign(&dir, &tmp.path().join("k"), "test", "Test").unwrap();
    assert!(lg::profile_verify(Some(&dir), &[]).is_err());
    let pubhex = hex::encode(key.public_key().to_bytes());
    assert!(lg::profile_verify(Some(&dir), &[pubhex]).is_ok());

    // Without an imprint: must rule violated (error code).
    std::fs::write(p.legal_path(), "{}").unwrap();
    let r = lg::legal_check(&p, &["DE".into()], &["commercial".into()]).unwrap();
    assert!(r.errors >= 1, "{}", lg::describe(&r));
    assert!(
        r.findings
            .iter()
            .any(|f| f.rule == "de.imprint" && f.status == "missing")
    );
    // Tax ID with the wrong pattern.
    std::fs::write(
        p.legal_path(),
        r#"{"operator": {"name": "X GmbH", "address": "Weg 1", "email": "a@b.de", "vat_id": "DE12"}}"#,
    )
    .unwrap();
    let r = lg::legal_check(&p, &["DE".into()], &["commercial".into()]).unwrap();
    assert_eq!(r.errors, 0, "{}", lg::describe(&r));
    assert!(r.findings.iter().any(|f| f.rule == "tax_id:eu_vat"));

    // Russia only with confirmation.
    assert!(lg::markets_enable(&p, "RU", false, None).is_err());
    assert!(lg::markets_enable(&p, "RU", true, None).is_err());
    lg::markets_exclude(&p, "CH").unwrap();
    let legal: Legal = serde_json::from_slice(&std::fs::read(p.legal_path()).unwrap()).unwrap();
    assert!(
        legal
            .markets_exclude
            .as_ref()
            .unwrap()
            .contains(&"RU".to_owned())
    );
    lg::markets_enable(&p, "RU", true, Some("Anna")).unwrap();
    let legal: Legal = serde_json::from_slice(&std::fs::read(p.legal_path()).unwrap()).unwrap();
    assert!(!legal.markets_exclude.unwrap().contains(&"RU".to_owned()));
    let m: MarketsBlock =
        serde_json::from_slice(&std::fs::read(p.markets_path()).unwrap()).unwrap();
    assert_eq!(m.unlocked.unwrap(), ["RU"]);
}

/// Operator hints (change 2027-01-J): per violated rule the sentence and the
/// first official source, in JSON with `hint` and `sources`.
#[test]
fn legal_check_names_note_and_official_source() {
    let tmp = tempfile::tempdir().unwrap();
    let p = common::new_store(tmp.path(), "store.example", vec![]);
    let r =
        fsip_cli::commands::legal::legal_check(&p, &["DE".into()], &["commercial".into()]).unwrap();
    let f = r.findings.iter().find(|f| f.rule == "de.imprint").unwrap();
    assert_eq!(f.status, "missing");
    assert!(
        f.hint
            .as_deref()
            .is_some_and(|h| h.starts_with("If you offer commercially in Germany"))
    );
    assert!(f.sources[0].official);
    assert!(
        f.sources[0]
            .url
            .starts_with("https://www.gesetze-im-internet.de/")
    );
    let text = fsip_cli::commands::legal::describe(&r);
    assert!(text.contains("Gesetze im Internet"));
    assert!(text.contains("not legal advice"));
    let json = serde_json::to_value(&r).unwrap();
    assert!(
        json["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f.get("hint").is_some())
    );
}
