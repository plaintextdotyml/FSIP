//! Test helpers (feature `testkit`): a fully signed example server in
//! memory. Meant for tests in `fsip-delivery`, server and client;
//! **not** for production (keys live in memory).

use std::collections::BTreeMap;

use fsip_protocol::{
    Delegation, EntitlementsHead, FileRef, ItemId, PayloadKind, ReleaseManifest, RoleKeys, Roles,
    Root, ServerId, Snapshot, Timestamp, UtcTime,
};
use serde::Serialize;

use crate::keys::KeyPair;
use crate::sign::{SignedFile, server_id_of_root1, sign_json};

/// Fixed "now" for tests: 2026-12-11T10:00:00Z.
pub const NOW_UNIX: i64 = 1_796_983_200;

/// Time relative to [`NOW_UNIX`].
pub fn at(offset_secs: i64) -> UtcTime {
    UtcTime::from_unix(NOW_UNIX + offset_secs).unwrap_or_else(UtcTime::now_system)
}

/// Item delegated to the publisher key.
pub const DELEGATED_ITEM: &str = "de.indie.game";

/// Keys of all roles.
#[derive(Debug)]
pub struct TestKeys {
    /// Three root keys, threshold 2.
    pub root: [KeyPair; 3],
    /// Targets.
    pub targets: KeyPair,
    /// Snapshot.
    pub snapshot: KeyPair,
    /// Timestamp.
    pub timestamp: KeyPair,
    /// Entitlements.
    pub entitlements: KeyPair,
    /// Publisher (delegation for [`DELEGATED_ITEM`]).
    pub publisher: KeyPair,
}

impl TestKeys {
    /// New random keys.
    pub fn generate() -> Self {
        Self {
            root: [
                KeyPair::generate(),
                KeyPair::generate(),
                KeyPair::generate(),
            ],
            targets: KeyPair::generate(),
            snapshot: KeyPair::generate(),
            timestamp: KeyPair::generate(),
            entitlements: KeyPair::generate(),
            publisher: KeyPair::generate(),
        }
    }
}

fn one(k: &KeyPair) -> RoleKeys {
    RoleKeys {
        keyids: vec![k.key_id()],
        threshold: 1,
    }
}

/// Builds a root from keys (root threshold 2 of 3).
pub fn build_root(keys: &TestKeys, version: u64, origins: &[&str]) -> Root {
    let mut map = BTreeMap::new();
    for k in keys.root.iter().chain([
        &keys.targets,
        &keys.snapshot,
        &keys.timestamp,
        &keys.entitlements,
        &keys.publisher,
    ]) {
        map.insert(k.key_id(), k.public_entry());
    }
    Root {
        version,
        expires: at(365 * 86_400),
        keys: map,
        roles: Roles {
            root: RoleKeys {
                keyids: keys.root.iter().map(KeyPair::key_id).collect(),
                threshold: 2,
            },
            targets: one(&keys.targets),
            snapshot: one(&keys.snapshot),
            timestamp: one(&keys.timestamp),
            entitlements: Some(one(&keys.entitlements)),
        },
        delegations: vec![Delegation {
            name: "Indie Studio".into(),
            keyids: vec![keys.publisher.key_id()],
            threshold: 1,
            items: vec![ItemId::new(DELEGATED_ITEM)],
        }],
        origins: origins.iter().map(|s| (*s).to_owned()).collect(),
    }
}

/// A signed example server.
#[derive(Debug)]
pub struct TestServer {
    /// Keys.
    pub keys: TestKeys,
    /// `root/1.json`.
    pub root1: SignedFile,
    /// Server-ID.
    pub server_id: ServerId,
}

impl Default for TestServer {
    fn default() -> Self {
        Self::new()
    }
}

impl TestServer {
    /// New server with `origins = ["store.example"]`.
    pub fn new() -> Self {
        let keys = TestKeys::generate();
        let root = build_root(&keys, 1, &["store.example"]);
        let root1 = Self::sign_root_with(&root, &[&keys.root[0], &keys.root[1]]);
        let server_id = server_id_of_root1(&root1);
        Self {
            keys,
            root1,
            server_id,
        }
    }

    /// Signs a root with arbitrary keys.
    pub fn sign_root_with(root: &Root, signers: &[&KeyPair]) -> SignedFile {
        sign_or_empty(PayloadKind::Root, root, signers)
    }

    /// Timestamp with snapshot reference, expiry relative to now.
    pub fn timestamp(&self, version: u64, snapshot: FileRef, expires_in: i64) -> SignedFile {
        let ts = Timestamp {
            version,
            expires: at(expires_in),
            server_time: Some(at(0)),
            snapshot,
            status: None,
            motd: None,
            maintenance: None,
            poll: None,
            root_version: None,
            manifest_version: None,
            realms: None,
            advisory: None,
        };
        sign_or_empty(PayloadKind::Timestamp, &ts, &[&self.keys.timestamp])
    }

    /// Signs a snapshot root.
    pub fn snapshot(&self, snap: &Snapshot) -> SignedFile {
        sign_or_empty(PayloadKind::Snapshot, snap, &[&self.keys.snapshot])
    }

    /// Signs a `targets` file.
    pub fn target<T: Serialize>(&self, kind: PayloadKind, value: &T) -> SignedFile {
        sign_or_empty(kind, value, &[&self.keys.targets])
    }

    /// Signs a manifest head with `targets` and optionally the publisher.
    pub fn manifest(&self, m: &ReleaseManifest, with_publisher: bool) -> SignedFile {
        if with_publisher {
            sign_or_empty(
                PayloadKind::Manifest,
                m,
                &[&self.keys.targets, &self.keys.publisher],
            )
        } else {
            sign_or_empty(PayloadKind::Manifest, m, &[&self.keys.targets])
        }
    }

    /// Signs an entitlements head.
    pub fn entitlements(&self, head: &EntitlementsHead) -> SignedFile {
        sign_or_empty(PayloadKind::Entitlements, head, &[&self.keys.entitlements])
    }
}

/// Signs; on a serialization error (impossible in tests) an empty file.
pub fn sign_or_empty<T: Serialize>(
    kind: PayloadKind,
    value: &T,
    signers: &[&KeyPair],
) -> SignedFile {
    sign_json(kind, value, signers).unwrap_or_else(|_| SignedFile {
        envelope: fsip_protocol::Envelope {
            payload_type: kind.media_type().into(),
            payload: String::new(),
            signatures: vec![],
        },
        payload: vec![],
        file: vec![],
    })
}

/// Flat snapshot with files.
pub fn flat_snapshot(version: u64, files: BTreeMap<String, FileRef>, expires_in: i64) -> Snapshot {
    Snapshot {
        version,
        expires: at(expires_in),
        fanout: vec![],
        nodes: None,
        files: Some(files),
        deltas: vec![],
        realm: None,
        space: None,
        sealed: None,
    }
}
