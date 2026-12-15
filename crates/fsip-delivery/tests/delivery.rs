//! End-to-end delivery without a network (MemoryFetcher).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use fsip_delivery::chunk::EncryptWith;
use fsip_delivery::license::{
    derive_license_kek, normalize_license_key, unwrap_license_keys, wrap_content_key,
};
use fsip_delivery::parts::InstallPlan;
use fsip_delivery::repair::{FileCheck, verify_install};
use fsip_delivery::tree::{self, SyncOutcome};
use fsip_delivery::*;
use fsip_protocol::server_manifest::Endpoints;
use fsip_protocol::*;

fn example(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../schemas/examples")
        .join(name);
    std::fs::read(p).unwrap()
}

fn locations() -> ServerLocations {
    let e: Endpoints = serde_json::from_str(
        r#"{"pub":"/fsip/pub","chunks":["https://cdn1.example/c","https://cdn2.example/c"]}"#,
    )
    .unwrap();
    ServerLocations::new("https://store.example", &e)
}

// ---------------------------------------------------------------- License (spec §8)

#[test]
fn license_test_vector_from_schemas() {
    let head: ReleaseManifest =
        serde_json::from_slice(&example("release-manifest.lizenz.konstruiert.json")).unwrap();
    let wrapped = head.license_wrapped_keys.unwrap();
    // Server ID of the examples (see schemas/README.md).
    let server: ServerId =
        "sha256:4e9ad5ff532e171da475f6b468c4a8e5c8121ed94c6584d66452dc80a816dba6"
            .parse()
            .unwrap();
    let item = ItemId::new("de.indie.game");
    assert_eq!(
        normalize_license_key("abcd-efgh ijkl-mnop"),
        "ABCDEFGHIJKLMNOP"
    );

    let ring = unwrap_license_keys(&wrapped, "abcd-efgh ijkl-mnop", &server, &item).unwrap();
    let expected: Vec<u8> = (0u8..32).collect();
    assert_eq!(
        ring.get("e1").unwrap().as_bytes().as_slice(),
        expected.as_slice()
    );

    // Case does not matter (normalization).
    assert!(unwrap_license_keys(&wrapped, "ABCD EFGH-IJKL MNOP", &server, &item).is_ok());
    // A wrong key and a foreign server ID fail at the GCM tag.
    assert!(matches!(
        unwrap_license_keys(&wrapped, "abcd-efgh-ijkl-mnoq", &server, &item),
        Err(DeliveryError::InvalidLicenseKey)
    ));
    let other: ServerId = ServerId(Sha256Hash::of(b"other server"));
    assert!(matches!(
        unwrap_license_keys(&wrapped, "abcd-efgh ijkl-mnop", &other, &item),
        Err(DeliveryError::InvalidLicenseKey)
    ));
    assert!(matches!(
        unwrap_license_keys(&wrapped, "abcd-efgh ijkl-mnop", &server, &ItemId::new("x")),
        Err(DeliveryError::InvalidLicenseKey)
    ));

    // The packaging tool produces exactly the test vector with a fixed nonce.
    let kek = derive_license_kek("abcd-efgh ijkl-mnop", &server, &item).unwrap();
    let key = ContentKey::from_bytes(expected.try_into().unwrap());
    let nonce: [u8; 12] = core::array::from_fn(|i| i as u8);
    assert_eq!(
        wrap_content_key(&kek, "e1", &key, nonce).unwrap(),
        wrapped[0]
    );
}

// ------------------------------------------------------------ Snapshot (A6)

fn fref(s: &str, v: u64) -> FileRef {
    FileRef {
        hash: Sha256Hash::of(s.as_bytes()),
        version: v,
    }
}

fn host_tree(f: &mut MemoryFetcher, loc: &ServerLocations, built: &tree::BuiltTree) {
    for (h, b) in &built.blobs {
        f.insert(loc.content("snapshot-node", h), b.clone());
    }
}

fn tree_snapshot(version: u64, fanout: Vec<u32>, nodes: Vec<Sha256Hash>) -> Snapshot {
    Snapshot {
        version,
        expires: "2030-01-01T00:00:00Z".parse().unwrap(),
        fanout,
        nodes: Some(nodes),
        files: None,
        deltas: vec![],
        realm: None,
        space: None,
        sealed: None,
    }
}

#[tokio::test]
async fn snapshot_tree_lookup_diff_and_delta() {
    let loc = locations();
    let mut fetcher = MemoryFetcher::new();
    let fanout = vec![4, 4];
    let mut files: FileMap = (0..40)
        .map(|i| (format!("items/de.x.{i}"), fref(&format!("v1-{i}"), 1)))
        .collect();
    let old_tree = build_tree(&files, &fanout).unwrap();
    host_tree(&mut fetcher, &loc, &old_tree);
    let old = tree_snapshot(100, fanout.clone(), old_tree.nodes.clone());

    // Targeted descent: root → intermediate node → leaf = 2 requests.
    let before = fetcher.request_count();
    assert_eq!(
        tree::lookup(&fetcher, &loc, &old, "items/de.x.7")
            .await
            .unwrap(),
        Some(fref("v1-7", 1))
    );
    assert_eq!(fetcher.request_count() - before, 2);
    assert_eq!(
        tree::lookup(&fetcher, &loc, &old, "items/missing")
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        tree::collect_all(&fetcher, &loc, &old).await.unwrap(),
        files
    );

    // New version: one file changed, one removed, one new.
    let mut new_files = files.clone();
    new_files.insert("items/de.x.3".into(), fref("v2-3", 2));
    new_files.remove("items/de.x.5");
    new_files.insert("items/de.neu".into(), fref("neu", 1));
    let new_tree = build_tree(&new_files, &fanout).unwrap();
    host_tree(&mut fetcher, &loc, &new_tree);
    let delta = SnapshotDelta {
        from: 100,
        to: 101,
        files: BTreeMap::from([
            ("items/de.x.3".into(), Some(fref("v2-3", 2))),
            ("items/de.x.5".into(), None),
            ("items/de.neu".into(), Some(fref("neu", 1))),
        ]),
    };
    let delta_bytes = serde_json::to_vec(&delta).unwrap();
    let delta_hash = Sha256Hash::of(&delta_bytes);
    fetcher.insert(loc.content("snapshot-delta", &delta_hash), delta_bytes);
    let mut new = tree_snapshot(101, fanout.clone(), new_tree.nodes.clone());
    new.deltas = vec![DeltaRef {
        from: 100,
        to: 101,
        hash: delta_hash,
    }];

    let diff = tree::diff_trees(&fetcher, &loc, &old, &new).await.unwrap();
    assert_eq!(
        diff.changed.keys().collect::<Vec<_>>(),
        vec!["items/de.x.3"]
    );
    assert_eq!(diff.added.keys().collect::<Vec<_>>(), vec!["items/de.neu"]);
    assert!(diff.removed.contains("items/de.x.5"));

    // Sync via deltas (spec §6 step 2, spec §13).
    assert_eq!(
        tree::sync_via_deltas(&fetcher, &loc, &mut files, 100, &new)
            .await
            .unwrap(),
        SyncOutcome::Applied(101)
    );
    assert_eq!(files, new_files);
    // State too old: tree instead of delta.
    let mut stale = FileMap::new();
    assert_eq!(
        tree::sync_via_deltas(&fetcher, &loc, &mut stale, 90, &new)
            .await
            .unwrap(),
        SyncOutcome::NeedsTreeWalk
    );

    // A swapped node is detected.
    let victim = old_tree.nodes[0];
    fetcher.insert(
        loc.content("snapshot-node", &victim),
        br#"{"nodes":[]}"#.to_vec(),
    );
    assert!(matches!(
        tree::collect_all(&fetcher, &loc, &old).await,
        Err(DeliveryError::HashMismatch { .. })
    ));
}

/// Spec §13: delta list with several entries (newest first) and the old `prev`.
#[tokio::test]
async fn snapshot_delta_list_chain_and_legacy_prev() {
    let loc = locations();
    let mut fetcher = MemoryFetcher::new();
    let mut host = |d: &SnapshotDelta| {
        let b = serde_json::to_vec(d).unwrap();
        let h = Sha256Hash::of(&b);
        fetcher.insert(loc.content("snapshot-delta", &h), b);
        h
    };
    let d1 = SnapshotDelta {
        from: 1,
        to: 2,
        files: BTreeMap::from([("a".into(), Some(fref("a2", 2)))]),
    };
    let d2 = SnapshotDelta {
        from: 2,
        to: 3,
        files: BTreeMap::from([("b".into(), None), ("c".into(), Some(fref("c", 1)))]),
    };
    let (h1, h2) = (host(&d1), host(&d2));
    let root = Snapshot {
        version: 3,
        expires: "2030-01-01T00:00:00Z".parse().unwrap(),
        fanout: vec![],
        nodes: None,
        files: Some(FileMap::new()),
        deltas: vec![
            DeltaRef {
                from: 2,
                to: 3,
                hash: h2,
            },
            DeltaRef {
                from: 1,
                to: 2,
                hash: h1,
            },
        ],
        realm: None,
        space: None,
        sealed: None,
    };
    root.validate_structure().unwrap();
    let base = FileMap::from([("a".into(), fref("a1", 1)), ("b".into(), fref("b", 1))]);
    let expected = FileMap::from([("a".into(), fref("a2", 2)), ("c".into(), fref("c", 1))]);

    // Two steps from version 1, one from version 2.
    let mut files = base.clone();
    assert_eq!(
        tree::sync_via_deltas(&fetcher, &loc, &mut files, 1, &root)
            .await
            .unwrap(),
        SyncOutcome::Applied(3)
    );
    assert_eq!(files, expected);
    let mut from2 = base.clone();
    from2.insert("a".into(), fref("a2", 2));
    tree::sync_via_deltas(&fetcher, &loc, &mut from2, 2, &root)
        .await
        .unwrap();
    assert_eq!(from2, expected);

    // Wrong order or gap: invalid structure.
    let mut bad = root.clone();
    bad.deltas.reverse();
    assert!(bad.validate_structure().is_err());
    bad.deltas = vec![DeltaRef {
        from: 1,
        to: 2,
        hash: h1,
    }];
    assert!(bad.validate_structure().is_err());

    // The old `prev` is read but no longer written.
    let legacy: Snapshot = serde_json::from_str(&format!(
        r#"{{"version":3,"expires":"2030-01-01T00:00:00Z","fanout":[],"files":{{}},
            "prev":{{"version":2,"delta":"{h2}"}}}}"#
    ))
    .unwrap();
    assert_eq!(
        legacy.delta_refs(),
        &[DeltaRef {
            from: 2,
            to: 3,
            hash: h2
        }]
    );
    let written = serde_json::to_string(&legacy).unwrap();
    assert!(!written.contains("prev") && written.contains("deltas"));
    let mut from2 = base.clone();
    from2.insert("a".into(), fref("a2", 2));
    assert_eq!(
        tree::sync_via_deltas(&fetcher, &loc, &mut from2, 2, &legacy)
            .await
            .unwrap(),
        SyncOutcome::Applied(3)
    );
}

#[test]
fn example_snapshot_nodes_and_delta_verify() {
    let snap: Snapshot = serde_json::from_slice(&example("snapshot.spec.json")).unwrap();
    let nodes = snap.nodes.clone().unwrap();
    let inner = tree::verify_node(&example("snapshot-node.zwischen.spec.json"), &nodes[0]).unwrap();
    let SnapshotNode::Inner { nodes: inner } = inner else {
        panic!()
    };
    assert_eq!(inner.len(), 64);
    tree::verify_node(&example("snapshot-node.blatt.spec.json"), &inner[0]).unwrap();
    let d = tree::verify_delta(&example("snapshot-delta.spec.json"), &snap.deltas[0].hash).unwrap();
    let mut files = FileMap::from([("items/de.alt.tool".to_string(), fref("alt", 1))]);
    assert_eq!(tree::apply_delta(&mut files, 8811, &d).unwrap(), 8812);
    assert!(!files.contains_key("items/de.alt.tool"));
}

// ------------------------------------------------ Install a release (spec §7)

struct Release {
    head: ReleaseManifest,
    fetcher: MemoryFetcher,
    keys: ContentKeyring,
    contents: BTreeMap<String, Vec<u8>>,
}

/// Builds a release like a packaging tool: files into chunks, parts per bucket.
fn build_release(files: &[(&str, Vec<u8>, ChunkEncoding)], symlinks: &[(&str, &str)]) -> Release {
    let loc = locations();
    let mut fetcher = MemoryFetcher::new();
    let key = ContentKey::from_bytes([42; 32]);
    let mut keys = ContentKeyring::new();
    keys.insert("k1", key.clone());
    let mut buckets: BTreeMap<u8, Vec<ManifestEntry>> = BTreeMap::new();
    let mut contents = BTreeMap::new();
    let mut size = 0;
    let item = ItemId::new("de.firma.tool");
    for (path, data, enc) in files {
        let mut chunks = Vec::new();
        for piece in data.chunks(1000) {
            let (c, stored) = encode_chunk(
                piece,
                enc.clone(),
                Some(EncryptWith {
                    item: &item,
                    key_id: "k1",
                    key: &key,
                }),
                3,
            )
            .unwrap();
            for url in loc.chunk_urls(&c.hash, None) {
                fetcher.insert(url, stored.clone());
            }
            chunks.push(c);
        }
        size += data.len() as u64;
        contents.insert((*path).to_owned(), data.clone());
        let e = KnownEntry::File {
            path: (*path).into(),
            size: data.len() as u64,
            exec: Some(true),
            chunks,
            component: None,
        };
        buckets
            .entry(manifest::file_bucket(path))
            .or_default()
            .push(e.into());
    }
    for (path, target) in symlinks {
        let e = KnownEntry::Symlink {
            path: (*path).into(),
            target: (*target).into(),
            component: None,
        };
        buckets
            .entry(manifest::file_bucket(path))
            .or_default()
            .push(e.into());
    }
    let mut parts = Vec::new();
    for (bucket, files) in buckets {
        let bytes = serde_json::to_vec(&ManifestPart { files }).unwrap();
        let hash = Sha256Hash::of(&bytes);
        fetcher.insert(loc.content("manifests", &hash), bytes);
        parts.push(PartRef { hash, bucket });
    }
    let head = ReleaseManifest {
        item: item.clone(),
        seq: 1,
        target: PlatformTarget {
            os: Os::Linux,
            arch: Arch::X64,
            min_os: None,
        },
        size,
        parts,
        launch: None,
        save_paths: None,
        install_steps: None,
        target_dir: None,
        license_wrapped_keys: None,
        chunking: None,
        components: None,
        component_groups: None,
        keys: None,
    };
    Release {
        head,
        fetcher,
        keys,
        contents,
    }
}

#[tokio::test]
async fn install_verify_repair_end_to_end() {
    let loc = locations();
    let big: Vec<u8> = (0..5000u32).flat_map(|i| i.to_le_bytes()).collect();
    let mut r = build_release(
        &[
            ("bin/tool", big.clone(), ChunkEncoding::ZstdAes256Gcm),
            (
                "share/readme.txt",
                b"Hallo".to_vec(),
                ChunkEncoding::Identity,
            ),
            ("lib/libx.so.1", vec![7u8; 3000], ChunkEncoding::Zstd),
        ],
        &[("lib/libx.so", "libx.so.1")],
    );
    // The first mirror serves a swapped chunk → the second mirror is used.
    let first_chunk = {
        let parts = load_parts(&r.fetcher, &loc, &r.head).await.unwrap();
        let plan = InstallPlan::from_parts(&r.head, &parts).unwrap();
        plan.files
            .iter()
            .find(|f| f.path.to_string() == "bin/tool")
            .unwrap()
            .chunks[0]
            .clone()
    };
    r.fetcher.insert(
        loc.chunk_urls(&first_chunk.hash, None)[0].clone(),
        b"boese".to_vec(),
    );

    let parts = load_parts(&r.fetcher, &loc, &r.head).await.unwrap();
    let plan = InstallPlan::from_parts(&r.head, &parts).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let staging = Staging::new(dir.path().join("app"));
    let source = ChunkSource::new(&r.fetcher, &loc, &r.keys, &r.head.item);
    let rep = assemble_release(&source, &staging, &plan).await.unwrap();
    assert_eq!((rep.written, rep.symlinks), (3, 1));
    // Resume: the second run skips everything.
    let rep2 = assemble_release(&source, &staging, &plan).await.unwrap();
    assert_eq!(rep2.skipped, 3);
    staging.commit().unwrap();

    let root = staging.install_dir();
    for (p, data) in &r.contents {
        assert_eq!(&std::fs::read(root.join(p)).unwrap(), data, "{p}");
    }
    assert_eq!(
        std::fs::read_link(root.join("lib/libx.so"))
            .unwrap()
            .to_string_lossy(),
        "libx.so.1"
    );
    assert!(verify_install(root, &plan).unwrap().is_clean());

    // Damage: only the broken chunk is refetched.
    let tool = root.join("bin/tool");
    let mut bytes = std::fs::read(&tool).unwrap();
    bytes[2500] ^= 0xff;
    std::fs::write(&tool, &bytes).unwrap();
    let report = verify_install(root, &plan).unwrap();
    assert_eq!(
        report.damaged,
        vec![("bin/tool".to_string(), FileCheck::BadChunks(vec![2]))]
    );
    let f = plan
        .files
        .iter()
        .find(|f| f.path.to_string() == "bin/tool")
        .unwrap();
    let before = r.fetcher.request_count();
    repair_file(&source, &tool, f).await.unwrap();
    assert_eq!(
        r.fetcher.request_count() - before,
        1,
        "only one chunk refetched"
    );
    assert!(verify_install(root, &plan).unwrap().is_clean());
    assert_eq!(std::fs::read(&tool).unwrap(), big);

    // Without a key no access to encrypted items.
    let empty = ContentKeyring::new();
    let no_keys = ChunkSource::new(&r.fetcher, &loc, &empty, &r.head.item);
    let staging2 = Staging::new(dir.path().join("app2"));
    assert!(matches!(
        assemble_release(&no_keys, &staging2, &plan).await,
        Err(DeliveryError::MissingKey(_))
    ));
}

fn plan_for(entries: Vec<ManifestEntry>) -> Result<InstallPlan> {
    let head = ReleaseManifest {
        item: ItemId::new("x"),
        seq: 1,
        target: PlatformTarget {
            os: Os::Any,
            arch: Arch::Any,
            min_os: None,
        },
        size: 0,
        parts: vec![],
        launch: None,
        save_paths: None,
        install_steps: None,
        target_dir: None,
        license_wrapped_keys: None,
        chunking: None,
        components: None,
        component_groups: None,
        keys: None,
    };
    InstallPlan::from_parts(&head, &[ManifestPart { files: entries }])
}

#[test]
fn path_attacks_are_rejected() {
    let file = |p: &str| -> ManifestEntry {
        KnownEntry::File {
            path: p.into(),
            size: 0,
            exec: None,
            chunks: vec![],
            component: None,
        }
        .into()
    };
    let link = |p: &str, t: &str| -> ManifestEntry {
        KnownEntry::Symlink {
            path: p.into(),
            target: t.into(),
            component: None,
        }
        .into()
    };
    for bad in [
        "../evil",
        "a/../../evil",
        "/etc/passwd",
        "C:/Windows/x",
        "C:evil",
        "a\\..\\b",
        "NUL",
        "x/aux.txt",
    ] {
        assert!(
            matches!(plan_for(vec![file(bad)]), Err(DeliveryError::Path(_))),
            "{bad}"
        );
    }
    assert!(matches!(
        plan_for(vec![link("l", "../../etc")]),
        Err(DeliveryError::Path(_))
    ));
    assert!(matches!(
        plan_for(vec![link("l", "/etc")]),
        Err(DeliveryError::Path(_))
    ));
    assert!(matches!(
        plan_for(vec![link("dir", "other"), file("dir/x")]),
        Err(DeliveryError::Path(PathError::ThroughSymlink(_)))
    ));
    assert!(matches!(
        plan_for(vec![file("a"), file("./a")]),
        Err(DeliveryError::Snapshot(_))
    ));
    let unknown: ManifestEntry =
        serde_json::from_str(r#"{"type":"hardlink","path":"a","target":"b"}"#).unwrap();
    assert!(matches!(
        plan_for(vec![unknown]),
        Err(DeliveryError::Unsupported(_))
    ));
    assert!(plan_for(vec![file("ok/datei"), link("ok/l", "datei")]).is_ok());
}

#[test]
fn example_manifest_parts_verify_against_head() {
    let head: ReleaseManifest =
        serde_json::from_slice(&example("release-manifest.spec.json")).unwrap();
    let p1 = verify_part(&example("manifest-part.spec.json"), &head.parts[0]).unwrap();
    let p2 = verify_part(&example("manifest-part.symlink.spec.json"), &head.parts[1]).unwrap();
    assert!(verify_part(&example("manifest-part.spec.json"), &head.parts[1]).is_err());
    // The examples' sizes are incomplete (head size ≠ sum): the plan rejects.
    assert!(matches!(
        InstallPlan::from_parts(&head, &[p1, p2]),
        Err(DeliveryError::Size { .. })
    ));
}
