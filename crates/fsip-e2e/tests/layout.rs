//! `fsip publish` ↔ `fsip-serverd`: same directory layout, keys via
//! `fsip keys export`, verification like a client over HTTP.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_cli::inspect::{self, VerifyOptions};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn publish_layout_is_fully_served_by_the_server() {
    let tmp = tempfile::tempdir().unwrap();
    let (l, base) = listener().await;
    let origin = base.trim_start_matches("http://");
    let p = new_project(
        tmp.path(),
        origin,
        Some(dynamic("http://127.0.0.1:1/issuer")),
    );
    add_item(&p, "de.e2e.frei", None);
    add_item(&p, "de.e2e.kauf", Some("purchase"));
    let build = tmp.path().join("build");
    write(&build, "bin/app", b"#!/bin/sh\nexit 0\n");
    write(&build, "data/blob.bin", &noise(100_000, 1));
    release(&p, "de.e2e.frei", "1.0.0", &build, false);
    release(&p, "de.e2e.kauf", "1.0.0", &build, true);
    let out = tmp.path().join("www");
    publish(&p, &out);

    let keys = export_keys(&p, tmp.path(), &["de.e2e.kauf"]);
    let cfg = daemon_toml(
        tmp.path(),
        &base,
        &out,
        "http://127.0.0.1:1/issuer",
        &keys,
        None,
    );
    let srv = start(l, &base, &cfg).await;
    assert_eq!(srv.server.ctx.server_id, p.server_id().unwrap());
    assert_eq!(
        srv.server
            .ctx
            .stores
            .keys
            .keys_for(&fsip_protocol::ItemId::new("de.e2e.kauf"))
            .unwrap()
            .len(),
        1,
        "content keys from the sealed export"
    );

    // Every published file is reachable under exactly its relative path.
    let http = reqwest::Client::new();
    let files = all_files(&out);
    assert!(files.contains(&".well-known/fsip.json".to_owned()));
    assert!(files.iter().any(|f| f.starts_with("fsip/chunks/")));
    assert!(files.iter().any(|f| f.starts_with("fsip/pub/manifests/")));
    for rel in &files {
        let resp = http.get(format!("{base}/{rel}")).send().await.unwrap();
        assert_eq!(resp.status(), 200, "{rel}");
        let ct = resp
            .headers()
            .get("content-type")
            .map(|v| v.to_str().unwrap().to_owned())
            .unwrap_or_default();
        if rel.ends_with(".json") {
            assert!(ct.starts_with("application/json"), "{rel}: {ct}");
        }
        let cache = resp.headers()["cache-control"].to_str().unwrap().to_owned();
        let mutable =
            rel.ends_with("fsip.json") || rel.ends_with("timestamp.json") || rel.contains("/root/");
        assert_eq!(cache.contains("immutable"), !mutable, "{rel}: {cache}");
        let body = resp.bytes().await.unwrap();
        assert_eq!(
            body.as_ref(),
            std::fs::read(out.join(rel)).unwrap(),
            "{rel}"
        );
    }

    // Inspector over HTTP: root chain, origin, snapshot, manifests, all chunks.
    let fetcher = fsip_delivery::http::ReqwestFetcher::new("fsip-e2e/0.1").unwrap();
    let report = inspect::run(
        &fetcher,
        &base,
        fsip_trust::SystemClock,
        &VerifyOptions {
            expected_server_id: Some(p.server_id().unwrap()),
            check_chunks: true,
            partial: false,
            known_chunks: None,
        },
    )
    .await
    .unwrap();
    assert!(report.errors.is_empty(), "{}", report.render());

    // Public conformance check (fsip-conformance public) against the same server.
    let results = fsip_conformance::public::run(&fsip_conformance::public::PublicConfig {
        base_url: base.clone(),
        server_id: Some(p.server_id().unwrap()),
        check_chunks: true,
    })
    .await;
    let rep = fsip_conformance::Report {
        sections: vec![fsip_conformance::Section {
            title: "public",
            results,
        }],
    };
    assert!(rep.passed(), "{}", rep.render());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_rejects_wrong_export_passphrase_and_foreign_role() {
    let tmp = tempfile::tempdir().unwrap();
    let (_l, base) = listener().await;
    let p = new_project(tmp.path(), base.trim_start_matches("http://"), None);
    let out = tmp.path().join("www");
    publish(&p, &out);
    let keys = export_keys(&p, tmp.path(), &[]);
    let cfg = daemon_toml(
        tmp.path(),
        &base,
        &out,
        "http://127.0.0.1:1/issuer",
        &keys,
        None,
    );
    assert!(cfg.build_with_passphrase(Some("wrong")).is_err());
    assert!(cfg.build_with_passphrase(None).is_err());
    // Timestamp key passed off as entitlements key → rejected.
    let mut cfg2 = cfg.clone();
    cfg2.entitlements_key_file = Some(p.key_path("timestamp"));
    assert!(cfg2.build_with_passphrase(Some(PASS)).is_err());
    // Plaintext export (secret store) works without a passphrase.
    let plain = tmp.path().join("ent.plain");
    fsip_cli::commands::export::role_key(
        &p,
        "entitlements",
        &plain,
        fsip_cli::commands::export::ExportForm::Plain,
        &mut pw(),
    )
    .unwrap();
    let mut cfg3 = cfg.clone();
    cfg3.entitlements_key_file = Some(plain.clone());
    assert!(cfg3.build_with_passphrase(None).is_ok());
    // Export never overwrites.
    assert!(
        fsip_cli::commands::export::role_key(
            &p,
            "entitlements",
            &plain,
            fsip_cli::commands::export::ExportForm::Plain,
            &mut pw(),
        )
        .is_err()
    );
    // Root keys are not exported.
    assert!(
        fsip_cli::commands::export::role_key(
            &p,
            "root",
            &tmp.path().join("root.key"),
            fsip_cli::commands::export::ExportForm::Plain,
            &mut pw(),
        )
        .is_err()
    );
}
