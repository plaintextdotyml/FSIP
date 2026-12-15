//! All examples from `schemas/examples` must be readable; where useful with a
//! round trip (read → write → read gives the same value).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use fsip_protocol::catalog::CatalogPart;
use fsip_protocol::content::{Feed, SearchIndex, SearchRequest, SearchResponse, Strings};
use fsip_protocol::misc::{ReportRequest, ReportResponse};
use fsip_protocol::orders::{
    OrderConfirmRequest, OrderConfirmResponse, OrderCreateRequest, OrderCreateResponse,
    RedeemRequest,
};
use fsip_protocol::*;
use serde::Serialize;
use serde::de::DeserializeOwned;

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/examples")
}

fn read(name: &str) -> Vec<u8> {
    std::fs::read(examples_dir().join(name)).unwrap()
}

fn roundtrip<T: DeserializeOwned + Serialize + PartialEq + std::fmt::Debug>(bytes: &[u8]) -> T {
    let v: T = serde_json::from_slice(bytes).unwrap();
    let again: T = serde_json::from_slice(&serde_json::to_vec(&v).unwrap()).unwrap();
    assert_eq!(v, again, "round trip changes the value");
    v
}

/// Reads an example by its schema name (file name up to the first dot).
fn check_example(schema: &str, bytes: &[u8]) {
    match schema {
        "attestation" => drop(roundtrip::<Attestation>(bytes)),
        "catalog" => roundtrip::<CatalogPart>(bytes)
            .validate_structure()
            .unwrap(),
        "changes-response" => drop(roundtrip::<ChangesResponse>(bytes)),
        "chunk-grant-request" => drop(roundtrip::<ChunkGrantRequest>(bytes)),
        "chunk-grant-response" => drop(roundtrip::<ChunkGrantResponse>(bytes)),
        "cloud-saves" => drop(roundtrip::<SlotManifest>(bytes)),
        "cloud-saves-list" => drop(roundtrip::<SlotList>(bytes)),
        "dsse-envelope" => {
            let env = roundtrip::<Envelope>(bytes);
            let kind = env.kind().expect("payloadType known");
            let payload = env.payload_bytes().unwrap();
            check_payload(kind, &payload);
        }
        "entitlements" => drop(roundtrip::<EntitlementsHead>(bytes)),
        "entitlements-items" => drop(roundtrip::<EntitlementsItems>(bytes)),
        "event" => drop(roundtrip::<EventData>(bytes)),
        "feeds" => drop(roundtrip::<Feed>(bytes)),
        "fsipbundle-index" => drop(roundtrip::<BundleIndex>(bytes)),
        "health" => {
            let h = roundtrip::<Health>(bytes);
            assert_eq!(h.status, h.worst_service_state());
        }
        "item" => drop(roundtrip::<Item>(bytes)),
        "keys" => drop(roundtrip::<KeysFile>(bytes)),
        "layout" => drop(roundtrip::<Layout>(bytes)),
        "legal" => drop(roundtrip::<Legal>(bytes)),
        "manifest-part" => drop(roundtrip::<ManifestPart>(bytes)),
        "offer" => roundtrip::<Offer>(bytes).validate_structure().unwrap(),
        "order" => drop(roundtrip::<Order>(bytes)),
        "order-confirm-request" => drop(roundtrip::<OrderConfirmRequest>(bytes)),
        "order-confirm-response" => drop(roundtrip::<OrderConfirmResponse>(bytes)),
        "order-create-request" => drop(roundtrip::<OrderCreateRequest>(bytes)),
        "order-create-response" => {
            let r = roundtrip::<OrderCreateResponse>(bytes);
            r.summary.validate_arithmetic().unwrap();
            assert!(
                OrderCreateResponse::verify_digest_from_raw(bytes).unwrap(),
                "summary_digest"
            );
        }
        "problem" => assert!(roundtrip::<Problem>(bytes).status_matches_code()),
        "redeem-request" => drop(roundtrip::<RedeemRequest>(bytes)),
        "release-manifest" => roundtrip::<ReleaseManifest>(bytes)
            .validate_structure()
            .unwrap(),
        "releases" => roundtrip::<ReleaseList>(bytes)
            .validate_structure()
            .unwrap(),
        "report-request" => drop(roundtrip::<ReportRequest>(bytes)),
        "report-response" => drop(roundtrip::<ReportResponse>(bytes)),
        "root" => roundtrip::<Root>(bytes).validate_structure().unwrap(),
        "search-index" => drop(roundtrip::<SearchIndex>(bytes)),
        "search-request" => drop(roundtrip::<SearchRequest>(bytes)),
        "search-response" => drop(roundtrip::<SearchResponse>(bytes)),
        "server-manifest" => drop(roundtrip::<ServerManifest>(bytes)),
        "session" => drop(roundtrip::<Session>(bytes)),
        "snapshot" => roundtrip::<Snapshot>(bytes).validate_structure().unwrap(),
        "snapshot-delta" => roundtrip::<SnapshotDelta>(bytes)
            .validate_structure()
            .unwrap(),
        "snapshot-node" => drop(roundtrip::<SnapshotNode>(bytes)),
        "strings" => drop(roundtrip::<Strings>(bytes)),
        "timestamp" => drop(roundtrip::<Timestamp>(bytes)),
        "markets" => {
            let m = roundtrip::<fsip_protocol::markets::MarketsBlock>(bytes);
            assert!(fsip_protocol::markets::validate_rules(&m).is_empty());
        }
        "subscriptions" => drop(roundtrip::<fsip_protocol::orders::SubscriptionList>(bytes)),
        "subscription-cancel-request" => {
            drop(roundtrip::<fsip_protocol::orders::CancelRequest>(bytes))
        }
        "subscription-cancel-response" => {
            drop(roundtrip::<fsip_protocol::orders::CancelReceipt>(bytes))
        }
        "withdraw-response" => drop(roundtrip::<fsip_protocol::orders::WithdrawReceipt>(bytes)),
        other => panic!("no type for example schema '{other}'; please add one"),
    }
}

fn check_payload(kind: PayloadKind, payload: &[u8]) {
    let schema = match kind {
        PayloadKind::Server => "server-manifest",
        PayloadKind::Root => "root",
        PayloadKind::Timestamp => "timestamp",
        PayloadKind::Snapshot => "snapshot",
        PayloadKind::Catalog => "catalog",
        PayloadKind::Item => "item",
        PayloadKind::Releases => "releases",
        PayloadKind::Manifest => "release-manifest",
        PayloadKind::Layout => "layout",
        PayloadKind::Strings => "strings",
        PayloadKind::SearchIndex => "search-index",
        PayloadKind::Entitlements => "entitlements",
        PayloadKind::Keys => "keys",
        PayloadKind::Attestation => "attestation",
        _ => panic!("unknown kind"),
    };
    check_example(schema, payload);
}

#[test]
fn all_examples_deserialize() {
    let mut count = 0;
    let mut entries: Vec<_> = std::fs::read_dir(examples_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let schema = name.split('.').next().unwrap().to_owned();
        let bytes = std::fs::read(&path).unwrap();
        let res = std::panic::catch_unwind(|| check_example(&schema, &bytes));
        assert!(res.is_ok(), "example {name} failed");
        count += 1;
    }
    assert!(count >= 59, "too few examples found: {count}");
}

#[test]
fn hash_bindings_between_examples() {
    let snap: Snapshot = serde_json::from_slice(&read("snapshot.spec.json")).unwrap();
    let nodes = snap.nodes.unwrap();
    assert!(nodes[0].matches(&read("snapshot-node.zwischen.spec.json")));
    let inner: SnapshotNode =
        serde_json::from_slice(&read("snapshot-node.zwischen.spec.json")).unwrap();
    let SnapshotNode::Inner { nodes: inner } = inner else {
        panic!("no intermediate node")
    };
    assert!(inner[0].matches(&read("snapshot-node.blatt.spec.json")));
    assert!(
        snap.deltas[0]
            .hash
            .matches(&read("snapshot-delta.spec.json"))
    );

    let rel: ReleaseList = serde_json::from_slice(&read("releases.spec.json")).unwrap();
    assert!(
        rel.releases[0].targets[0]
            .manifest
            .matches(&read("release-manifest.spec.json"))
    );
    let head: ReleaseManifest =
        serde_json::from_slice(&read("release-manifest.spec.json")).unwrap();
    for (part_file, part_ref) in ["manifest-part.spec.json", "manifest-part.symlink.spec.json"]
        .iter()
        .zip(&head.parts)
    {
        let bytes = read(part_file);
        assert!(part_ref.hash.matches(&bytes), "{part_file}");
        let part: ManifestPart = serde_json::from_slice(&bytes).unwrap();
        part.validate_bucket(part_ref.bucket).unwrap();
    }

    let ent: EntitlementsHead = serde_json::from_slice(&read("entitlements.spec.json")).unwrap();
    assert!(
        ent.items_hash
            .matches(&read("entitlements-items.spec.json"))
    );
}

#[test]
fn unknown_values_are_tolerated() {
    let item = r#"{"id":"x.y","kind":"x-company-vr","name":"N","summary":"S",
        "icon":"sha256:0000000000000000000000000000000000000000000000000000000000000000",
        "access":"x-company-sub","publisher":"P","developer":"D",
        "description":[{"type":"x-company-carousel","images":[]},{"type":"paragraph","text":"T"}],
        "new_field": {"a": 1}}"#;
    let item: Item = serde_json::from_str(item).unwrap();
    assert!(!item.entry.kind.is_known());
    assert_eq!(
        item.description[0].unknown_tag(),
        Some("x-company-carousel")
    );
    assert!(item.description[1].known().is_some());

    let step: InstallStep = serde_json::from_str(r#"{"type":"x-company-service","a":1}"#).unwrap();
    assert!(step.known().is_none());
}

#[test]
fn forbidden_manifest_content_is_detected() {
    let mut head: ReleaseManifest =
        serde_json::from_slice(&read("release-manifest.schritte.konstruiert.json")).unwrap();
    head.validate_structure().unwrap();
    let mut bad = head.clone();
    bad.install_steps.as_mut().unwrap().push(
        KnownStep::EnvVar {
            name: "PATH".into(),
            value: "x".into(),
            component: None,
        }
        .into(),
    );
    assert!(bad.validate_structure().is_err());
    let mut bad = head.clone();
    bad.install_steps.as_mut().unwrap().push(
        KnownStep::FileAssociation {
            extension: ".EXE".into(),
            launch: "default".into(),
            mime_type: None,
            label: None,
            component: None,
        }
        .into(),
    );
    assert!(bad.validate_structure().is_err());
    head.parts.push(head.parts[0]);
    assert!(head.validate_structure().is_err());
}

#[test]
fn auth_registration_flag() {
    let mut m: ServerManifest =
        serde_json::from_slice(&read("server-manifest.auth.konstruiert.json")).unwrap();
    let auth = m.auth.as_mut().unwrap();
    assert!(!auth.offers_registration());
    auth.registration = Some(true);
    let again: ServerManifest = serde_json::from_slice(&serde_json::to_vec(&m).unwrap()).unwrap();
    assert!(again.auth.unwrap().offers_registration());
}

#[test]
fn entitlements_2027_01_with_end_of_right() {
    use fsip_protocol::{EndedReason, EntitlementsItems, Grant, OnRevoke};
    let list: EntitlementsItems =
        serde_json::from_slice(&read("entitlements-items.2027-01.json")).unwrap();
    list.validate().unwrap();
    let ended = &list.items[2];
    assert!(!ended.is_active());
    assert_eq!(ended.ended_reason, Some(EndedReason::Refunded));
    assert_eq!(list.items[0].on_revoke_effective(), OnRevoke::Remove);
    // The spec version with `run` and `lock` stays readable: `run` is ignored,
    // `lock` counts as `keep`.
    let old: EntitlementsItems =
        serde_json::from_slice(&read("entitlements-items.spec.json")).unwrap();
    assert!(old.items[0].has(&Grant::Download));
    assert_eq!(old.items[0].on_revoke_effective(), OnRevoke::Keep);
}
