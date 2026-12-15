//! `look@1` in the packaging tool: create from a template, check, publish, verify like a
//! client; a faulty look prevents publishing.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_cli::inspect::{self, VerifyOptions, dir::DirFetcher};
use fsip_cli::publish::{self, PublishOptions};
use fsip_protocol::{Envelope, ServerManifest};
use fsip_trust::SystemClock;

fn manifest(out: &std::path::Path) -> ServerManifest {
    let b = std::fs::read(out.join(".well-known/fsip.json")).unwrap();
    serde_json::from_slice(&Envelope::from_slice(&b).unwrap().payload_bytes().unwrap()).unwrap()
}

#[tokio::test]
async fn template_look_is_published_and_verified() {
    let tmp = tempfile::tempdir().unwrap();
    let mut p = new_store(tmp.path(), ORIGIN, vec![]);
    add_item(&p, "de.test.app", "app", None);
    // Old project without a look: no profile, no file.
    let out = out_dir(tmp.path());
    publish(&p, &out);
    assert!(!manifest(&out).has_profile("look"));
    assert!(
        !out.join("fsip/pub/look").exists()
            || std::fs::read_dir(out.join("fsip/pub/look"))
                .unwrap()
                .next()
                .is_none()
    );

    // Template via [look]: patterns are created under assets/ and published.
    p.config.look.template = Some("papier".into());
    p.config.look.accent = Some("#7c2d12".into());
    let doc = fsip_cli::look::source(&p).unwrap().unwrap();
    let b = fsip_cli::look::check(&p, &doc, None);
    assert!(fsip_cli::look::errors(&b).is_empty(), "{:?}", b.messages);
    let r = publish(&p, &out);
    assert!(r.changed.contains_key("look/v1"), "{:?}", r.changed);
    let m = manifest(&out);
    assert!(m.has_profile("look"));
    assert!(!m.requires.iter().any(|x| x.starts_with("look")));
    for h in fsip_cli::look::asset_hashes(&doc) {
        assert!(out.join("fsip/pub/assets").join(h.to_hex()).exists());
    }
    // Verify like a client (and like the server with admin@1).
    let f = DirFetcher::new(ORIGIN, &out);
    let rep = inspect::run(&f, ORIGIN, SystemClock, &VerifyOptions::default())
        .await
        .unwrap();
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);

    // Faulty look: publishing fails with the checker's message.
    std::fs::write(
        p.path("look.json"),
        br#"{"look":1,"schemes":["light"],"palette":{"accent":"red;background:url(x)"}}"#,
    )
    .unwrap();
    let e = publish::run(&p, &out, PublishOptions::DEFAULT, &mut pw()).unwrap_err();
    assert!(e.to_string().contains("look"), "{e}");
    // --look off publishes without a look.
    let r = publish::run(
        &p,
        &out,
        PublishOptions {
            look: false,
            ..PublishOptions::DEFAULT
        },
        &mut pw(),
    )
    .unwrap();
    assert!(r.removed.contains(&"look/v1".to_owned()));
    assert!(!manifest(&out).has_profile("look"));
}

#[tokio::test]
async fn server_side_check_finds_broken_assets() {
    let tmp = tempfile::tempdir().unwrap();
    let mut p = new_store(tmp.path(), ORIGIN, vec![]);
    add_item(&p, "de.test.app", "app", None);
    p.config.look.template = Some("pixel".into());
    let out = out_dir(tmp.path());
    publish(&p, &out);
    // Someone swaps the pattern file on the web space.
    let doc = fsip_cli::look::source(&p).unwrap().unwrap();
    let h = fsip_cli::look::asset_hashes(&doc)[0];
    std::fs::write(out.join("fsip/pub/assets").join(h.to_hex()), b"not a png").unwrap();
    let f = DirFetcher::new(ORIGIN, &out);
    let rep = inspect::run(&f, ORIGIN, SystemClock, &VerifyOptions::default())
        .await
        .unwrap();
    assert!(
        rep.errors.iter().any(|e| e.contains("look.asset")),
        "{:?}",
        rep.errors
    );
}
