//! "Markets & legal" wizard: countries, restrictions, checklist, Russia only after
//! confirmation (audit log), pre-publish check, server enforcement.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_protocol::Legal;
use fsip_protocol::markets::MarketsBlock;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restrict_countries_confirm_russia_and_check_before_publishing() {
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let studio = new_store(tmp.path(), &srv, "store").await;
    save_item(&studio, "de.x.game", "Game", "A game").await;
    let dir = tmp.path().join("store");
    let legal = || -> Legal {
        serde_json::from_slice(&std::fs::read(dir.join("legal.json")).unwrap()).unwrap()
    };
    let markets = || -> Option<MarketsBlock> {
        std::fs::read(dir.join("markets.json"))
            .ok()
            .map(|b| serde_json::from_slice(&b).unwrap())
    };
    // New stores: high-risk and embargoed countries excluded.
    assert!(legal().markets_exclude.unwrap().contains(&"RU".to_owned()));
    let v = studio.markets().await.unwrap();
    assert_eq!(v.countries.len(), 11);
    assert_eq!(v.countries.last().unwrap().code, "RU");
    assert_eq!(v.countries.last().unwrap().mode, "locked");
    assert_eq!(v.countries[0].code, "EU");

    // Russia: cannot be unlocked without confirmation.
    let e = studio.set_market("RU", "profile", None).await.unwrap_err();
    assert_eq!(e.code, "high_risk_locked");
    assert!(
        studio
            .unlock_high_risk("RU", "Alex Example", false)
            .await
            .is_err()
    );
    assert!(
        studio
            .unlock_high_risk("DE", "Alex Example", true)
            .await
            .is_err()
    );
    let d = studio
        .unlock_high_risk("RU", "Alex Example", true)
        .await
        .unwrap();
    assert!(d.high_risk_notice.unwrap().contains("sanctions"));
    assert!(d.unlock.as_ref().unwrap().logged, "in the audit log");
    assert_eq!(d.row.mode, "off");
    assert!(!legal().markets_exclude.unwrap().contains(&"RU".to_owned()));
    assert!(legal().markets_exclude.unwrap().contains(&"BY".to_owned()));
    assert_eq!(markets().unwrap().unlocked.unwrap(), ["RU"]);
    let audit = studio.audit().await.unwrap();
    let e = audit
        .entries
        .iter()
        .find(|e| e.action == "markets.acknowledge")
        .expect("entry in the audit log");
    assert_eq!(e.target, "RU");
    assert!(e.detail.contains("Alex Example"), "{}", e.detail);

    // Japan free content only, USA demos only (without a demo: warning), DE with profile.
    studio
        .set_market("JP", "restricted", Some("free".into()))
        .await
        .unwrap();
    studio
        .set_market("US", "restricted", Some("demos".into()))
        .await
        .unwrap();
    assert!(
        studio
            .set_market("US", "restricted", Some("cheap".into()))
            .await
            .is_err()
    );
    let d = studio.set_market("JP", "profile", None).await.unwrap();
    assert_eq!(d.row.mode, "profile");
    let rules = markets().unwrap().rules.unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].regions, ["US"]);
    assert_eq!(legal().profiles.unwrap()[0].code, "JP");

    // Checklist JP: selling to consumers → required page missing (red light).
    let d = studio
        .answer_market_question("JP", "sells_to_consumers", true)
        .await
        .unwrap();
    let tok = d.checklist.iter().find(|c| c.id == "jp.tokusho").unwrap();
    assert_eq!(tok.status, "missing");
    assert!(
        d.missing_fields
            .iter()
            .any(|f| f.path == "legal.commerce_disclosure_url" && f.editable)
    );
    let check = studio.check(None).await.unwrap();
    assert!(!check.ready);
    let codes: Vec<(&str, &str)> = check.issues.iter().map(|i| (i.level, i.code)).collect();
    assert!(codes.contains(&("error", "profile_rule")), "{codes:?}");
    assert!(codes.contains(&("warn", "no_demo_items")), "{codes:?}");
    // Enter details directly in the wizard.
    assert!(
        studio
            .set_market_field("JP", "legal.commerce_disclosure_url", "http://x.example/")
            .await
            .is_err()
    );
    studio
        .set_market_field(
            "JP",
            "legal.commerce_disclosure_url",
            "https://store.example/tokusho",
        )
        .await
        .unwrap();
    let d = studio
        .set_market_field("JP", "legal.operator.phone", "+81 3 1234 5678")
        .await
        .unwrap();
    assert_eq!(
        d.checklist
            .iter()
            .find(|c| c.id == "jp.tokusho")
            .unwrap()
            .status,
        "ok"
    );
    assert_eq!(
        legal().operator.unwrap().phone.as_deref(),
        Some("+81 3 1234 5678")
    );
    studio
        .set_market_field(
            "JP",
            "legal.operator.tax_ids[scheme=jp_invoice]",
            "T1234567890123",
        )
        .await
        .unwrap();
    assert_eq!(legal().tax_ids()[0].value, "T1234567890123");
    // The legal notice form keeps the wizard's details.
    let f = studio.legal().await.unwrap();
    studio.set_legal(f).await.unwrap();
    assert_eq!(
        legal().commerce_disclosure_url.as_deref(),
        Some("https://store.example/tokusho")
    );
    studio.set_market("US", "off", None).await.unwrap();
    let check = studio.check(None).await.unwrap();
    assert!(
        !check.issues.iter().any(|i| i.level == "error"),
        "{:?}",
        check.issues
    );

    // Publish: market rules are in the manifest and apply at the server.
    studio
        .set_market("MX", "restricted", Some("show_only".into()))
        .await
        .unwrap();
    studio.publish(None).await.unwrap();
    let p = srv.server.ctx.markets.get();
    assert!(
        p.block
            .as_ref()
            .unwrap()
            .unlocked
            .as_ref()
            .unwrap()
            .contains(&"RU".to_owned())
    );
    assert_eq!(p.block.unwrap().rules.unwrap()[0].regions, ["MX"]);
    assert!(p.exclude.contains(&"BY".to_owned()));

    // Revoking locks again.
    let d = studio.lock_high_risk("RU").await.unwrap();
    assert_eq!(d.row.mode, "locked");
    assert!(legal().markets_exclude.unwrap().contains(&"RU".to_owned()));
}
