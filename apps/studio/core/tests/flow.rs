//! FSIP Studio without a UI: create store → pair server → create content →
//! release from a file → check → publish → verifiable like a client.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::net::SocketAddr;

use fsip_studio_core::Studio;
use fsip_studio_core::items::{ItemForm, MediaForm, RatingForm};
use fsip_studio_core::project::{CreateRequest, LegalForm};
use fsip_studio_core::releases::ReleaseForm;

const PASS: &str = "a long test passphrase";

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn studio_flow() {
    let tmp = tempfile::tempdir().unwrap();
    // Server in development mode with the admin API and its own timestamp key.
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let srv = tmp.path().join("srv");
    std::fs::create_dir_all(&srv).unwrap();
    let key = tmp.path().join("ts.key");
    std::fs::write(
        &key,
        hex::encode(*fsip_trust::KeyPair::generate().secret_bytes()),
    )
    .unwrap();
    let cfg: fsip_server::daemon::DaemonConfig = toml::from_str(&format!(
        "listen = \"127.0.0.1:0\"\npublic_url = \"{base}\"\ndevelopment_mode = true\nstatic_dir = {:?}\ndatabase = \":memory:\"\n[admin]\nenabled = true\npath = \"/fsip-admin\"\ntimestamp_key_file = {:?}\n",
        srv.display().to_string(),
        key.display().to_string()
    ))
    .unwrap();
    let server = cfg.build_with_passphrase(None).unwrap();
    let admin = cfg.admin_state(&server, None).unwrap().unwrap();
    let app = server
        .router()
        .nest("/fsip-admin", fsip_server::admin::router(admin))
        .into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move {
        let _ = axum::serve(l, app).await;
    });

    let studio = Studio::new(
        tmp.path().join("app"),
        Box::new(fsip_auth::store::MemoryStore::default()),
    );
    // Passphrase too short.
    let mut req = CreateRequest {
        dir: tmp.path().join("store").display().to_string(),
        name: "My Store".into(),
        origin: base.trim_start_matches("http://").into(),
        publisher: "Studio X".into(),
        root_keys: 1,
        root_threshold: 1,
        passphrase: "short".into(),
        remember: false,
        legal: LegalForm {
            business: true,
            name: "Studio X GmbH".into(),
            address: "Weg 1, 12345 Stadt".into(),
            email: "info@studio.example".into(),
            country: "DE".into(),
            ..LegalForm::default()
        },
        fast_kdf: true,
    };
    assert_eq!(
        studio.create(req.clone()).await.unwrap_err().code,
        "passphrase"
    );
    req.passphrase = PASS.into();
    let s = studio.create(req).await.unwrap();
    assert!(s.legal_complete);
    assert_eq!(s.root_keys_local, 1);

    // Pair with a code from the server.
    let code = fsip_server::admin::manage::issue_pairing_code(
        &server.ctx.stores,
        now(),
        fsip_admin::Role::Owner,
        &[],
        10,
        "local",
    )
    .unwrap();
    let v = studio
        .connect(&format!("{base}/fsip-admin"), &code.code, "Laptop")
        .await
        .unwrap();
    assert!(v.online_trusted, "{v:?}");
    assert_eq!(studio.summary().await.unwrap().root_version, 2);

    // Content with image, age rating and markets.
    let shot = tmp.path().join("shot.png");
    std::fs::write(&shot, fsip_cli::commands::add::DEFAULT_ICON).unwrap();
    let saved = studio
        .save_item(ItemForm {
            id: "de.studio.tool".into(),
            new: true,
            kind: "app".into(),
            name: "Tool".into(),
            description: "A **small** tool to try out.\n\n## Features\n\n- fast\n- secure".into(),
            access: "free".into(),
            markets: vec!["de".into(), "AT".into()],
            categories: vec!["tools".into()],
            media: vec![MediaForm {
                asset: None,
                path: Some(shot.display().to_string()),
                alt: "Start screen".into(),
            }],
            ratings: vec![RatingForm {
                system: "x-self".into(),
                regions: vec!["*".into()],
                kind: "exempt".into(),
                min_age: Some(0),
                source: "self".into(),
                label: "No age restriction".into(),
                ..RatingForm::default()
            }],
            ..ItemForm::default()
        })
        .await
        .unwrap();
    assert_eq!(saved.markets, ["DE", "AT"]);
    assert_eq!(saved.media.len(), 1);
    assert_eq!(studio.items().await.unwrap().len(), 1);

    // Release from a single file.
    let file = tmp.path().join("tool.sh");
    std::fs::write(&file, b"#!/bin/sh\necho hallo\n").unwrap();
    let scan = fsip_studio_core::scan::scan(&file).unwrap();
    assert!(!scan.dir);
    let r = studio
        .create_release(ReleaseForm {
            item: "de.studio.tool".into(),
            path: file.display().to_string(),
            version: "1.0.0".into(),
            os: "linux".into(),
            arch: "x64".into(),
            launch: "tool.sh".into(),
            changelog: "First version.".into(),
            ..ReleaseForm::default()
        })
        .await
        .unwrap();
    assert!(r.new_chunks >= 1);

    // Preview as in the client: visible in DE, not in CH.
    let pv = studio.preview("de.studio.tool", "DE").await.unwrap();
    assert!(pv.not_in_country.is_none());
    assert_eq!(pv.release.as_ref().unwrap().version, "1.0.0");
    let pv = studio.preview("de.studio.tool", "CH").await.unwrap();
    assert_eq!(pv.not_in_country.as_deref(), Some("CH"));

    // Check (dry run) and publish.
    let c = studio.check(None).await.unwrap();
    assert!(c.ready, "{c:?}");
    assert!(
        c.issues.iter().all(|i| i.level != "error"),
        "{:?}",
        c.issues
    );
    assert!(c.issues.iter().any(|i| i.code == "root_keys_on_computer"));
    let o = studio.publish(None).await.unwrap();
    assert!(o.report.ok && o.report.timestamp_by_server);
    assert_eq!(o.uploaded_chunks, 0, "already uploaded during the dry run");

    // Root keys to the "USB stick" and removed from the computer.
    let usb = tmp.path().join("usb");
    std::fs::create_dir_all(&usb).unwrap();
    let b = studio
        .backup_root_keys(&usb.display().to_string(), true, false)
        .await
        .unwrap();
    assert_eq!(b.copied.len(), 1);
    assert_eq!(studio.summary().await.unwrap().root_keys_local, 0);
    // Second release without root keys: works (targets/snapshot are local).
    std::fs::write(&file, b"#!/bin/sh\necho hallo welt\n").unwrap();
    studio
        .create_release(ReleaseForm {
            item: "de.studio.tool".into(),
            path: file.display().to_string(),
            version: "1.1.0".into(),
            os: "linux".into(),
            arch: "x64".into(),
            launch: "tool.sh".into(),
            ..ReleaseForm::default()
        })
        .await
        .unwrap();
    let o2 = studio.publish(None).await.unwrap();
    assert!(o2.report.versions.snapshot > o.report.versions.snapshot);

    // Publicly verifiable like a client.
    let f = fsip_delivery::http::ReqwestFetcher::with_client(reqwest::Client::new());
    let rep = fsip_cli::inspect::run(
        &f,
        &base,
        fsip_trust::SystemClock,
        &fsip_cli::inspect::VerifyOptions {
            check_chunks: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.items, 1);

    // Audit log: intact, head remembered.
    let a = studio.audit().await.unwrap();
    assert!(a.intact, "{:?}", a.problem);
    assert!(a.entries.iter().any(|e| e.action == "publish"));

    // Reopen: wrong passphrase, then the right one.
    let dir = studio.summary().await.unwrap().dir;
    studio.close().await;
    assert_eq!(
        studio
            .open(&dir, Some("wrong wrong wrong".into()), false)
            .await
            .unwrap_err()
            .code,
        "passphrase"
    );
    assert_eq!(
        studio.open(&dir, None, false).await.unwrap_err().code,
        "locked"
    );
    let s = studio.open(&dir, Some(PASS.into()), true).await.unwrap();
    assert!(s.server.is_some());
    studio.close().await;
    // Remembered passphrase.
    studio.open(&dir, None, false).await.unwrap();
    assert_eq!(
        studio
            .server()
            .await
            .unwrap()
            .info
            .unwrap()
            .versions
            .snapshot,
        o2.report.versions.snapshot
    );
}
