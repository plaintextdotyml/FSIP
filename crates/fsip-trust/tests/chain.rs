//! Chain of trust incl. attack cases (client guide §4: old timestamps, foreign server IDs …).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use fsip_protocol::*;
use fsip_trust::testkit::*;
use fsip_trust::*;

fn verifier(s: &TestServer) -> ServerVerifier<FixedClock> {
    let root = TrustedRoot::bootstrap(&s.root1.file, &s.server_id).unwrap();
    ServerVerifier::new(root, ServerTrustState::default(), FixedClock(NOW_UNIX))
}

fn item_ref(s: &TestServer, version: u64) -> (SignedFile, FileRef) {
    let rel = ReleaseList {
        item: ItemId::new("de.company.tool"),
        version,
        default_channel: Some("stable".into()),
        releases: vec![],
        revoked: vec![],
    };
    let f = s.target(PayloadKind::Releases, &rel);
    let r = FileRef {
        hash: f.file_hash(),
        version,
    };
    (f, r)
}

use fsip_trust::sign::SignedFile;

/// Builds timestamp and snapshot for a file list.
fn publish(
    s: &TestServer,
    version: u64,
    files: BTreeMap<String, FileRef>,
) -> (SignedFile, SignedFile) {
    let snap = s.snapshot(&flat_snapshot(version, files, 7 * 86_400));
    let ts = s.timestamp(
        version,
        FileRef {
            hash: snap.file_hash(),
            version,
        },
        86_400,
    );
    (ts, snap)
}

#[test]
fn happy_path_in_fixed_order() {
    let s = TestServer::new();
    let mut v = verifier(&s);
    let (rel_file, rel_ref) = item_ref(&s, 3);
    let (ts, snap) = publish(
        &s,
        10,
        BTreeMap::from([("releases/de.company.tool".to_string(), rel_ref)]),
    );

    let ts = v.verify_timestamp(&ts.file).unwrap();
    let snap = v.verify_snapshot(&snap.file, &ts.timestamp).unwrap();
    let r = snap.files.as_ref().unwrap()["releases/de.company.tool"];
    let list: ReleaseList = v
        .verify_target(
            "releases/de.company.tool",
            &rel_file.file,
            PayloadKind::Releases,
            &r,
        )
        .unwrap();
    assert_eq!(list.version, 3);
    v.downloads_allowed(&ts.timestamp, &snap).unwrap();
    assert_eq!(v.state().timestamp_version, Some(10));
    assert_eq!(v.state().file_versions["releases/de.company.tool"], 3);
}

#[test]
fn bootstrap_rejects_foreign_server_id_and_low_threshold() {
    let s = TestServer::new();
    let other = TestServer::new();
    assert!(matches!(
        TrustedRoot::bootstrap(&s.root1.file, &other.server_id),
        Err(TrustError::ServerIdMismatch { .. })
    ));
    // Only 1 of 2 required root signatures.
    let root = build_root(&s.keys, 1, &["store.example"]);
    let weak = TestServer::sign_root_with(&root, &[&s.keys.root[0]]);
    let id = ServerId::from_root1_payload(&weak.payload);
    assert!(matches!(
        TrustedRoot::bootstrap(&weak.file, &id),
        Err(TrustError::Threshold {
            valid: 1,
            required: 2,
            ..
        })
    ));
    // Signatures from non-root keys do not count.
    let wrong = TestServer::sign_root_with(&root, &[&s.keys.targets, &s.keys.snapshot]);
    let id = ServerId::from_root1_payload(&wrong.payload);
    assert!(matches!(
        TrustedRoot::bootstrap(&wrong.file, &id),
        Err(TrustError::Threshold { valid: 0, .. })
    ));
}

#[test]
fn example_root_with_placeholder_signatures_is_rejected() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../schemas/examples/dsse-envelope.root.konstruiert.json"
    ))
    .unwrap();
    let env = Envelope::from_slice(&bytes).unwrap();
    let id = ServerId::from_root1_payload(&env.payload_bytes().unwrap());
    // Finding: 4 of the 6 example keys are not valid Ed25519 points, the
    // signatures are placeholders (zeros). Both must be rejected.
    let res = TrustedRoot::bootstrap(&bytes, &id);
    assert!(
        matches!(
            res,
            Err(TrustError::InvalidKey(_) | TrustError::Threshold { valid: 0, .. })
        ),
        "{res:?}"
    );
}

#[test]
fn root_rotation_needs_old_and_new_threshold() {
    let s = TestServer::new();
    let r1 = TrustedRoot::bootstrap(&s.root1.file, &s.server_id).unwrap();
    let new_keys = TestKeys::generate();
    let root2 = build_root(&new_keys, 2, &["store.example", "neu.example"]);

    let only_old = TestServer::sign_root_with(&root2, &[&s.keys.root[0], &s.keys.root[1]]);
    assert!(matches!(
        r1.update(&only_old.file),
        Err(TrustError::Threshold { .. })
    ));
    let only_new = TestServer::sign_root_with(&root2, &[&new_keys.root[0], &new_keys.root[1]]);
    assert!(matches!(
        r1.update(&only_new.file),
        Err(TrustError::Threshold { .. })
    ));

    let both = TestServer::sign_root_with(
        &root2,
        &[
            &s.keys.root[0],
            &s.keys.root[2],
            &new_keys.root[1],
            &new_keys.root[2],
        ],
    );
    let r2 = r1.update(&both.file).unwrap();
    assert_eq!(r2.version(), 2);
    assert_eq!(r2.server_id(), s.server_id, "server ID never changes");
    r2.check_origin("neu.example", None).unwrap();

    // Version must increase by exactly 1.
    let root4 = build_root(&new_keys, 4, &["store.example"]);
    let skip = TestServer::sign_root_with(&root4, &[&new_keys.root[0], &new_keys.root[1]]);
    assert!(matches!(
        r2.update(&skip.file),
        Err(TrustError::RootVersion {
            expected: 3,
            found: 4
        })
    ));
    // Replaying the old version.
    assert!(r2.update(&s.root1.file).is_err());
}

#[test]
fn timestamp_rollback_freeze_and_wrong_type() {
    let s = TestServer::new();
    let mut v = verifier(&s);
    let (ts10, _) = publish(&s, 10, BTreeMap::new());
    v.verify_timestamp(&ts10.file).unwrap();

    // Rollback: old version.
    let (ts9, _) = publish(&s, 9, BTreeMap::new());
    assert!(matches!(
        v.verify_timestamp(&ts9.file),
        Err(TrustError::Rollback {
            stored: 10,
            found: 9,
            ..
        })
    ));

    // Freeze: expired timestamp.
    let snap = FileRef {
        hash: Sha256Hash::of(b"x"),
        version: 11,
    };
    let expired = s.timestamp(11, snap, -1);
    assert!(matches!(
        v.verify_timestamp(&expired.file),
        Err(TrustError::Expired {
            what: "timestamp",
            ..
        })
    ));
    assert_eq!(
        v.state().timestamp_version,
        Some(10),
        "a failed check changes nothing"
    );

    // Wrong payloadType: snapshot envelope as timestamp.
    let (_, snap_file) = publish(&s, 12, BTreeMap::new());
    assert!(matches!(
        v.verify_timestamp(&snap_file.file),
        Err(TrustError::PayloadType { .. })
    ));

    // Right type, but signed with the targets key.
    let ts = Timestamp {
        version: 13,
        expires: at(3600),
        server_time: None,
        snapshot: snap,
        status: None,
        motd: None,
        maintenance: None,
        poll: None,
        root_version: None,
        manifest_version: None,
        realms: None,
        advisory: None,
    };
    let forged = sign_or_empty(PayloadKind::Timestamp, &ts, &[&s.keys.targets]);
    assert!(matches!(
        v.verify_timestamp(&forged.file),
        Err(TrustError::Threshold { .. })
    ));
}

#[test]
fn snapshot_must_match_timestamp_and_not_roll_back() {
    let s = TestServer::new();
    let mut v = verifier(&s);
    let (ts, snap) = publish(&s, 5, BTreeMap::new());
    let ts = v.verify_timestamp(&ts.file).unwrap().timestamp;
    // A different snapshot than in the timestamp.
    let (_, other_snap) = publish(
        &s,
        5,
        BTreeMap::from([(
            "x".to_string(),
            FileRef {
                hash: Sha256Hash::of(b"1"),
                version: 1,
            },
        )]),
    );
    assert!(matches!(
        v.verify_snapshot(&other_snap.file, &ts),
        Err(TrustError::HashMismatch { .. })
    ));
    // Spec §13: same hash, but different version in the timestamp.
    let mut ts_wrong_version = ts.clone();
    ts_wrong_version.snapshot.version = 6;
    assert!(matches!(
        v.verify_snapshot(&snap.file, &ts_wrong_version),
        Err(TrustError::Binding(_))
    ));
    v.verify_snapshot(&snap.file, &ts).unwrap();

    // Older but correctly signed snapshot with matching timestamp.
    let (ts_new, _) = publish(&s, 6, BTreeMap::new());
    let ts_new = v.verify_timestamp(&ts_new.file).unwrap().timestamp;
    let old = s.snapshot(&flat_snapshot(4, BTreeMap::new(), 86_400));
    let mut ts_old = ts_new.clone();
    ts_old.snapshot = FileRef {
        hash: old.file_hash(),
        version: 4,
    };
    assert!(matches!(
        v.verify_snapshot(&old.file, &ts_old),
        Err(TrustError::Rollback { .. })
    ));

    // Expired snapshot.
    let exp = s.snapshot(&flat_snapshot(7, BTreeMap::new(), -10));
    let mut ts_exp = ts_new;
    ts_exp.snapshot = FileRef {
        hash: exp.file_hash(),
        version: 7,
    };
    assert!(matches!(
        v.verify_snapshot(&exp.file, &ts_exp),
        Err(TrustError::Expired {
            what: "snapshot",
            ..
        })
    ));
}

#[test]
fn targets_need_hash_signature_and_monotonic_version() {
    let s = TestServer::new();
    let mut v = verifier(&s);
    let (f3, r3) = item_ref(&s, 3);
    let _: ReleaseList = v
        .verify_target("releases/a", &f3.file, PayloadKind::Releases, &r3)
        .unwrap();
    let (f2, r2) = item_ref(&s, 2);
    assert!(matches!(
        v.verify_target::<ReleaseList>("releases/a", &f2.file, PayloadKind::Releases, &r2),
        Err(TrustError::Rollback { .. })
    ));
    // Hash does not match.
    let (f4, mut r4) = item_ref(&s, 4);
    r4.hash = Sha256Hash::of(b"different");
    assert!(
        v.verify_target::<ReleaseList>("releases/a", &f4.file, PayloadKind::Releases, &r4)
            .is_err()
    );
    // Requested as the wrong kind.
    let (f5, r5) = item_ref(&s, 5);
    assert!(matches!(
        v.verify_target::<Item>("items/a", &f5.file, PayloadKind::Item, &r5),
        Err(TrustError::PayloadType { .. })
    ));
    // Signed by the snapshot key.
    let rel = ReleaseList {
        item: ItemId::new("a"),
        version: 6,
        default_channel: None,
        releases: vec![],
        revoked: vec![],
    };
    let forged = sign_or_empty(PayloadKind::Releases, &rel, &[&s.keys.snapshot]);
    let r = FileRef {
        hash: forged.file_hash(),
        version: 6,
    };
    assert!(matches!(
        v.verify_target::<ReleaseList>("releases/a", &forged.file, PayloadKind::Releases, &r),
        Err(TrustError::Threshold { .. })
    ));
}

fn manifest(item: &str, seq: u64) -> ReleaseManifest {
    ReleaseManifest {
        item: ItemId::new(item),
        seq,
        target: PlatformTarget {
            os: Os::Linux,
            arch: Arch::X64,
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
    }
}

fn binding(f: &SignedFile, item: &str, seq: u64) -> ReleaseBinding {
    ReleaseBinding {
        item: ItemId::new(item),
        seq,
        os: Os::Linux,
        arch: Arch::X64,
        manifest_hash: f.file_hash(),
    }
}

#[test]
fn delegation_requires_publisher_and_binding() {
    let s = TestServer::new();
    let mut v = verifier(&s);

    // Without the publisher signature: rejected (a hacked server cannot inject builds).
    let m = manifest(DELEGATED_ITEM, 9);
    let no_pub = s.manifest(&m, false);
    assert!(matches!(
        v.verify_release_manifest(&no_pub.file, &binding(&no_pub, DELEGATED_ITEM, 9), "stable"),
        Err(TrustError::Threshold { .. })
    ));
    let ok = s.manifest(&m, true);
    let vm = v
        .verify_release_manifest(&ok.file, &binding(&ok, DELEGATED_ITEM, 9), "stable")
        .unwrap();
    assert_eq!(vm.publisher.as_deref(), Some("Indie Studio"));

    // Old manifest signed by the publisher under a new number.
    let b = binding(&ok, DELEGATED_ITEM, 10);
    assert!(matches!(
        v.verify_release_manifest(&ok.file, &b, "stable"),
        Err(TrustError::Binding(_))
    ));
    // Wrong target.
    let mut b = binding(&ok, DELEGATED_ITEM, 9);
    b.arch = Arch::Arm64;
    assert!(matches!(
        v.verify_release_manifest(&ok.file, &b, "stable"),
        Err(TrustError::Binding(_))
    ));

    // seq rollback within the channel.
    let m8 = manifest(DELEGATED_ITEM, 8);
    let f8 = s.manifest(&m8, true);
    assert!(matches!(
        v.verify_release_manifest(&f8.file, &binding(&f8, DELEGATED_ITEM, 8), "stable"),
        Err(TrustError::Rollback { .. })
    ));
    // Allowed in another channel.
    v.verify_release_manifest(&f8.file, &binding(&f8, DELEGATED_ITEM, 8), "beta")
        .unwrap();

    // Non-delegated item: targets is enough.
    let free = s.manifest(&manifest("de.company.tool", 1), false);
    assert!(
        v.verify_release_manifest(&free.file, &binding(&free, "de.company.tool", 1), "stable")
            .unwrap()
            .publisher
            .is_none()
    );
}

#[test]
fn server_manifest_origin_and_id() {
    let s = TestServer::new();
    let mut v = verifier(&s);
    let mut m: ServerManifest = serde_json::from_slice(
        &std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../schemas/examples/server-manifest.spec.json"
        ))
        .unwrap(),
    )
    .unwrap();
    m.id = s.server_id;
    m.expires = None;
    let f = s.target(PayloadKind::Server, &m);
    v.verify_server_manifest(&f.file, "store.example", None)
        .unwrap();
    // A foreign domain serves the signed files.
    assert!(matches!(
        v.verify_server_manifest(&f.file, "evil.example", None),
        Err(TrustError::OriginNotAllowed(_))
    ));
    // Foreign server ID in the manifest.
    m.id = TestServer::new().server_id;
    let f = s.target(PayloadKind::Server, &m);
    assert!(matches!(
        v.verify_server_manifest(&f.file, "store.example", None),
        Err(TrustError::ServerIdMismatch { .. })
    ));
}

#[test]
fn entitlements_binding_and_revision() {
    let s = TestServer::new();
    let mut v = verifier(&s);
    let head = |aud: ServerId, sub: &str, jkt: &str, revision: u64| EntitlementsHead {
        aud,
        sub: sub.into(),
        cnf: Some(Cnf {
            jkt: Some(jkt.into()),
            x5t_s256: None,
        }),
        revision,
        issued_at: None,
        expires: at(86_400),
        offline_until: None,
        items_hash: Sha256Hash::of(b"{}"),
        rollout_seed: None,
        notices_seq: None,
    };
    let b = EntitlementBinding {
        server_id: s.server_id,
        sub: Some("anna".into()),
        cnf: Some(Cnf {
            jkt: Some("JKT".into()),
            x5t_s256: None,
        }),
    };
    v.verify_entitlements(
        &s.entitlements(&head(s.server_id, "anna", "JKT", 5)).file,
        &b,
    )
    .unwrap();
    let other = TestServer::new().server_id;
    for bad in [
        head(other, "anna", "JKT", 6),
        head(s.server_id, "bob", "JKT", 6),
        head(s.server_id, "anna", "FOREIGN", 6),
    ] {
        assert!(matches!(
            v.verify_entitlements(&s.entitlements(&bad).file, &b),
            Err(TrustError::Binding(_))
        ));
    }
    assert!(matches!(
        v.verify_entitlements(
            &s.entitlements(&head(s.server_id, "anna", "JKT", 4)).file,
            &b
        ),
        Err(TrustError::Rollback { .. })
    ));
}

#[test]
fn secure_time_resists_clock_rollback_for_expiry() {
    let s = TestServer::new();
    let root = TrustedRoot::bootstrap(&s.root1.file, &s.server_id).unwrap();
    let mut state = ServerTrustState::default();
    // A time 2 days after "now" was seen before.
    state.time.observe(NOW_UNIX + 2 * 86_400);
    let mut v = ServerVerifier::new(root, state, FixedClock(NOW_UNIX));
    // The timestamp is valid for 1 day; with the clock turned back it would be "valid".
    // Its server_time (= now) resets the maximum (spec §4 step 4),
    // so a clock set wrong once does not block permanently.
    let (ts, _) = publish(&s, 1, BTreeMap::new());
    let r = v.verify_timestamp(&ts.file).unwrap();
    assert!(r.time_report.unwrap().local_max_reset);
}
