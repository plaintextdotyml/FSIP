//! Snapshot tree (spec §6): buckets, nodes, descent, comparison and delta chains.
//!
//! Only the root is signed (verified in `fsip-trust`). Nodes and deltas are
//! bound via their hash and verified here.

use std::collections::{BTreeMap, BTreeSet};

use fsip_protocol::limits::{MAX_DELTA_CHAIN, MAX_SNAPSHOT_NODE_BYTES};
use fsip_protocol::{
    DeltaRef, FileMap, FileRef, Sha256Hash, Snapshot, SnapshotDelta, SnapshotNode,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{DeliveryError, Result, check_hash};
use crate::fetch::{Fetcher, ServerLocations, dirs};

/// Bucket path of a logical name (assumption; the spec does not define the mapping):
///
/// The first 16 bytes of SHA-256(name) are read as a number `v` (big-endian) in
/// mixed radix from the top: level `i` gets
/// `⌊v · fanout[i] / 2^128⌋`, then `v ← v · fanout[i] mod 2^128`.
/// For powers of two this equals the top bits; with `fanout = [256]` the
/// bucket is the first hash byte, as for manifest parts (spec §7).
///
/// ```
/// use fsip_delivery::tree::bucket_path;
/// let p = bucket_path("items/de.firma.tool", &[64, 64]);
/// assert!(p[0] < 64 && p[1] < 64);
/// assert_eq!(bucket_path("x", &[256])[0], fsip_protocol::manifest::file_bucket("x") as u32);
/// ```
pub fn bucket_path(name: &str, fanout: &[u32]) -> Vec<u32> {
    let d = Sha256::digest(name.as_bytes());
    let mut first = [0u8; 16];
    first.copy_from_slice(&d[..16]);
    let mut v = u128::from_be_bytes(first);
    fanout
        .iter()
        .map(|&f| {
            let f = u128::from(f.max(1));
            // v · f = hi · 2^128 + lo, computed with 64-bit halves.
            let (hi, lo) = mul_u128_by_small(v, f);
            v = lo;
            u32::try_from(hi).unwrap_or(u32::MAX)
        })
        .collect()
}

fn mul_u128_by_small(v: u128, f: u128) -> (u128, u128) {
    let v_hi = v >> 64;
    let v_lo = v & u128::from(u64::MAX);
    let lo_prod = v_lo * f; // < 2^64 · 2^32
    let hi_prod = v_hi * f + (lo_prod >> 64);
    let low = (hi_prod << 64) | (lo_prod & u128::from(u64::MAX));
    (hi_prod >> 64, low)
}

/// Verifies and reads a node (≤ 1 MiB, hash).
pub fn verify_node(bytes: &[u8], expected: &Sha256Hash) -> Result<SnapshotNode> {
    if bytes.len() > MAX_SNAPSHOT_NODE_BYTES {
        return Err(DeliveryError::Size {
            what: "snapshot node",
            detail: format!("{} Bytes", bytes.len()),
        });
    }
    check_hash("snapshot node", bytes, expected)?;
    Ok(serde_json::from_slice(bytes).map_err(fsip_protocol::ProtocolError::from)?)
}

/// Verifies and reads a delta file.
pub fn verify_delta(bytes: &[u8], expected: &Sha256Hash) -> Result<SnapshotDelta> {
    check_hash("Snapshot-Delta", bytes, expected)?;
    let d: SnapshotDelta =
        serde_json::from_slice(bytes).map_err(fsip_protocol::ProtocolError::from)?;
    d.validate_structure()?;
    Ok(d)
}

async fn fetch_node<F: Fetcher>(
    f: &F,
    loc: &ServerLocations,
    h: &Sha256Hash,
) -> Result<SnapshotNode> {
    let bytes = f
        .fetch(
            &loc.content(dirs::SNAPSHOT_NODE, h),
            MAX_SNAPSHOT_NODE_BYTES,
        )
        .await?;
    verify_node(&bytes, h)
}

fn get_idx(nodes: &[Sha256Hash], idx: u32, expected_len: u32) -> Result<Sha256Hash> {
    if nodes.len() != expected_len as usize {
        return Err(DeliveryError::Snapshot(format!(
            "node has {} instead of {expected_len} entries",
            nodes.len()
        )));
    }
    nodes
        .get(idx as usize)
        .copied()
        .ok_or_else(|| DeliveryError::Snapshot("bucket outside the node".into()))
}

/// Looks up a logical name in a verified snapshot (descends only along the path).
pub async fn lookup<F: Fetcher>(
    fetcher: &F,
    loc: &ServerLocations,
    root: &Snapshot,
    name: &str,
) -> Result<Option<FileRef>> {
    if root.is_flat() {
        return Ok(root.files.as_ref().and_then(|f| f.get(name)).copied());
    }
    let path = bucket_path(name, &root.fanout);
    let mut nodes = root.nodes.clone().unwrap_or_default();
    for (level, idx) in path.iter().enumerate() {
        let width = root.fanout.get(level).copied().unwrap_or(0);
        let h = get_idx(&nodes, *idx, width)?;
        let node = fetch_node(fetcher, loc, &h).await?;
        let last = level + 1 == root.fanout.len();
        match (node, last) {
            (SnapshotNode::Leaf { files }, true) => return Ok(files.get(name).copied()),
            (SnapshotNode::Inner { nodes: n }, false) => nodes = n,
            _ => {
                return Err(DeliveryError::Snapshot(
                    "node type does not match the level".into(),
                ));
            }
        }
    }
    Err(DeliveryError::Snapshot("tree without leaves".into()))
}

/// Fetches all files of the snapshot (for small trees, tools and tests).
pub async fn collect_all<F: Fetcher>(
    fetcher: &F,
    loc: &ServerLocations,
    root: &Snapshot,
) -> Result<FileMap> {
    if root.is_flat() {
        return Ok(root.files.clone().unwrap_or_default());
    }
    let mut out = FileMap::new();
    let mut frontier: Vec<(usize, Sha256Hash)> =
        root.nodes.iter().flatten().map(|h| (0usize, *h)).collect();
    while let Some((level, h)) = frontier.pop() {
        match fetch_node(fetcher, loc, &h).await? {
            SnapshotNode::Leaf { files } if level + 1 == root.fanout.len() => out.extend(files),
            SnapshotNode::Inner { nodes } if level + 1 < root.fanout.len() => {
                frontier.extend(nodes.into_iter().map(|n| (level + 1, n)));
            }
            _ => {
                return Err(DeliveryError::Snapshot(
                    "node type does not match the level".into(),
                ));
            }
        }
    }
    Ok(out)
}

/// Differences between two file lists.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotDiff {
    /// New.
    pub added: BTreeMap<String, FileRef>,
    /// Changed (new state).
    pub changed: BTreeMap<String, FileRef>,
    /// Removed ("No longer available", spec §6).
    pub removed: BTreeSet<String>,
}

impl SnapshotDiff {
    /// No changes?
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

/// Compares two file lists.
pub fn diff_files(old: &FileMap, new: &FileMap) -> SnapshotDiff {
    let mut d = SnapshotDiff::default();
    for (k, v) in new {
        match old.get(k) {
            None => {
                d.added.insert(k.clone(), *v);
            }
            Some(o) if o != v => {
                d.changed.insert(k.clone(), *v);
            }
            Some(_) => {}
        }
    }
    d.removed = old
        .keys()
        .filter(|k| !new.contains_key(*k))
        .cloned()
        .collect();
    d
}

/// Compares two snapshot trees of the same shape and descends only into buckets
/// whose hash changed (spec §6). Per the spec, old nodes stay fetchable
/// as long as the old snapshot is valid.
pub async fn diff_trees<F: Fetcher>(
    fetcher: &F,
    loc: &ServerLocations,
    old: &Snapshot,
    new: &Snapshot,
) -> Result<SnapshotDiff> {
    if old.fanout != new.fanout || old.is_flat() {
        let a = collect_all(fetcher, loc, old).await?;
        let b = collect_all(fetcher, loc, new).await?;
        return Ok(diff_files(&a, &b));
    }
    let mut diff = SnapshotDiff::default();
    let empty = Vec::new();
    let mut stack: Vec<(usize, Sha256Hash, Sha256Hash)> = old
        .nodes
        .as_ref()
        .unwrap_or(&empty)
        .iter()
        .zip(new.nodes.as_ref().unwrap_or(&empty))
        .filter(|(a, b)| a != b)
        .map(|(a, b)| (0, *a, *b))
        .collect();
    while let Some((level, a, b)) = stack.pop() {
        let na = fetch_node(fetcher, loc, &a).await?;
        let nb = fetch_node(fetcher, loc, &b).await?;
        match (na, nb) {
            (SnapshotNode::Leaf { files: fa }, SnapshotNode::Leaf { files: fb }) => {
                let d = diff_files(&fa, &fb);
                diff.added.extend(d.added);
                diff.changed.extend(d.changed);
                diff.removed.extend(d.removed);
            }
            (SnapshotNode::Inner { nodes: xa }, SnapshotNode::Inner { nodes: xb }) => {
                stack.extend(
                    xa.into_iter()
                        .zip(xb)
                        .filter(|(x, y)| x != y)
                        .map(|(x, y)| (level + 1, x, y)),
                );
            }
            _ => {
                return Err(DeliveryError::Snapshot(
                    "trees have different shapes".into(),
                ));
            }
        }
    }
    Ok(diff)
}

/// Applies a verified delta to a (possibly partial) file list.
/// `delta.from` MUST be the current version. Returns the new version.
pub fn apply_delta(files: &mut FileMap, version: u64, delta: &SnapshotDelta) -> Result<u64> {
    if delta.from != version {
        return Err(DeliveryError::Snapshot(format!(
            "delta from {} does not match state {version}",
            delta.from
        )));
    }
    delta.validate_structure()?;
    for (k, v) in &delta.files {
        match v {
            Some(r) => {
                files.insert(k.clone(), *r);
            }
            None => {
                files.remove(k);
            }
        }
    }
    Ok(delta.to)
}

/// Applies a chain of verified deltas (at most 32, spec §6). Each step is
/// `(expected hash, bytes)`; the hashes MUST come from signed roots.
/// If a step fails, `files` stays unchanged.
pub fn apply_delta_chain(
    files: &mut FileMap,
    version: u64,
    steps: &[(Sha256Hash, Vec<u8>)],
) -> Result<u64> {
    if steps.len() > MAX_DELTA_CHAIN {
        return Err(DeliveryError::Snapshot(format!(
            "delta chain longer than {MAX_DELTA_CHAIN}"
        )));
    }
    let mut work = files.clone();
    let mut v = version;
    for (h, bytes) in steps {
        let d = verify_delta(bytes, h)?;
        v = apply_delta(&mut work, v, &d)?;
    }
    *files = work;
    Ok(v)
}

/// Result of a sync via the delta list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncOutcome {
    /// Delta applied, new state.
    Applied(u64),
    /// Already current.
    UpToDate,
    /// Delta does not fit (state too old): descend the tree ([`diff_trees`], [`lookup`]).
    NeedsTreeWalk,
}

/// Sync via the delta list of the new, verified root (spec §6 step 2, spec §13).
///
/// Looks in `new_root.deltas` (newest first; the old `prev` is read as well) for the
/// entry that starts at `stored_version`, fetches the chain up to the new version,
/// verifies every delta file against its signature-bound hash and applies them
/// all or nothing. Without a matching start: [`SyncOutcome::NeedsTreeWalk`].
pub async fn sync_via_deltas<F: Fetcher>(
    fetcher: &F,
    loc: &ServerLocations,
    files: &mut FileMap,
    stored_version: u64,
    new_root: &Snapshot,
) -> Result<SyncOutcome> {
    if new_root.version == stored_version {
        return Ok(SyncOutcome::UpToDate);
    }
    let refs = new_root.delta_refs();
    if refs.len() > MAX_DELTA_CHAIN {
        return Err(DeliveryError::Snapshot(format!(
            "delta list longer than {MAX_DELTA_CHAIN}"
        )));
    }
    let Some(start) = refs.iter().position(|d| d.from == stored_version) else {
        return Ok(SyncOutcome::NeedsTreeWalk);
    };
    // refs[0..=start] in reverse order = oldest first.
    let chain: Vec<DeltaRef> = refs.iter().take(start + 1).rev().copied().collect();
    let mut steps = Vec::with_capacity(chain.len());
    for d in &chain {
        let bytes = fetcher
            .fetch(
                &loc.content(dirs::SNAPSHOT_DELTA, &d.hash),
                fsip_protocol::limits::DEFAULT_METADATA_LIMIT,
            )
            .await?;
        let parsed = verify_delta(&bytes, &d.hash)?;
        if parsed.from != d.from || parsed.to != d.to {
            return Err(DeliveryError::Snapshot(format!(
                "delta file {}→{} does not match entry {}→{}",
                parsed.from, parsed.to, d.from, d.to
            )));
        }
        steps.push((d.hash, bytes));
    }
    let v = apply_delta_chain(files, stored_version, &steps)?;
    if v != new_root.version {
        return Err(DeliveryError::Snapshot(
            "delta chain does not end at the new root".into(),
        ));
    }
    Ok(SyncOutcome::Applied(v))
}

/// Former name of [`sync_via_deltas`] (reads `deltas` and the old `prev`).
pub async fn sync_via_prev<F: Fetcher>(
    fetcher: &F,
    loc: &ServerLocations,
    files: &mut FileMap,
    stored_version: u64,
    new_root: &Snapshot,
) -> Result<SyncOutcome> {
    sync_via_deltas(fetcher, loc, files, stored_version, new_root).await
}

/// Result of [`build_tree`] (for the packaging tool and server).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuiltTree {
    /// Hashes of the first level (the root's `nodes`).
    pub nodes: Vec<Sha256Hash>,
    /// All node files: hash → bytes (`{pub}/snapshot-node/{hash}.json`).
    pub blobs: BTreeMap<Sha256Hash, Vec<u8>>,
}

/// Builds the snapshot tree for a file list (counterpart of [`lookup`]).
/// Every node MAY be at most 1 MiB; otherwise an error (choose a larger `fanout`).
pub fn build_tree(files: &FileMap, fanout: &[u32]) -> Result<BuiltTree> {
    if fanout.is_empty() || fanout.iter().any(|f| *f < 2) {
        return Err(DeliveryError::Snapshot(
            "fanout needs levels with at least 2 buckets".into(),
        ));
    }
    let mut out = BuiltTree::default();
    let entries: Vec<(Vec<u32>, &String, &FileRef)> = files
        .iter()
        .map(|(k, v)| (bucket_path(k, fanout), k, v))
        .collect();
    out.nodes = build_level(&entries, fanout, 0, &mut out.blobs)?;
    Ok(out)
}

fn build_level(
    entries: &[(Vec<u32>, &String, &FileRef)],
    fanout: &[u32],
    level: usize,
    blobs: &mut BTreeMap<Sha256Hash, Vec<u8>>,
) -> Result<Vec<Sha256Hash>> {
    let width = fanout.get(level).copied().unwrap_or(0);
    let mut hashes = Vec::with_capacity(width as usize);
    for idx in 0..width {
        let sub: Vec<(Vec<u32>, &String, &FileRef)> = entries
            .iter()
            .filter(|(p, _, _)| p.get(level) == Some(&idx))
            .map(|(p, k, v)| (p.clone(), *k, *v))
            .collect();
        let node = if level + 1 == fanout.len() {
            let files: FileMap = sub.iter().map(|(_, k, v)| ((*k).clone(), **v)).collect();
            SnapshotNode::Leaf { files }
        } else {
            SnapshotNode::Inner {
                nodes: build_level(&sub, fanout, level + 1, blobs)?,
            }
        };
        let bytes = serde_json::to_vec(&node).map_err(fsip_protocol::ProtocolError::from)?;
        if bytes.len() > MAX_SNAPSHOT_NODE_BYTES {
            return Err(DeliveryError::Size {
                what: "snapshot node",
                detail: "larger than 1 MiB".into(),
            });
        }
        let h = Sha256Hash::of(&bytes);
        blobs.insert(h, bytes);
        hashes.push(h);
    }
    Ok(hashes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_path_ranges_and_top_bits() {
        for name in ["a", "items/de.firma.tool", "releases/x"] {
            let p = bucket_path(name, &[64, 64, 3]);
            assert!(p[0] < 64 && p[1] < 64 && p[2] < 3);
            let d = Sha256::digest(name.as_bytes());
            assert_eq!(p[0], u32::from(d[0] >> 2), "top 6 bits");
            assert_eq!(
                bucket_path(name, &[256, 256]),
                vec![u32::from(d[0]), u32::from(d[1])]
            );
        }
    }

    #[test]
    fn diff_and_delta() {
        let r = |b: &[u8], v| FileRef {
            hash: Sha256Hash::of(b),
            version: v,
        };
        let old = FileMap::from([("a".into(), r(b"a", 1)), ("b".into(), r(b"b", 1))]);
        let new = FileMap::from([("a".into(), r(b"a2", 2)), ("c".into(), r(b"c", 1))]);
        let d = diff_files(&old, &new);
        assert_eq!(d.added.keys().collect::<Vec<_>>(), vec!["c"]);
        assert_eq!(d.changed.keys().collect::<Vec<_>>(), vec!["a"]);
        assert!(d.removed.contains("b"));

        let delta = SnapshotDelta {
            from: 1,
            to: 2,
            files: BTreeMap::from([
                ("a".into(), Some(r(b"a2", 2))),
                ("b".into(), None),
                ("c".into(), Some(r(b"c", 1))),
            ]),
        };
        let bytes = serde_json::to_vec(&delta).unwrap();
        let mut files = old.clone();
        let v =
            apply_delta_chain(&mut files, 1, &[(Sha256Hash::of(&bytes), bytes.clone())]).unwrap();
        assert_eq!(v, 2);
        assert_eq!(files, new);
        // wrong hash: nothing changed
        let mut files2 = old.clone();
        assert!(
            apply_delta_chain(&mut files2, 1, &[(Sha256Hash::of(b"x"), bytes.clone())]).is_err()
        );
        assert_eq!(files2, old);
        // wrong starting state
        assert!(
            apply_delta_chain(&mut files2, 5, &[(Sha256Hash::of(&bytes), bytes.clone())]).is_err()
        );
        // chain too long
        let many: Vec<_> = (0..33)
            .map(|_| (Sha256Hash::of(&bytes), bytes.clone()))
            .collect();
        assert!(apply_delta_chain(&mut files2, 1, &many).is_err());
    }
}
