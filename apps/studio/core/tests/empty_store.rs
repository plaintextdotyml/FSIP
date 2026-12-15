//! A store without content can be published: "No items" is a notice,
//! the server accepts the empty state (admin@1), and the client core shows an
//! empty, verified store.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_protocol::ServerId;
use fsip_studio_core::Studio;
use fsip_studio_core::project::{CreateRequest, LegalForm};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn publish_empty_store() {
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let studio = Studio::new(
        tmp.path().join("app"),
        Box::new(fsip_auth::store::MemoryStore::default()),
    );
    studio
        .create(CreateRequest {
            dir: tmp.path().join("store").display().to_string(),
            name: "Empty".into(),
            origin: srv.base.trim_start_matches("http://").into(),
            publisher: String::new(),
            root_keys: 1,
            root_threshold: 1,
            passphrase: PASS.into(),
            remember: false,
            legal: LegalForm {
                name: "Alex Example".into(),
                country: "DE".into(),
                ..LegalForm::default()
            },
            fast_kdf: true,
        })
        .await
        .unwrap();
    studio
        .connect(&srv.admin_url(), &srv.pairing_code(), "Laptop")
        .await
        .unwrap();

    // Nothing published yet: the client says "No store at … yet" instead of "Not found".
    let early = client(&tmp.path().join("client-early"));
    let e = early.add_server(&srv.base).await.unwrap_err();
    assert_eq!(e.code(), "no_store", "{e}");
    drop(early);

    let c = studio.check(None).await.unwrap();
    let no_items = c.issues.iter().find(|i| i.code == "no_items").unwrap();
    assert_eq!(no_items.level, "info");
    assert!(
        c.issues.iter().all(|i| i.level != "error"),
        "{:?}",
        c.issues
    );
    assert!(c.server_error.is_none(), "{:?}", c.server_error);
    assert!(c.ready, "{c:?}");
    let o = studio.publish(None).await.unwrap();
    assert!(o.report.ok, "{:?}", o.report);
    assert_eq!(o.report.items, 0);
    assert!(o.report.versions.snapshot >= 1);
    assert!(studio.summary().await.unwrap().published_snapshot >= 1);

    // The client core: add server, sync, empty store without errors.
    let core = client(&tmp.path().join("client"));
    let s = core.add_server(&srv.base).await.unwrap();
    let id: ServerId = s.id.parse().unwrap();
    core.sync(&id).await.unwrap();
    let view = core.store_view(&id, false).await.unwrap();
    let shown = view
        .tabs
        .iter()
        .flat_map(|t| &t.blocks)
        .flat_map(|b| &b.items)
        .count();
    assert_eq!(shown, 0);
    assert_eq!(view.catalog_items, 0, "empty state \"This store is empty\"");
    let s = core.servers().unwrap().into_iter().next().unwrap();
    assert!(s.key_check.is_none() && s.alarm.is_none(), "{s:?}");
    assert_eq!(s.snapshot_version, Some(o.report.versions.snapshot));

    // The same entry in a client that only allows HTTPS (release build): its own
    // state "HTTPS required", downloads blocked, but no "Key check failed".
    drop(core);
    let strict = client_https_only(&tmp.path().join("client"));
    let e = strict.sync(&id).await.unwrap_err();
    assert_eq!(e.code(), "transport_not_allowed", "{e}");
    assert_eq!(e.transport_refusal(), Some("http"));
    let s = strict.servers().unwrap().into_iter().next().unwrap();
    assert!(s.key_check.is_none(), "{s:?}");
    assert!(s.alarm.is_none());
    assert_eq!(s.transport.as_deref(), Some("http"));
    assert_eq!(s.badge, "transport_not_allowed");
    let e = strict
        .connect(&id, fsip_client_core::connection::Freshness::Now)
        .await
        .unwrap_err();
    let ui = fsip_client_core::error::UiError::from(e);
    assert_eq!(ui.code, "not_connected");
    assert_eq!(ui.params["reason"], "transport_not_allowed");
    let e = strict.ping(&id).await.unwrap_err();
    assert_eq!(e.code(), "transport_not_allowed");
    assert!(strict.servers().unwrap()[0].key_check.is_none());
    drop(strict);

    // Publicly verifiable like `fsip verify`.
    let f = fsip_delivery::http::ReqwestFetcher::with_client(reqwest::Client::new());
    let rep = fsip_cli::inspect::run(
        &f,
        &srv.base,
        fsip_trust::SystemClock,
        &fsip_cli::inspect::VerifyOptions::default(),
    )
    .await
    .unwrap();
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.items, 0);
}
