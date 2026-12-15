//! State of the last publication (`state/publish.json`).

use std::collections::{BTreeMap, BTreeSet};

use fsip_protocol::{FileMap, KeyId, Sha256Hash, Snapshot, UtcTime};
use serde::{Deserialize, Serialize};

/// Last signed `targets` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedState {
    /// Version in the snapshot or in the server manifest.
    pub version: u64,
    /// Hash of the served file.
    pub file_hash: Sha256Hash,
}

/// Last published snapshot root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotState {
    /// Content of the root (re-signed on reuse; Ed25519 is
    /// deterministic, the bytes stay the same).
    pub root: Snapshot,
    /// Complete file list.
    pub files: FileMap,
    /// Hash of the root file.
    pub file_hash: Sha256Hash,
    /// Signed with.
    pub signed_by: KeyId,
}

/// Retention (spec §6): which files a snapshot needs and how long it is valid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// Snapshot-Version.
    pub version: u64,
    /// Expiry of the snapshot.
    pub expires: UtcTime,
    /// Relative paths in the output folder.
    pub paths: BTreeSet<String>,
}

/// Complete state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishState {
    /// `targets` files by logical name.
    #[serde(default)]
    pub targets: BTreeMap<String, SignedState>,
    /// Server-Manifest.
    #[serde(default)]
    pub server_manifest: Option<SignedState>,
    /// Snapshot.
    #[serde(default)]
    pub snapshot: Option<SnapshotState>,
    /// Last timestamp version.
    #[serde(default)]
    pub timestamp_version: u64,
    /// Retention.
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
    /// The `members` area (`realms@1`): `targets` files, root version, pointer.
    #[serde(default)]
    pub members: Option<ScopeState>,
    /// Access areas (`spaces@1`) by area ID.
    #[serde(default)]
    pub spaces: BTreeMap<String, ScopeState>,
}

/// State of an area (own versions per logical name).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeState {
    /// `targets` files.
    #[serde(default)]
    pub targets: BTreeMap<String, SignedState>,
    /// Version of the last root.
    pub version: u64,
    /// Pointer to the root (plaintext hash and version).
    pub pointer: Option<fsip_protocol::FileRef>,
    /// File list of the last root.
    #[serde(default)]
    pub files: FileMap,
    /// Expiry of the last published pointer (without renewal by the server
    /// the area then ends).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointer_expires: Option<fsip_protocol::UtcTime>,
    /// Expiry of the root (a limit even with renewal by the server).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_expires: Option<fsip_protocol::UtcTime>,
}
