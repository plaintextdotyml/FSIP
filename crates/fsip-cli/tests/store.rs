//! End to end: create a store with fsip and use it like a client (fsip-trust, fsip-delivery).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use fsip_cli::commands::{keys, license, release, renew, revoke};
use fsip_cli::inspect::{self, VerifyOptions, bundle, dir::DirFetcher};
use fsip_cli::publish::{self, PublishOptions};
use fsip_delivery::license::{unwrap_license_keys, unwrap_license_keys_any};
use fsip_delivery::tree::SyncOutcome;
use fsip_delivery::{ContentKeyring, DeliveryError};
use fsip_protocol::{Arch, ChunkEncoding, Item, KnownEntry, OpenTagged, Os, PayloadKind, UtcTime};
use fsip_trust::{FixedClock, SystemClock};

fn days(n: i64) -> i64 {
    UtcTime::now_system().unix() + n * 86_400
}

#[tokio::test]
async fn publish_install_update_with_reuse_and_delta() {
    let tmp = tempfile::tempdir().unwrap();
    let p = new_store(tmp.path(), "store.example", vec![4, 4]);
    let out = out_dir(tmp.path());
    let build = tmp.path().join("build");
    write(&build, "bin/hello.sh", b"#!/bin/sh\necho hallo\n");
    write(&build, "data/big.bin", &noise(600_000, 1));
    write(&build, "data/other.bin", &noise(200_000, 2));
    add_item(&p, "de.test.hello", "app", None);
    add_item(&p, "de.test.doc", "document", None);
    let doc = tmp.path().join("doc");
    write(&doc, "manual.md", b"# Manual\n\nText.\n");

    let mut o = release_opts("de.test.hello", "1.0.0", "linux", "x64", &build);
    o.launch = Some("bin/hello.sh".into());
    o.shortcut = true;
    let r1 = release::run(&p, &o, &mut pw()).unwrap();
    assert_eq!(r1.seq, 1);
    assert!(r1.new_chunks >= 4 && r1.reused_chunks == 0);
    // The same version for Windows: same seq, chunks reused.
    let rw = release::run(
        &p,
        &release_opts("de.test.hello", "1.0.0", "windows", "x64", &build),
        &mut pw(),
    )
    .unwrap();
    assert_eq!((rw.seq, rw.new_chunks), (1, 0));
    release::run(
        &p,
        &release_opts("de.test.doc", "1", "any", "any", &doc),
        &mut pw(),
    )
    .unwrap();
    // A duplicate target is rejected.
    assert!(release::run(&p, &o, &mut pw()).is_err());
    let pub1 = publish(&p, &out);
    assert!(pub1.new_snapshot && pub1.deltas == 0);

    // Inspector: everything OK.
    let fetcher = DirFetcher::new(ORIGIN, &out);
    let rep = inspect::run(
        &fetcher,
        ORIGIN,
        SystemClock,
        &VerifyOptions {
            expected_server_id: Some(p.server_id().unwrap()),
            check_chunks: true,
            partial: false,
            known_chunks: None,
        },
    )
    .await
    .unwrap();
    assert!(rep.errors.is_empty(), "{}", rep.render());
    assert_eq!((rep.items, rep.manifests), (2, 3));

    // Client: catalog platforms, installation.
    let mut c = Client::connect(&out, p.server_id().unwrap(), SystemClock).await;
    assert_eq!(c.refresh().await.unwrap(), SyncOutcome::NeedsTreeWalk);
    let item: Item = c
        .target("items/de.test.hello", PayloadKind::Item, "items")
        .await
        .unwrap();
    assert_eq!(item.entry.platforms.as_ref().map(Vec::len), Some(2));
    let head1 = c.manifest("de.test.hello", Os::Linux, Arch::X64).await;
    assert_eq!(head1.launch.as_ref().unwrap()[0].exec, "bin/hello.sh");
    let install = tmp.path().join("install/hello");
    let plan1 = c.plan(&head1).await;
    let fetched1 = c
        .install(&head1, &install, &ContentKeyring::new(), None)
        .await
        .unwrap();
    assert_eq!(fetched1, r1.new_chunks);
    assert_eq!(tree(&install), tree(&build));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(install.join("bin/hello.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0, "source was not executable");
    }

    // Second release: one file appended, one new; only a few new chunks.
    let mut big = noise(600_000, 1);
    big.extend_from_slice(b"APPENDIX");
    write(&build, "data/big.bin", &big);
    write(&build, "data/neu.txt", b"neu");
    let mut o2 = release_opts("de.test.hello", "1.1.0", "linux", "x64", &build);
    o2.update_policy = Some("security".into());
    let r2 = release::run(&p, &o2, &mut pw()).unwrap();
    assert_eq!(r2.seq, 2);
    assert!(r2.reused_chunks >= 3, "reused: {}", r2.reused_chunks);
    assert!(r2.new_chunks <= 3, "neu: {}", r2.new_chunks);
    let pub2 = publish(&p, &out);
    assert_eq!(pub2.deltas, 1);
    assert!(pub2.changed.contains_key("releases/de.test.hello"));
    assert!(
        !pub2.changed.contains_key("items/de.test.doc"),
        "{:?}",
        pub2.changed
    );

    // The client syncs via the delta and fetches only new chunks.
    assert_eq!(c.refresh().await.unwrap(), SyncOutcome::Applied(2));
    let head2 = c.manifest("de.test.hello", Os::Linux, Arch::X64).await;
    assert_eq!(head2.seq, 2);
    let plan2 = c.plan(&head2).await;
    let old: std::collections::BTreeSet<_> = plan1
        .files
        .iter()
        .flat_map(|f| &f.chunks)
        .map(|ch| ch.hash)
        .collect();
    let new: std::collections::BTreeSet<_> = plan2
        .files
        .iter()
        .flat_map(|f| &f.chunks)
        .map(|ch| ch.hash)
        .filter(|h| !old.contains(h))
        .collect();
    assert_eq!(new.len(), r2.new_chunks, "only changed chunks are new");
    let fetched2 = c
        .install(&head2, &install, &ContentKeyring::new(), Some(&plan1))
        .await
        .unwrap();
    // Unchanged files come from the old installation; changed files are still
    // fetched completely by fsip-delivery (chunk reuse in the client: open).
    let changed_files: usize = plan2
        .files
        .iter()
        .filter(|f| {
            !plan1
                .files
                .iter()
                .any(|o| o.path == f.path && o.chunks == f.chunks)
        })
        .map(|f| f.chunks.len())
        .sum();
    assert_eq!(fetched2, changed_files);
    assert!(fetched2 < plan2.files.iter().map(|f| f.chunks.len()).sum::<usize>());
    assert_eq!(tree(&install), tree(&build));

    // Third time without changes: the snapshot stays, only the timestamp is new; the delta chain does not grow.
    let pub3 = publish(&p, &out);
    assert!(!pub3.new_snapshot && pub3.changed.is_empty());
    assert_eq!(c.refresh().await.unwrap(), SyncOutcome::UpToDate);

    // Blocking: release 2 revoked; does the client fall back to seq 1? No, seq must not decrease.
    revoke::run(&p, &fsip_protocol::ItemId::new("de.test.hello"), 2).unwrap();
    let pub4 = publish(&p, &out);
    assert_eq!(pub4.deltas, 2);
    c.refresh().await.unwrap();
    let list = c.releases("de.test.hello").await;
    assert!(list.is_revoked(2));
    assert_eq!(list.latest_for("stable", 0).unwrap().seq, 1);
}

#[tokio::test]
async fn protected_release_with_license_keys_and_epochs() {
    let tmp = tempfile::tempdir().unwrap();
    let p = new_store(tmp.path(), "store.example", vec![]);
    let out = out_dir(tmp.path());
    let build = tmp.path().join("build");
    write(&build, "game.bin", &noise(300_000, 7));
    write(&build, "readme.txt", b"Much fun");
    add_item(&p, "de.test.paid", "app", Some("purchase"));

    let mut o = release_opts("de.test.paid", "1.0", "linux", "x64", &build);
    // Without --protected with access=purchase: rejected (spec §7 MUST be encrypted).
    assert!(release::run(&p, &o, &mut pw()).is_err());
    o.protected = true;
    // Without licenses: rejected.
    assert!(release::run(&p, &o, &mut pw()).is_err());
    let id = fsip_protocol::ItemId::new("de.test.paid");
    let lic = license::add(&p, &id, 2, &[], &[], &mut pw()).unwrap();
    let r1 = release::run(&p, &o, &mut pw()).unwrap();
    assert_eq!(r1.new_epoch.as_deref(), Some("e1"));
    publish(&p, &out);

    let mut c = Client::connect(&out, p.server_id().unwrap(), SystemClock).await;
    c.refresh().await.unwrap();
    let head = c.manifest("de.test.paid", Os::Linux, Arch::X64).await;
    let wrapped = head.license_wrapped_keys.clone().unwrap();
    assert_eq!(wrapped.len(), 2, "2 licenses × 1 epoch");
    let plan = c.plan(&head).await;
    assert!(
        plan.files
            .iter()
            .flat_map(|f| &f.chunks)
            .all(|ch| ch.encoding == ChunkEncoding::ZstdAes256Gcm
                && ch.key_id.as_deref() == Some("e1"))
    );

    // No installation without a key.
    let install = tmp.path().join("install/paid");
    assert!(matches!(
        c.install(&head, &install, &ContentKeyring::new(), None)
            .await,
        Err(DeliveryError::MissingKey(_))
    ));
    // Decrypt locally with a license key (any spelling).
    let sid = p.server_id().unwrap();
    let ring = unwrap_license_keys_any(
        &wrapped,
        &lic[1].to_lowercase().replace('-', " "),
        &sid,
        &id,
    )
    .unwrap();
    c.install(&head, &install, &ring, None).await.unwrap();
    assert_eq!(tree(&install), tree(&build));
    // Wrong license key.
    assert!(matches!(
        unwrap_license_keys_any(&wrapped, "AAAA-BBBB-CCCC-DDDD", &sid, &id),
        Err(DeliveryError::InvalidLicenseKey)
    ));
    // The strict variant fails with several licenses (the reason for `_any`).
    assert!(unwrap_license_keys(&wrapped, &lic[0], &sid, &id).is_err());

    // Update: only readme changed → new epoch e2 only for new chunks.
    write(&build, "readme.txt", b"Even more fun");
    let mut o2 = release_opts("de.test.paid", "1.1", "linux", "x64", &build);
    o2.protected = true;
    let r2 = release::run(&p, &o2, &mut pw()).unwrap();
    assert_eq!(r2.new_epoch.as_deref(), Some("e2"));
    assert_eq!(r2.new_chunks, 1);
    publish(&p, &out);
    c.refresh().await.unwrap();
    let head2 = c.manifest("de.test.paid", Os::Linux, Arch::X64).await;
    let plan2 = c.plan(&head2).await;
    let epochs: std::collections::BTreeSet<_> = plan2
        .files
        .iter()
        .flat_map(|f| &f.chunks)
        .filter_map(|ch| ch.key_id.clone())
        .collect();
    assert_eq!(epochs.len(), 2, "old chunks keep e1");
    let game_old = plan
        .files
        .iter()
        .find(|f| f.path.to_string() == "game.bin")
        .unwrap();
    let game_new = plan2
        .files
        .iter()
        .find(|f| f.path.to_string() == "game.bin")
        .unwrap();
    assert_eq!(game_old.chunks, game_new.chunks, "unchanged = same hash");
    let ring2 = unwrap_license_keys_any(
        head2.license_wrapped_keys.as_ref().unwrap(),
        &lic[0],
        &sid,
        &id,
    )
    .unwrap();
    assert_eq!(ring2.len(), 2);
    let fetched = c
        .install(&head2, &install, &ring2, Some(&plan))
        .await
        .unwrap();
    assert_eq!(fetched, 1);
    assert_eq!(tree(&install), tree(&build));

    // A license sold later is added (manifests re-signed).
    let late = license::add(&p, &id, 0, &["late-key-1234".into()], &[], &mut pw()).unwrap();
    publish(&p, &out);
    c.refresh().await.unwrap();
    let head3 = c.manifest("de.test.paid", Os::Linux, Arch::X64).await;
    assert_eq!(head3.seq, 2);
    unwrap_license_keys_any(
        head3.license_wrapped_keys.as_ref().unwrap(),
        &late[0],
        &sid,
        &id,
    )
    .unwrap();
}

#[tokio::test]
async fn tampering_expiry_and_consistency_are_detected() {
    let tmp = tempfile::tempdir().unwrap();
    let p = new_store(tmp.path(), "store.example", vec![4]);
    let out = out_dir(tmp.path());
    let build = tmp.path().join("build");
    write(&build, "a.bin", &noise(100_000, 3));
    add_item(&p, "de.test.a", "app", None);
    release::run(
        &p,
        &release_opts("de.test.a", "1", "linux", "x64", &build),
        &mut pw(),
    )
    .unwrap();
    publish(&p, &out);
    let opts = VerifyOptions {
        expected_server_id: Some(p.server_id().unwrap()),
        check_chunks: true,
        partial: false,
        known_chunks: None,
    };
    let f = DirFetcher::new(ORIGIN, &out);

    // Expired timestamp (clock 8 days ahead): inspector and client reject.
    let rep = inspect::run(&f, ORIGIN, FixedClock(days(8)), &opts)
        .await
        .unwrap();
    assert!(
        rep.errors.iter().any(|e| e.contains("timestamp")),
        "{}",
        rep.render()
    );
    let mut late = Client::connect(&out, p.server_id().unwrap(), FixedClock(days(8))).await;
    assert!(late.refresh().await.unwrap_err().contains("timestamp"));
    // `fsip renew` does not fix this retroactively, but extends from now on.
    let r = renew::run(&p, &out, false, &mut pw()).unwrap();
    assert!(!r.new_snapshot);
    assert!(r.timestamp_expires.unix() > days(6));

    // Foreign server ID.
    let mut wrong = opts.clone();
    wrong.expected_server_id = Some(fsip_protocol::ServerId(fsip_protocol::Sha256Hash::of(b"x")));
    let rep = inspect::run(&f, ORIGIN, SystemClock, &wrong).await.unwrap();
    assert!(!rep.errors.is_empty());

    // Origin not in the root.
    let evil = DirFetcher::new("https://evil.example", &out);
    let rep = inspect::run(&evil, "https://evil.example", SystemClock, &opts)
        .await
        .unwrap();
    assert!(
        rep.errors.iter().any(|e| e.contains("evil")),
        "{}",
        rep.render()
    );

    // Tampered chunk: the inspector reports, the client aborts before decompressing.
    let chunks_dir = out.join("fsip/chunks");
    let victim = std::fs::read_dir(&chunks_dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let orig = std::fs::read(&victim).unwrap();
    let mut bad = orig.clone();
    bad[0] ^= 0xff;
    std::fs::write(&victim, &bad).unwrap();
    let rep = inspect::run(&f, ORIGIN, SystemClock, &opts).await.unwrap();
    assert!(
        rep.errors.iter().any(|e| e.contains("wrong hash")),
        "{}",
        rep.render()
    );
    let mut c = Client::connect(&out, p.server_id().unwrap(), SystemClock).await;
    c.refresh().await.unwrap();
    let head = c.manifest("de.test.a", Os::Linux, Arch::X64).await;
    let err = c
        .install(&head, &tmp.path().join("i"), &ContentKeyring::new(), None)
        .await
        .unwrap_err();
    assert!(matches!(err, DeliveryError::HashMismatch { .. }), "{err}");
    std::fs::write(&victim, &orig).unwrap();

    // Tampered product page (same name, different content): the hash in the snapshot does not match.
    let items_dir = out.join("fsip/pub/items");
    let item_file = std::fs::read_dir(&items_dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let orig_item = std::fs::read(&item_file).unwrap();
    std::fs::write(
        &item_file,
        b"{\"payload\":\"\",\"payloadType\":\"x\",\"signatures\":[]}",
    )
    .unwrap();
    let rep = inspect::run(&f, ORIGIN, SystemClock, &opts).await.unwrap();
    assert!(
        rep.errors.iter().any(|e| e.contains("items/de.test.a")),
        "{}",
        rep.render()
    );
    std::fs::write(&item_file, &orig_item).unwrap();

    // Swapped timestamp with a foreign key.
    let ts_path = out.join("fsip/pub/timestamp.json");
    let ts_orig = std::fs::read(&ts_path).unwrap();
    let mut env = fsip_protocol::Envelope::from_slice(&ts_orig).unwrap();
    let evil_key = fsip_trust::KeyPair::generate();
    env.signatures.clear();
    fsip_trust::add_signature(&mut env, &evil_key).unwrap();
    std::fs::write(&ts_path, env.to_vec().unwrap()).unwrap();
    let rep = inspect::run(&f, ORIGIN, SystemClock, &opts).await.unwrap();
    assert!(!rep.errors.is_empty());
    std::fs::write(&ts_path, &ts_orig).unwrap();
    let rep = inspect::run(&f, ORIGIN, SystemClock, &opts).await.unwrap();
    assert!(rep.errors.is_empty(), "{}", rep.render());

    // Consistency: missing chunk in the project → publish refuses.
    let obj = std::fs::read_dir(p.dir.join("objects/chunks"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::remove_file(&obj).unwrap();
    let err = publish::run(
        &p,
        &tmp.path().join("out2"),
        PublishOptions {
            prune: false,
            force_snapshot: false,
            look: true,
        },
        &mut pw(),
    )
    .unwrap_err();
    assert!(matches!(err, fsip_cli::CliError::Consistency(_)), "{err}");
}

#[tokio::test]
async fn key_rotation_without_outage_and_retention() {
    let tmp = tempfile::tempdir().unwrap();
    let p = new_store(tmp.path(), "store.example", vec![4]);
    let out = out_dir(tmp.path());
    let build = tmp.path().join("build");
    write(&build, "a.txt", b"one");
    add_item(&p, "de.test.k", "app", None);
    release::run(
        &p,
        &release_opts("de.test.k", "1", "linux", "x64", &build),
        &mut pw(),
    )
    .unwrap();
    publish(&p, &out);
    let mut c = Client::connect(&out, p.server_id().unwrap(), SystemClock).await;
    c.refresh().await.unwrap();
    let old_head = c.manifest("de.test.k", Os::Linux, Arch::X64).await;

    for role in ["timestamp", "snapshot", "targets"] {
        let r = keys::rotate(&p, role, &mut pw()).unwrap();
        assert_ne!(r.old, r.new);
        publish(&p, &out);
        // Client with an old state: fetches the new root, verifies with the new keys.
        c.refresh().await.unwrap_or_else(|e| panic!("{role}: {e}"));
    }
    assert_eq!(c.root_version, 4);
    let head = c.manifest("de.test.k", Os::Linux, Arch::X64).await;
    assert_eq!((head.seq, head.size), (old_head.seq, old_head.size));
    let rep = inspect::run(
        &DirFetcher::new(ORIGIN, &out),
        ORIGIN,
        SystemClock,
        &VerifyOptions::default(),
    )
    .await
    .unwrap();
    assert!(rep.errors.is_empty(), "{}", rep.render());
    assert_eq!(rep.root.unwrap().0, 4);

    // Retention: old snapshot files stay, even with --prune (still valid).
    let before = tree(&out).len();
    let r = publish::run(
        &p,
        &out,
        PublishOptions {
            prune: true,
            force_snapshot: false,
            look: true,
        },
        &mut pw(),
    )
    .unwrap();
    assert_eq!(r.pruned, 0);
    assert!(tree(&out).len() >= before);
}

#[tokio::test]
async fn bundle_roundtrip_and_age() {
    let tmp = tempfile::tempdir().unwrap();
    let p = new_store(tmp.path(), "store.example", vec![4, 2]);
    let out = out_dir(tmp.path());
    let build = tmp.path().join("build");
    write(&build, "x/y.bin", &noise(90_000, 9));
    add_item(&p, "de.test.b", "app", None);
    add_item(&p, "de.test.c", "app", None);
    release::run(
        &p,
        &release_opts("de.test.b", "1", "linux", "x64", &build),
        &mut pw(),
    )
    .unwrap();
    write(&build, "x/y.bin", &noise(90_000, 10));
    release::run(
        &p,
        &release_opts("de.test.b", "2", "linux", "x64", &build),
        &mut pw(),
    )
    .unwrap();
    release::run(
        &p,
        &release_opts("de.test.c", "1", "linux", "x64", &build),
        &mut pw(),
    )
    .unwrap();
    publish(&p, &out);

    let file = tmp.path().join("b.fsipbundle");
    let opts = bundle::BundleOptions {
        items: vec![fsip_protocol::ItemId::new("de.test.b")],
        all_releases: false,
    };
    let r = bundle::create(&out, &file, &opts).await.unwrap();
    assert_eq!(r.items, vec!["de.test.b"]);
    let rep = bundle::verify(&file, None, UtcTime::now_system())
        .await
        .unwrap();
    assert!(rep.errors.is_empty(), "{}", rep.render());
    assert_eq!(rep.manifests, 1, "only the newest release");
    // Too old (policy 90 days).
    let old = UtcTime::from_unix(days(100)).unwrap();
    let rep = bundle::verify(&file, None, old).await.unwrap();
    assert!(rep.errors.iter().any(|e| e.contains("days old")));
    // The bundle is still valid after the timestamp expires (the creation time counts).
    let rep = bundle::verify(&file, None, UtcTime::from_unix(days(20)).unwrap())
        .await
        .unwrap();
    assert!(rep.errors.is_empty(), "{}", rep.render());

    // Tampered chunk in the bundle (CRC and hash do not match).
    let mut bytes = std::fs::read(&file).unwrap();
    let pos = bytes.windows(7).position(|w| w == b"chunks/").unwrap() + 7 + 64 + 10;
    bytes[pos] ^= 1;
    std::fs::write(&file, &bytes).unwrap();
    assert!(
        bundle::verify(&file, None, UtcTime::now_system())
            .await
            .is_err()
    );
}

#[test]
fn http_serve_and_verify_over_http() {
    let tmp = tempfile::tempdir().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let origin = format!("127.0.0.1:{port}");
    let p = new_store(tmp.path(), &origin, vec![4]);
    let out = out_dir(tmp.path());
    let build = tmp.path().join("build");
    write(&build, "a.txt", b"hallo");
    add_item(&p, "de.test.http", "app", None);
    release::run(
        &p,
        &release_opts("de.test.http", "1", "linux", "x64", &build),
        &mut pw(),
    )
    .unwrap();
    publish(&p, &out);

    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let s2 = stop.clone();
    let dir = out.clone();
    let th = std::thread::spawn(move || fsip_cli::serve::serve(listener, dir, s2));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let fetcher = fsip_delivery::http::ReqwestFetcher::new("fsip-cli-test/0.1").unwrap();
    let url = format!("http://{origin}");
    let rep = rt
        .block_on(inspect::run(
            &fetcher,
            &url,
            SystemClock,
            &VerifyOptions {
                expected_server_id: Some(p.server_id().unwrap()),
                check_chunks: true,
                partial: false,
                known_chunks: None,
            },
        ))
        .unwrap();
    assert!(rep.errors.is_empty(), "{}", rep.render());
    assert_eq!(rep.manifests, 1);

    // ETag/304 and Cache-Control over a raw connection.
    use std::io::{Read, Write};
    let get = |extra: &str| {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            s,
            "GET /fsip/pub/timestamp.json HTTP/1.1\r\nHost: x\r\n{extra}\r\n"
        )
        .unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        resp
    };
    let first = get("");
    assert!(first.starts_with("HTTP/1.1 200"));
    assert!(first.contains("Cache-Control: public, max-age=60"));
    let etag = first
        .lines()
        .find_map(|l| l.strip_prefix("ETag: "))
        .unwrap()
        .to_owned();
    assert!(get(&format!("If-None-Match: {etag}\r\n")).starts_with("HTTP/1.1 304"));
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    th.join().unwrap().unwrap();
}

#[test]
fn manifest_parts_follow_buckets() {
    let tmp = tempfile::tempdir().unwrap();
    let p = new_store(tmp.path(), "store.example", vec![]);
    let build = tmp.path().join("build");
    for i in 0..20 {
        write(
            &build,
            &format!("f{i}.txt"),
            format!("datei {i}").as_bytes(),
        );
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink("f1.txt", build.join("link")).unwrap();
    add_item(&p, "de.test.parts", "app", None);
    let r = release::run(
        &p,
        &release_opts("de.test.parts", "1", "linux", "x64", &build),
        &mut pw(),
    )
    .unwrap();
    let head_bytes = std::fs::read(p.manifest_path(&r.manifest)).unwrap();
    let head: fsip_protocol::ReleaseManifest = serde_json::from_slice(
        &fsip_protocol::Envelope::from_slice(&head_bytes)
            .unwrap()
            .payload_bytes()
            .unwrap(),
    )
    .unwrap();
    assert!(head.parts.len() > 5);
    for part in &head.parts {
        let mp: fsip_protocol::ManifestPart =
            serde_json::from_slice(&std::fs::read(p.manifest_path(&part.hash)).unwrap()).unwrap();
        mp.validate_bucket(part.bucket).unwrap();
        for e in &mp.files {
            if let OpenTagged::Known(KnownEntry::Symlink { target, .. }) = e {
                assert_eq!(target, "f1.txt");
            }
        }
    }
    // A symlink pointing outside is rejected.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../../etc/passwd", build.join("evil")).unwrap();
        let o = release_opts("de.test.parts", "2", "linux", "x64", &build);
        assert!(release::run(&p, &o, &mut pw()).is_err());
    }
}
