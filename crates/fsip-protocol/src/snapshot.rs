//! Snapshot tree (spec §6): root, nodes, delta and the `changes` response.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::common::FileRef;
use crate::error::ProtocolError;
use crate::hash::Sha256Hash;
use crate::time::UtcTime;

/// File list: logical name → reference.
pub type FileMap = BTreeMap<String, FileRef>;

/// Signed root `{pub}/snapshot/{hash}.json` (role `snapshot`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SnapshotWire")]
pub struct Snapshot {
    /// Version, MUST NOT decrease.
    pub version: u64,
    /// Expiry.
    pub expires: UtcTime,
    /// Buckets per level; empty = flat list.
    pub fanout: Vec<u32>,
    /// Hashes of the first level (count = `fanout[0]`).
    pub nodes: Option<Vec<Sha256Hash>>,
    /// File list with `fanout: []`.
    pub files: Option<FileMap>,
    /// Delta files to predecessors (spec §13): at most 32, newest first, gapless
    /// chain (`deltas[0].to == version`, `deltas[i].from == deltas[i+1].to`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deltas: Vec<DeltaRef>,
    /// Members area (`realms@1`): always `members`. The public snapshot
    /// does not carry the field.
    pub realm: Option<String>,
    /// Access area (`spaces@1`): area ID. The public snapshot and `members`
    /// do not carry the field.
    pub space: Option<String>,
    /// Only in access areas: logical name → hash of the sealed piece
    /// (`{pub}/sealed/{hash}`).
    pub sealed: Option<BTreeMap<String, Sha256Hash>>,
}

/// Read form of the root: additionally accepts the deprecated `prev` (before spec §13) and
/// converts it into a single `deltas` entry. Only `deltas` is written.
#[derive(Deserialize)]
struct SnapshotWire {
    version: u64,
    expires: UtcTime,
    fanout: Vec<u32>,
    #[serde(default)]
    nodes: Option<Vec<Sha256Hash>>,
    #[serde(default)]
    files: Option<FileMap>,
    #[serde(default)]
    deltas: Vec<DeltaRef>,
    #[serde(default)]
    prev: Option<SnapshotPrev>,
    #[serde(default)]
    realm: Option<String>,
    #[serde(default)]
    space: Option<String>,
    #[serde(default)]
    sealed: Option<BTreeMap<String, Sha256Hash>>,
}

impl From<SnapshotWire> for Snapshot {
    fn from(w: SnapshotWire) -> Self {
        let deltas = match (w.deltas.is_empty(), w.prev) {
            (true, Some(p)) => vec![DeltaRef {
                from: p.version,
                to: w.version,
                hash: p.delta,
            }],
            _ => w.deltas,
        };
        Self {
            version: w.version,
            expires: w.expires,
            fanout: w.fanout,
            nodes: w.nodes,
            files: w.files,
            deltas,
            realm: w.realm,
            space: w.space,
            sealed: w.sealed,
        }
    }
}

/// Entry of the delta list of a snapshot root (spec §13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeltaRef {
    /// Source version.
    pub from: u64,
    /// Target version.
    pub to: u64,
    /// Hash of the delta file `{pub}/snapshot-delta/{hash}.json`.
    pub hash: Sha256Hash,
}

/// Deprecated (before spec §13): reference to the predecessor and the delta file. Only
/// read and taken over into [`Snapshot::deltas`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotPrev {
    /// Version of the predecessor.
    pub version: u64,
    /// Hash of the delta file `{pub}/snapshot-delta/{hash}.json`.
    pub delta: Sha256Hash,
}

impl Snapshot {
    /// Public root without an area.
    pub fn public(version: u64, expires: UtcTime, fanout: Vec<u32>) -> Self {
        Self {
            version,
            expires,
            fanout,
            nodes: None,
            files: None,
            deltas: Vec::new(),
            realm: None,
            space: None,
            sealed: None,
        }
    }

    /// Rules for areas (spec §6): at most one of `realm` and `space`; `realm` only
    /// `members`; an access area is flat and names a piece for every file.
    pub fn validate_scope(&self) -> Result<(), ProtocolError> {
        let inv = |m: &str| Err(ProtocolError::Invalid(m.to_owned()));
        if self.realm.is_some() && self.space.is_some() {
            return inv("snapshot: realm and space at the same time");
        }
        if self
            .realm
            .as_deref()
            .is_some_and(|r| r != crate::spaces::MEMBERS)
        {
            return inv("snapshot: realm only members");
        }
        match &self.space {
            Some(s) => {
                if !crate::spaces::is_space_id(s) {
                    return inv("snapshot: space");
                }
                if !self.is_flat() || !self.deltas.is_empty() {
                    return inv("snapshot: access areas are flat and without deltas");
                }
                let files = self.files.as_ref().map(|f| f.len()).unwrap_or(0);
                if files > crate::spaces::MAX_SPACE_FILES {
                    return inv("snapshot: too many files in the access area");
                }
                let sealed = self.sealed.as_ref();
                let all = self
                    .files
                    .iter()
                    .flatten()
                    .all(|(n, _)| sealed.is_some_and(|m| m.contains_key(n)));
                // Also allowed: sealed objects that files refer to by hash
                // (images, release manifests and their parts).
                let extra_ok = sealed.is_none_or(|m| {
                    m.keys().all(|k| {
                        self.files.as_ref().is_some_and(|f| f.contains_key(k))
                            || k.starts_with("assets/")
                            || k.starts_with("manifests/")
                            || k.starts_with("manifest-parts/")
                    })
                });
                if !all || !extra_ok {
                    return inv("snapshot: sealed does not match files");
                }
            }
            None if self.sealed.is_some() => {
                return inv("snapshot: sealed only in access areas");
            }
            None => {}
        }
        Ok(())
    }

    /// `true` for a flat list (`fanout: []`).
    pub fn is_flat(&self) -> bool {
        self.fanout.is_empty()
    }

    /// Delta chain of this root, newest first (an old `prev` that was read is
    /// already in it as a single entry).
    pub fn delta_refs(&self) -> &[DeltaRef] {
        &self.deltas
    }

    /// Checks the delta list (spec §13): at most 32 entries, newest first, the first
    /// ends at `version`, each connects gaplessly to the next, `from < to`.
    pub fn validate_deltas(&self) -> Result<(), ProtocolError> {
        let inv = |m: String| Err(ProtocolError::Invalid(m));
        if self.deltas.len() > crate::limits::MAX_DELTA_CHAIN {
            return inv(format!(
                "deltas: more than {} entries",
                crate::limits::MAX_DELTA_CHAIN
            ));
        }
        if let Some(first) = self.deltas.first() {
            if first.to != self.version {
                return inv("deltas[0].to must be the root's version".into());
            }
        }
        for d in &self.deltas {
            if d.from >= d.to {
                return inv(format!(
                    "delta {}→{}: from must be smaller than to",
                    d.from, d.to
                ));
            }
        }
        for w in self.deltas.windows(2) {
            if let [a, b] = w {
                if a.from != b.to {
                    return inv(format!(
                        "deltas not gapless: {}→{} follows {}→{}",
                        b.from, b.to, a.from, a.to
                    ));
                }
            }
        }
        Ok(())
    }

    /// Structural rules: flat ⇒ `files` and no `nodes`; otherwise `nodes` with
    /// exactly `fanout[0]` entries and no `files`; every bucket count ≥ 2.
    pub fn validate_structure(&self) -> Result<(), ProtocolError> {
        let inv = |m: &str| Err(ProtocolError::Invalid(m.to_owned()));
        self.validate_deltas()?;
        self.validate_scope()?;
        if self.fanout.iter().any(|f| *f < 2) {
            return inv("fanout: every level needs at least 2 buckets");
        }
        match (self.fanout.first(), &self.nodes, &self.files) {
            (None, None, Some(_)) => Ok(()),
            (None, _, _) => inv("a flat snapshot needs files and no nodes"),
            (Some(n), Some(nodes), None) if nodes.len() == *n as usize => Ok(()),
            (Some(_), Some(_), None) => inv("number of nodes must equal fanout[0]"),
            (Some(_), _, _) => inv("a snapshot tree needs nodes and no files"),
        }
    }
}

/// Node `{pub}/snapshot-node/{hash}.json`: intermediate node or leaf.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SnapshotNode {
    /// Intermediate node.
    Inner {
        /// Hashes of the child nodes.
        nodes: Vec<Sha256Hash>,
    },
    /// Leaf.
    Leaf {
        /// Files in this bucket.
        files: FileMap,
    },
}

/// Delta `{pub}/snapshot-delta/{hash}.json`. `None` = entry removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotDelta {
    /// Source version.
    pub from: u64,
    /// Target version (> `from`).
    pub to: u64,
    /// Changes.
    pub files: BTreeMap<String, Option<FileRef>>,
}

impl SnapshotDelta {
    /// `to > from`.
    pub fn validate_structure(&self) -> Result<(), ProtocolError> {
        if self.to <= self.from {
            return Err(ProtocolError::Invalid(
                "delta: to must be greater than from".into(),
            ));
        }
        Ok(())
    }
}

/// Response of `GET {pub}/changes?since=` (unsigned, spec §6).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangesResponse {
    /// Source version.
    pub since: u64,
    /// Target version.
    pub version: u64,
    /// Changes.
    pub files: BTreeMap<String, Option<FileRef>>,
    /// Complete?
    pub complete: Option<bool>,
}

/// Logical names (spec §6). Only a convention; the spec names them in examples.
pub mod names {
    /// Catalog part `catalog/<n>`.
    pub fn catalog(part: u32) -> String {
        format!("catalog/{part}")
    }
    /// Product page.
    pub fn item(id: &str) -> String {
        format!("items/{id}")
    }
    /// Release list.
    pub fn releases(id: &str) -> String {
        format!("releases/{id}")
    }
    /// Layout.
    pub const LAYOUT: &str = "layout";
    /// Design (`look@1`, spec §6 "Design").
    pub const LOOK: &str = "look/v1";
    /// Search data.
    pub const SEARCH_INDEX: &str = "search-index";
    /// News head (`part` 0) or archive part.
    pub fn news(feed: &str, part: u32) -> String {
        crate::news::news_name(feed, part)
    }
    /// News post.
    pub fn post(feed: &str, post: &str) -> String {
        crate::news::post_name(feed, post)
    }
    /// Translations of one language.
    pub fn strings(lang: &str) -> String {
        format!("strings/{lang}")
    }
}
