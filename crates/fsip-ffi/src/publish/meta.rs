//! Build metadata: root, timestamp, snapshot tree, deltas. Signing is done with
//! `fsip_sign`; every function checks the structure rules before output.

use std::collections::BTreeMap;
use std::ffi::c_char;

use fsip_protocol::{
    Delegation, DeltaRef, FileMap, FileRef, ItemId, KeyId, PublicKeyEntry, RoleKeys, Roles, Root,
    Sha256Hash, Snapshot, SnapshotDelta, Timestamp, UtcTime,
};
use serde::Deserialize;

use crate::client::trust::public_key_b64;
use crate::common::from_json;
use crate::handle::{self, impl_handle};
use crate::mem::{self, FsipBuffer};
use crate::status::{self, FfiError, FfiResult, FsipStatus};

/// Longest allowed validity (10 years).
const MAX_EXPIRY_SECS: i64 = 10 * 366 * 86_400;

fn expiry(secs: i64) -> FfiResult<UtcTime> {
    if secs <= 0 || secs > MAX_EXPIRY_SECS {
        return Err(FfiError::arg("validity: 1 s to 10 years"));
    }
    Ok(UtcTime::now_system().plus_seconds(secs))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleSpec {
    keys: Vec<String>,
    threshold: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RolesSpec {
    root: RoleSpec,
    targets: RoleSpec,
    snapshot: RoleSpec,
    timestamp: RoleSpec,
    #[serde(default)]
    entitlements: Option<RoleSpec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DelegationSpec {
    name: String,
    keys: Vec<String>,
    threshold: u32,
    items: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RootSpec {
    version: u64,
    expires_in_secs: i64,
    origins: Vec<String>,
    roles: RolesSpec,
    #[serde(default)]
    delegations: Vec<DelegationSpec>,
}

fn role(r: &RoleSpec, keys: &mut BTreeMap<KeyId, PublicKeyEntry>) -> FfiResult<RoleKeys> {
    let mut ids = Vec::with_capacity(r.keys.len());
    for k in &r.keys {
        let pk = public_key_b64(k)?;
        let id = pk.id();
        keys.insert(id, PublicKeyEntry::ed25519(&pk.to_bytes()));
        ids.push(id);
    }
    if r.threshold == 0 || r.threshold as usize > ids.len() {
        return Err(FfiError::arg("threshold: 1 to number of keys"));
    }
    Ok(RoleKeys {
        keyids: ids,
        threshold: r.threshold,
    })
}

/// Builds a root payload from a description (JSON):
/// `{"version", "expires_in_secs", "origins": ["store.example"], "roles": {"root":
/// {"keys": ["<base64>"], "threshold": 2}, "targets": …, "snapshot": …, "timestamp": …,
/// "entitlements": …}, "delegations": [{"name", "keys", "threshold", "items"}]}`.
/// Public keys from `fsip_keypair_public`. Writes the payload (to be
/// signed with `fsip_sign("root", …)` by the root keys).
///
/// # Safety
/// Pointers as documented; free `out_payload`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_root_build(
    spec_json: *const c_char,
    out_payload: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_payload) };
    status::run(|| {
        // SAFETY: see function docs.
        let s = unsafe { mem::string(spec_json, "spec_json") }?;
        let spec: RootSpec = from_json(s, "spec_json")?;
        if spec.version == 0 {
            return Err(FfiError::arg("version starts at 1"));
        }
        if spec.origins.is_empty() {
            return Err(FfiError::arg("at least one origin"));
        }
        let mut keys = BTreeMap::new();
        let roles = Roles {
            root: role(&spec.roles.root, &mut keys)?,
            targets: role(&spec.roles.targets, &mut keys)?,
            snapshot: role(&spec.roles.snapshot, &mut keys)?,
            timestamp: role(&spec.roles.timestamp, &mut keys)?,
            entitlements: spec
                .roles
                .entitlements
                .as_ref()
                .map(|r| role(r, &mut keys))
                .transpose()?,
        };
        let mut delegations = Vec::new();
        for d in &spec.delegations {
            let r = role(
                &RoleSpec {
                    keys: d.keys.clone(),
                    threshold: d.threshold,
                },
                &mut keys,
            )?;
            delegations.push(Delegation {
                name: d.name.clone(),
                keyids: r.keyids,
                threshold: r.threshold,
                items: d.items.iter().map(|i| ItemId::new(i.as_str())).collect(),
            });
        }
        let root = Root {
            version: spec.version,
            expires: expiry(spec.expires_in_secs)?,
            keys,
            roles,
            delegations,
            origins: spec.origins,
        };
        root.validate_structure()?;
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_payload, serde_json::to_vec(&root)?) }
    })
}

/// Builds a timestamp payload pointing to the signed snapshot root
/// `snapshot_file` (hash of the file, version from its payload).
///
/// # Safety
/// Pointers as documented; free `out_payload`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_timestamp_build(
    version: u64,
    expires_in_secs: i64,
    snapshot_file: *const u8,
    len: usize,
    out_payload: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_payload) };
    status::run(|| {
        // SAFETY: see function docs.
        let f = unsafe { mem::bytes(snapshot_file, len, "snapshot_file") }?;
        let env = fsip_protocol::Envelope::from_slice(f)?;
        let snap: Snapshot = serde_json::from_slice(&env.payload_bytes()?)?;
        let ts = Timestamp {
            version,
            expires: expiry(expires_in_secs)?,
            server_time: Some(UtcTime::now_system()),
            snapshot: FileRef {
                hash: Sha256Hash::of(f),
                version: snap.version,
            },
            status: None,
            motd: None,
            maintenance: None,
            poll: None,
            root_version: None,
            manifest_version: None,
            realms: None,
            advisory: None,
        };
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_payload, serde_json::to_vec(&ts)?) }
    })
}

pub(crate) struct BuiltSnapshot {
    payload: Vec<u8>,
    nodes: Vec<(Sha256Hash, Vec<u8>)>,
}

/// Built snapshot tree (opaque, immutable, thread-safe).
pub struct FsipSnapshotBuild {
    magic: u64,
    pub(crate) inner: BuiltSnapshot,
}

impl_handle!(FsipSnapshotBuild, BuiltSnapshot, 0x4653_4950_534e_4150);

/// Builds a snapshot root from `files_json` (`{"items/de.x": {"hash", "version"}}`).
/// `n_fanout` = 0: flat list; otherwise a tree with `fanout` (≥ 2 buckets per level,
/// nodes at `{pub}/snapshot-node/<hex>.json`). `deltas_json` (NULL = none):
/// `[{"from", "to", "hash"}]`, newest first. Sign with `fsip_sign("snapshot", …)`.
///
/// # Safety
/// Pointers as documented; free `out` with `fsip_snapshot_build_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_snapshot_build(
    version: u64,
    expires_in_secs: i64,
    files_json: *const c_char,
    fanout: *const u32,
    n_fanout: usize,
    deltas_json: *const c_char,
    out: *mut *mut FsipSnapshotBuild,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        let (fj, dj) = unsafe {
            (
                mem::string(files_json, "files_json")?,
                mem::opt_string(deltas_json, "deltas_json")?,
            )
        };
        if n_fanout > 8 {
            return Err(FfiError::arg("at most 8 levels"));
        }
        let fan: Vec<u32> = if n_fanout == 0 {
            Vec::new()
        } else {
            if fanout.is_null() {
                return Err(FfiError::new(FsipStatus::ErrNull, "fanout is NULL"));
            }
            // SAFETY: n_fanout elements readable.
            unsafe { std::slice::from_raw_parts(fanout, n_fanout) }.to_vec()
        };
        let files: FileMap = from_json(fj, "files_json")?;
        let deltas: Vec<DeltaRef> = dj
            .map(|d| from_json(d, "deltas_json"))
            .transpose()?
            .unwrap_or_default();
        let (snap, nodes) = if fan.is_empty() {
            (
                Snapshot {
                    version,
                    expires: expiry(expires_in_secs)?,
                    fanout: vec![],
                    nodes: None,
                    files: Some(files),
                    deltas,
                    realm: None,
                    space: None,
                    sealed: None,
                },
                Vec::new(),
            )
        } else {
            let t = fsip_delivery::build_tree(&files, &fan)?;
            (
                Snapshot {
                    version,
                    expires: expiry(expires_in_secs)?,
                    fanout: fan,
                    nodes: Some(t.nodes),
                    files: None,
                    deltas,
                    realm: None,
                    space: None,
                    sealed: None,
                },
                t.blobs.into_iter().collect(),
            )
        };
        snap.validate_structure()?;
        let h = FsipSnapshotBuild::new_handle(BuiltSnapshot {
            payload: serde_json::to_vec(&snap)?,
            nodes,
        });
        // SAFETY: see function docs.
        unsafe { handle::write(out, h) }
    })
}

/// Frees a built snapshot and sets `*b` to NULL.
///
/// # Safety
/// `b` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_snapshot_build_free(b: *mut *mut FsipSnapshotBuild) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(b) });
}

/// Root payload (for signing) and number of node files.
///
/// # Safety
/// Pointers as documented; free `out_payload`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_snapshot_build_payload(
    b: *const FsipSnapshotBuild,
    out_payload: *mut FsipBuffer,
    out_node_count: *mut usize,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_payload) };
    status::run(|| {
        // SAFETY: see function docs.
        let s = unsafe { handle::get(b) }?;
        // SAFETY: see function docs.
        unsafe {
            mem::write_out(out_node_count, s.inner.nodes.len(), "out_node_count")?;
            mem::write_buffer(out_payload, s.inner.payload.clone())
        }
    })
}

/// Node file `i`: hash (file name `{pub}/snapshot-node/<hex>.json`) and bytes.
///
/// # Safety
/// Pointers as documented; free the outputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_snapshot_build_node(
    b: *const FsipSnapshotBuild,
    i: usize,
    out_hash: *mut *mut c_char,
    out_bytes: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe {
        mem::reset_string(out_hash);
        mem::reset_buffer(out_bytes);
    }
    status::run(|| {
        // SAFETY: see function docs.
        let s = unsafe { handle::get(b) }?;
        let (h, bytes) = s
            .inner
            .nodes
            .get(i)
            .ok_or_else(|| FfiError::arg(format!("node {i} does not exist")))?;
        // SAFETY: see function docs.
        unsafe {
            mem::write_string(out_hash, h.to_string())?;
            mem::write_buffer(out_bytes, bytes.clone())
        }
    })
}

/// Builds a delta file from state `from` (`old_files_json`) to `to`
/// (`new_files_json`); `to > from`. Writes bytes and hash (for the root's `deltas`
/// and the file name `{pub}/snapshot-delta/<hex>.json`).
///
/// # Safety
/// Pointers as documented; free the outputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_snapshot_delta_build(
    from: u64,
    to: u64,
    old_files_json: *const c_char,
    new_files_json: *const c_char,
    out_bytes: *mut FsipBuffer,
    out_hash: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe {
        mem::reset_buffer(out_bytes);
        mem::reset_string(out_hash);
    }
    status::run(|| {
        // SAFETY: see function docs.
        let (a, b) = unsafe {
            (
                mem::string(old_files_json, "old_files_json")?,
                mem::string(new_files_json, "new_files_json")?,
            )
        };
        let old: FileMap = from_json(a, "old_files_json")?;
        let new: FileMap = from_json(b, "new_files_json")?;
        let mut files: BTreeMap<String, Option<FileRef>> = BTreeMap::new();
        for (k, v) in &new {
            if old.get(k) != Some(v) {
                files.insert(k.clone(), Some(*v));
            }
        }
        for k in old.keys() {
            if !new.contains_key(k) {
                files.insert(k.clone(), None);
            }
        }
        let d = SnapshotDelta { from, to, files };
        d.validate_structure()?;
        let bytes = serde_json::to_vec(&d)?;
        // SAFETY: see function docs.
        unsafe {
            mem::write_string(out_hash, Sha256Hash::of(&bytes).to_string())?;
            mem::write_buffer(out_bytes, bytes)
        }
    })
}
