//! `FsipVerifier`: trust state of a server (spec §4) with a fixed order and
//! rollback protection. Everything it outputs is verified; what it needs (file references,
//! release bindings) it takes only from its own previously verified data.
//!
//! Flow: `new` (root 1 + server ID) → `update_root` (while `root/{n+1}.json`
//! exists) → `verify_server_manifest` → `verify_timestamp` → `verify_snapshot` →
//! `lookup`/`collect`/`sync` → `verify_target` → `verify_release_manifest`.
//! Save the state with `fsip_verifier_export`, later `fsip_verifier_restore`.

use std::collections::BTreeMap;
use std::ffi::c_char;
use std::sync::{Mutex, MutexGuard};

use fsip_delivery::ServerLocations;
use fsip_delivery::tree::{SyncOutcome, collect_all, lookup, sync_via_deltas};
use fsip_protocol::{
    Cnf, EntitlementsHead, FileMap, FileRef, ItemId, PayloadKind, ReleaseList, ServerId, Snapshot,
    Timestamp,
};
use fsip_trust::{
    EntitlementBinding, ReleaseBinding, ServerTrustState, ServerVerifier, SystemClock, TrustedRoot,
};

use super::fetcher::fetcher;
use super::keyring::FsipKeyring;
use super::release::FsipRelease;
use crate::common::{block_on, from_json, parse_server_id};
use crate::handle::{self, impl_handle};
use crate::mem::{self, FsipBuffer};
use crate::status::{self, FfiError, FfiResult, FsipStatus};

pub(crate) struct VerifierState {
    pub(crate) v: ServerVerifier<SystemClock>,
    timestamp: Option<Timestamp>,
    snapshot: Option<Snapshot>,
    refs: FileMap,
    lists: BTreeMap<String, ReleaseList>,
    head: Option<EntitlementsHead>,
}

/// Trust state of a server (opaque). Thread-safe (internally locked).
pub struct FsipVerifier {
    magic: u64,
    pub(crate) inner: Mutex<VerifierState>,
}

impl_handle!(FsipVerifier, Mutex<VerifierState>, 0x4653_4950_5645_5249);

fn new_state(root: TrustedRoot, state: ServerTrustState) -> VerifierState {
    VerifierState {
        v: ServerVerifier::new(root, state, SystemClock),
        timestamp: None,
        snapshot: None,
        refs: FileMap::new(),
        lists: BTreeMap::new(),
        head: None,
    }
}

/// Locks the state of a handle.
///
/// # Safety
/// As for [`handle::get`].
pub(crate) unsafe fn lock<'a>(p: *const FsipVerifier) -> FfiResult<MutexGuard<'a, VerifierState>> {
    // SAFETY: guaranteed by the caller.
    let h = unsafe { handle::get(p) }?;
    h.inner
        .lock()
        .map_err(|_| FfiError::new(FsipStatus::ErrInternal, "lock poisoned"))
}

/// First contact: verifies `root/1.json` against the server ID from an independent source
/// (policy, link, user; otherwise the server manifest's `id` = TOFU).
///
/// # Safety
/// Pointers as documented; free `out` with `fsip_verifier_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_new(
    root1_file: *const u8,
    len: usize,
    server_id: *const c_char,
    out: *mut *mut FsipVerifier,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        let (f, sid) = unsafe {
            (
                mem::bytes(root1_file, len, "root1_file")?,
                mem::string(server_id, "server_id")?,
            )
        };
        let root = TrustedRoot::bootstrap(f, &parse_server_id(sid)?)?;
        let h = FsipVerifier::new_handle(Mutex::new(new_state(root, ServerTrustState::default())));
        // SAFETY: see function docs.
        unsafe { handle::write(out, h) }
    })
}

/// Restores a saved state (`root_payload` and `state_json` from
/// `fsip_verifier_export`). The caller MUST have stored both securely.
///
/// # Safety
/// Pointers as documented; free `out` with `fsip_verifier_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_restore(
    root_payload: *const u8,
    len: usize,
    server_id: *const c_char,
    state_json: *const c_char,
    out: *mut *mut FsipVerifier,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        let (p, sid, st) = unsafe {
            (
                mem::bytes(root_payload, len, "root_payload")?,
                mem::string(server_id, "server_id")?,
                mem::string(state_json, "state_json")?,
            )
        };
        let root = TrustedRoot::from_stored(p, parse_server_id(sid)?)?;
        let state: ServerTrustState = from_json(st, "state_json")?;
        let h = FsipVerifier::new_handle(Mutex::new(new_state(root, state)));
        // SAFETY: see function docs.
        unsafe { handle::write(out, h) }
    })
}

/// Frees the state and sets `*v` to NULL.
///
/// # Safety
/// `v` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_free(v: *mut *mut FsipVerifier) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(v) });
}

/// Saves the state: verified root payload and state (versions, `seq`,
/// `revision`, secured time) as JSON. Store both to detect rollbacks
/// across restarts.
///
/// # Safety
/// Pointers as documented; free the outputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_export(
    v: *const FsipVerifier,
    out_root_payload: *mut FsipBuffer,
    out_state_json: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe {
        mem::reset_buffer(out_root_payload);
        mem::reset_string(out_state_json);
    }
    status::run(|| {
        // SAFETY: see function docs.
        let g = unsafe { lock(v) }?;
        let state = serde_json::to_string(g.v.state())?;
        // SAFETY: see function docs.
        unsafe {
            mem::write_buffer(out_root_payload, g.v.root().payload().to_vec())?;
            mem::write_string(out_state_json, state)
        }
    })
}

/// Server ID and root version.
///
/// # Safety
/// Pointers as documented; free `out_server_id`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_info(
    v: *const FsipVerifier,
    out_server_id: *mut *mut c_char,
    out_root_version: *mut u64,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_server_id) };
    status::run(|| {
        // SAFETY: see function docs.
        let g = unsafe { lock(v) }?;
        // SAFETY: see function docs.
        unsafe {
            mem::write_out(out_root_version, g.v.root().version(), "out_root_version")?;
            mem::write_string(out_server_id, g.v.root().server_id().to_string())
        }
    })
}

/// Root update: `root/{n+1}.json` (version +1, old and new threshold).
/// Call while the server returns the next file; only a 404 ends the chain.
///
/// # Safety
/// Pointers as documented.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_update_root(
    v: *const FsipVerifier,
    next_file: *const u8,
    len: usize,
) -> FsipStatus {
    status::run(|| {
        // SAFETY: see function docs.
        let (mut g, f) = unsafe { (lock(v)?, mem::bytes(next_file, len, "next_file")?) };
        g.v.update_root(f)?;
        Ok(())
    })
}

/// Server manifest: role `targets`, `id` = server ID, `host[:port]` in `origins`
/// (`port` 0 = default port), `version` does not decrease. Writes the payload.
///
/// # Safety
/// Pointers as documented; free `out_payload`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_verify_server_manifest(
    v: *const FsipVerifier,
    file: *const u8,
    len: usize,
    host: *const c_char,
    port: u16,
    out_payload: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_payload) };
    status::run(|| {
        // SAFETY: see function docs.
        let (mut g, f, h) = unsafe {
            (
                lock(v)?,
                mem::bytes(file, len, "file")?,
                mem::string(host, "host")?,
            )
        };
        let m =
            g.v.verify_server_manifest(f, h, (port != 0).then_some(port))?;
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_payload, serde_json::to_vec(&m)?) }
    })
}

/// Timestamp: role `timestamp`, not expired (secured time), version does not
/// decrease. Remembers the timestamp for `fsip_verifier_verify_snapshot`.
///
/// # Safety
/// Pointers as documented; free `out_payload`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_verify_timestamp(
    v: *const FsipVerifier,
    file: *const u8,
    len: usize,
    out_payload: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_payload) };
    status::run(|| {
        // SAFETY: see function docs.
        let (mut g, f) = unsafe { (lock(v)?, mem::bytes(file, len, "file")?) };
        let ts = g.v.verify_timestamp(f)?.timestamp;
        let out = serde_json::to_vec(&ts)?;
        g.timestamp = Some(ts);
        g.snapshot = None;
        g.refs.clear();
        g.lists.clear();
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_payload, out) }
    })
}

/// Snapshot root: hash and version from the last verified timestamp, role
/// `snapshot`, not expired, version does not decrease. Writes the payload.
///
/// # Safety
/// Pointers as documented; free `out_payload`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_verify_snapshot(
    v: *const FsipVerifier,
    file: *const u8,
    len: usize,
    out_payload: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_payload) };
    status::run(|| {
        // SAFETY: see function docs.
        let (mut g, f) = unsafe { (lock(v)?, mem::bytes(file, len, "file")?) };
        let ts = g
            .timestamp
            .clone()
            .ok_or_else(|| FfiError::new(FsipStatus::ErrState, "verify the timestamp first"))?;
        let snap = g.v.verify_snapshot(f, &ts)?;
        g.v.downloads_allowed(&ts, &snap)?;
        let out = serde_json::to_vec(&snap)?;
        g.refs = snap.files.clone().unwrap_or_default();
        g.snapshot = Some(snap);
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_payload, out) }
    })
}

fn snapshot_of(g: &VerifierState) -> FfiResult<Snapshot> {
    g.snapshot
        .clone()
        .ok_or_else(|| FfiError::new(FsipStatus::ErrState, "verify the snapshot first"))
}

/// Looks up a logical name (e.g. `items/de.firma.tool`) in the verified snapshot
/// and writes `{"hash", "version"}`. For trees, nodes are loaded via `fetcher`
/// and checked against their hash (`fetcher`/`loc` may be NULL for flat
/// snapshots). `FSIP_STATUS_ERR_NOT_FOUND` if the name is missing.
///
/// # Safety
/// Pointers as documented; free `out_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_lookup(
    v: *const FsipVerifier,
    fetcher_h: *const super::fetcher::FsipFetcher,
    loc: *const super::discovery::FsipLocations,
    name: *const c_char,
    out_json: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_json) };
    status::run(|| {
        // SAFETY: see function docs.
        let (mut g, n) = unsafe { (lock(v)?, mem::string(name, "name")?) };
        let snap = snapshot_of(&g)?;
        let found = if snap.is_flat() {
            snap.files.as_ref().and_then(|f| f.get(n)).copied()
        } else {
            // SAFETY: see function docs.
            let (f, l) = unsafe { (fetcher(fetcher_h)?, locations(loc)?) };
            block_on(lookup(f, l, &snap, n))??
        };
        let r = found.ok_or_else(|| {
            FfiError::new(FsipStatus::ErrNotFound, format!("{n} not in snapshot"))
        })?;
        g.refs.insert(n.to_owned(), r);
        // SAFETY: see function docs.
        unsafe { mem::write_json(out_json, &r) }
    })
}

/// Addresses of a handle.
///
/// # Safety
/// As for [`handle::get`].
unsafe fn locations<'a>(
    p: *const super::discovery::FsipLocations,
) -> FfiResult<&'a ServerLocations> {
    // SAFETY: guaranteed by the caller.
    Ok(&unsafe { handle::get(p) }?.inner)
}

/// Loads all entries of the verified snapshot (`{"name": {"hash", "version"}}`).
///
/// # Safety
/// Pointers as documented; free `out_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_collect(
    v: *const FsipVerifier,
    fetcher_h: *const super::fetcher::FsipFetcher,
    loc: *const super::discovery::FsipLocations,
    out_json: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_json) };
    status::run(|| {
        // SAFETY: see function docs.
        let mut g = unsafe { lock(v) }?;
        let snap = snapshot_of(&g)?;
        let files = if snap.is_flat() {
            snap.files.clone().unwrap_or_default()
        } else {
            // SAFETY: see function docs.
            let (f, l) = unsafe { (fetcher(fetcher_h)?, locations(loc)?) };
            block_on(collect_all(f, l, &snap))??
        };
        g.refs.extend(files.iter().map(|(k, r)| (k.clone(), *r)));
        // SAFETY: see function docs.
        unsafe { mem::write_json(out_json, &files) }
    })
}

/// Delta sync (spec §6): brings a stored list (`stored_files_json`, at
/// `stored_version`) up to date via the signed, bound deltas of the verified root;
/// without a matching chain the tree is read in full. Writes
/// `{"version", "files", "via": "delta"|"tree"|"current"}`.
///
/// # Safety
/// Pointers as documented; free `out_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_sync(
    v: *const FsipVerifier,
    fetcher_h: *const super::fetcher::FsipFetcher,
    loc: *const super::discovery::FsipLocations,
    stored_files_json: *const c_char,
    stored_version: u64,
    out_json: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_json) };
    status::run(|| {
        // SAFETY: see function docs.
        let (mut g, s, f, l) = unsafe {
            (
                lock(v)?,
                mem::string(stored_files_json, "stored_files_json")?,
                fetcher(fetcher_h)?,
                locations(loc)?,
            )
        };
        let snap = snapshot_of(&g)?;
        let mut files: FileMap = from_json(s, "stored_files_json")?;
        let via = match block_on(sync_via_deltas(f, l, &mut files, stored_version, &snap))?? {
            SyncOutcome::Applied(_) => "delta",
            SyncOutcome::UpToDate => "current",
            SyncOutcome::NeedsTreeWalk => {
                files = if snap.is_flat() {
                    snap.files.clone().unwrap_or_default()
                } else {
                    block_on(collect_all(f, l, &snap))??
                };
                "tree"
            }
        };
        g.refs.extend(files.iter().map(|(k, r)| (k.clone(), *r)));
        let out = serde_json::json!({"version": snap.version, "files": files, "via": via});
        // SAFETY: see function docs.
        unsafe { mem::write_json(out_json, &out) }
    })
}

/// Verifies a `targets` file (`catalog/…`, `items/…`, `releases/…`, `layout/…`,
/// `strings/…`, `search-index`) against its reference from the verified snapshot
/// (call `fsip_verifier_lookup`/`collect`/`sync` first): hash, role, version.
/// The state remembers release lists for `fsip_verifier_verify_release_manifest`.
///
/// # Safety
/// Pointers as documented; free `out_payload`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_verify_target(
    v: *const FsipVerifier,
    name: *const c_char,
    file: *const u8,
    len: usize,
    out_payload: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_payload) };
    status::run(|| {
        // SAFETY: see function docs.
        let (mut g, n, f) = unsafe {
            (
                lock(v)?,
                mem::string(name, "name")?,
                mem::bytes(file, len, "file")?,
            )
        };
        let (_, kind) = fsip_inspect::dir_and_kind(n)
            .ok_or_else(|| FfiError::arg(format!("unknown logical name {n}")))?;
        let fref: FileRef = *g.refs.get(n).ok_or_else(|| {
            FfiError::new(
                FsipStatus::ErrState,
                format!("{n}: no verified reference (call fsip_verifier_lookup first)"),
            )
        })?;
        let value: serde_json::Value = g.v.verify_target(n, f, kind, &fref)?;
        if kind == PayloadKind::Releases {
            let list: ReleaseList = serde_json::from_value(value.clone())?;
            list.validate_structure()?;
            g.lists.insert(list.item.to_string(), list);
        }
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_payload, serde_json::to_vec(&value)?) }
    })
}

fn open_enum<T: serde::de::DeserializeOwned>(s: &str, what: &str) -> FfiResult<T> {
    serde_json::from_value(serde_json::Value::String(s.to_owned()))
        .map_err(|e| FfiError::parse(format!("{what}: {e}")))
}

/// Verifies a release manifest head against the verified release list of `item`
/// (call `fsip_verifier_verify_target("releases/<item>")` first): hash from
/// `targets[].manifest`, role `targets` or delegation, binding `item`/`seq`/
/// target, the channel's `seq` does not decrease, revoked releases are rejected.
/// Returns an `FsipRelease`.
///
/// # Safety
/// Pointers as documented; free `out` with `fsip_release_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_verify_release_manifest(
    v: *const FsipVerifier,
    item: *const c_char,
    seq: u64,
    os: *const c_char,
    arch: *const c_char,
    file: *const u8,
    len: usize,
    out: *mut *mut FsipRelease,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        let (mut g, it, os, arch, f) = unsafe {
            (
                lock(v)?,
                mem::string(item, "item")?,
                mem::string(os, "os")?,
                mem::string(arch, "arch")?,
                mem::bytes(file, len, "file")?,
            )
        };
        let list = g.lists.get(it).cloned().ok_or_else(|| {
            FfiError::new(
                FsipStatus::ErrState,
                format!("no verified release list for {it}"),
            )
        })?;
        if list.is_revoked(seq) {
            return Err(FfiError::new(
                FsipStatus::ErrBinding,
                format!("{it} seq {seq} is revoked"),
            ));
        }
        let rel = list
            .releases
            .iter()
            .find(|r| r.seq == seq)
            .ok_or_else(|| FfiError::new(FsipStatus::ErrNotFound, format!("seq {seq}")))?;
        let os_v = open_enum(os, "os")?;
        let arch_v = open_enum(arch, "arch")?;
        let target = rel
            .targets
            .iter()
            .find(|t| t.os == os_v && t.arch == arch_v)
            .ok_or_else(|| FfiError::new(FsipStatus::ErrNotFound, format!("target {os}/{arch}")))?;
        let binding = ReleaseBinding {
            item: list.item.clone(),
            seq,
            os: os_v,
            arch: arch_v,
            manifest_hash: target.manifest,
        };
        let channel = list.channel_of(rel).unwrap_or("stable").to_owned();
        let m = g.v.verify_release_manifest(f, &binding, &channel)?;
        let server_id = g.v.root().server_id();
        let h = FsipRelease::new_handle(super::release::VerifiedRelease {
            manifest: m.manifest,
            server_id,
        });
        // SAFETY: see function docs.
        unsafe { handle::write(out, h) }
    })
}

fn binding(server_id: ServerId, sub: Option<&str>, jkt: Option<&str>) -> EntitlementBinding {
    EntitlementBinding {
        server_id,
        sub: sub.map(str::to_owned),
        cnf: jkt.map(|j| Cnf {
            jkt: Some(j.to_owned()),
            x5t_s256: None,
        }),
    }
}

/// Entitlements head (spec §8): role `entitlements`, `aud` = this server, `sub`
/// (NULL = adopt on first fetch), `cnf.jkt` = own DPoP key
/// (NULL only without device binding), `revision` does not decrease. Writes the payload.
///
/// # Safety
/// Pointers as documented; free `out_payload`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_verify_entitlements(
    v: *const FsipVerifier,
    file: *const u8,
    len: usize,
    sub: *const c_char,
    cnf_jkt: *const c_char,
    out_payload: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_payload) };
    status::run(|| {
        // SAFETY: see function docs.
        let (mut g, f, s, j) = unsafe {
            (
                lock(v)?,
                mem::bytes(file, len, "file")?,
                mem::opt_string(sub, "sub")?,
                mem::opt_string(cnf_jkt, "cnf_jkt")?,
            )
        };
        let b = binding(g.v.root().server_id(), s, j);
        let head = g.v.verify_entitlements(f, &b)?;
        let out = serde_json::to_vec(&head)?;
        g.head = Some(head);
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_payload, out) }
    })
}

/// Rights list (`{me}/entitlements/items/{hash}`): MUST match `items_hash` of the
/// last verified head. Writes the list.
///
/// # Safety
/// Pointers as documented; free `out_payload`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_verify_entitlement_items(
    v: *const FsipVerifier,
    items: *const u8,
    len: usize,
    out_payload: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_payload) };
    status::run(|| {
        // SAFETY: see function docs.
        let (g, b) = unsafe { (lock(v)?, mem::bytes(items, len, "items")?) };
        let head = g.head.as_ref().ok_or_else(|| {
            FfiError::new(FsipStatus::ErrState, "verify the entitlements head first")
        })?;
        if !head.items_hash.matches(b) {
            return Err(FfiError::new(
                FsipStatus::ErrHash,
                "list does not match items_hash of the head",
            ));
        }
        let parsed: fsip_protocol::EntitlementsItems = serde_json::from_slice(b)?;
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_payload, serde_json::to_vec(&parsed)?) }
    })
}

/// Key file (`{me}/keys/{item}`): role `entitlements`, binding as for the head,
/// item matches. Keys end up only in `keyring` (never as output).
///
/// # Safety
/// Pointers as documented.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_verifier_verify_keys_file(
    v: *const FsipVerifier,
    file: *const u8,
    len: usize,
    item: *const c_char,
    sub: *const c_char,
    cnf_jkt: *const c_char,
    keyring: *const FsipKeyring,
) -> FsipStatus {
    status::run(|| {
        // SAFETY: see function docs.
        let (g, f, it, s, j, kr) = unsafe {
            (
                lock(v)?,
                mem::bytes(file, len, "file")?,
                mem::string(item, "item")?,
                mem::opt_string(sub, "sub")?,
                mem::opt_string(cnf_jkt, "cnf_jkt")?,
                handle::get(keyring)?,
            )
        };
        let b = binding(g.v.root().server_id(), s, j);
        let keys = fsip_trust::verify_keys_file(g.v.root(), f, &ItemId::new(it), &b)?;
        let mut ring = kr
            .inner
            .lock()
            .map_err(|_| FfiError::new(FsipStatus::ErrInternal, "lock poisoned"))?;
        ring.extend_from_keys_file(&keys)?;
        Ok(())
    })
}
