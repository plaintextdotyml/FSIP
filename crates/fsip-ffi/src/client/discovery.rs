//! Discovery: read the server manifest (before verification) and derive addresses.

use std::ffi::c_char;

use fsip_delivery::ServerLocations;
use fsip_protocol::version::{ClientCapabilities, Compatibility};
use fsip_protocol::{Envelope, ServerManifest};
use serde_json::json;

use crate::common::parse_hash;
use crate::handle::{self, impl_handle};
use crate::mem;
use crate::status::{self, FfiError, FsipStatus};

/// Reads a server manifest **without** signature verification, only to learn `id`,
/// `endpoints` and the version (first contact, spec §4). `file` is the file
/// `/.well-known/fsip.json` (DSSE envelope) or its payload. Writes JSON
/// `{"verified": false, "server_id", "version", "spec_version", "compatible",
/// "missing", "profiles", "name"}`. Verify later with
/// `fsip_verifier_verify_server_manifest`. Status `FSIP_STATUS_ERR_INCOMPATIBLE`
/// if there is no common version (the JSON is still written). Thread-safe.
///
/// # Safety
/// Pointers valid as documented; free `out_json` with `fsip_string_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_server_manifest_inspect(
    file: *const u8,
    len: usize,
    out_json: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_json) };
    status::run(|| {
        // SAFETY: see function docs.
        let p = unsafe { mem::bytes(file, len, "file") }?;
        let payload = match Envelope::from_slice(p) {
            Ok(env) => env.payload_bytes()?,
            Err(_) => p.to_vec(),
        };
        let m: ServerManifest = serde_json::from_slice(&payload)?;
        let compat = m.compatibility(&ClientCapabilities::core_only());
        let (spec, missing, ok) = match &compat {
            Compatibility::Compatible { spec_version } => (Some(*spec_version), vec![], true),
            Compatibility::MissingProfiles(mp) => (None, mp.clone(), false),
            Compatibility::NoCommonVersion => (None, vec![], false),
        };
        let out = json!({
            "verified": false,
            "server_id": m.id.to_string(),
            "version": m.version,
            "spec_version": spec,
            "compatible": ok,
            "missing": missing,
            "profiles": m.profiles,
            "name": m.server.name,
        });
        // SAFETY: see function docs.
        unsafe { mem::write_string(out_json, out.to_string()) }?;
        if compat == Compatibility::NoCommonVersion {
            return Err(FfiError::new(
                FsipStatus::ErrIncompatible,
                "no common version",
            ));
        }
        Ok(())
    })
}

/// Server addresses (opaque, immutable, thread-safe).
pub struct FsipLocations {
    magic: u64,
    pub(crate) inner: ServerLocations,
}

impl_handle!(FsipLocations, ServerLocations, 0x4653_4950_4c4f_4341);

/// Derives the addresses: `origin` (`https://host[:port]`) and the `endpoints` from
/// the server manifest (`manifest` = file or payload; NULL/0 = default paths).
///
/// # Safety
/// Pointers valid as documented; free `out` with `fsip_locations_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_locations_new(
    origin: *const c_char,
    manifest: *const u8,
    manifest_len: usize,
    out: *mut *mut FsipLocations,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        let (o, m) = unsafe {
            (
                mem::string(origin, "origin")?,
                mem::bytes(manifest, manifest_len, "manifest")?,
            )
        };
        if !(o.starts_with("https://") || o.starts_with("http://")) {
            return Err(FfiError::arg("origin: expected https://…"));
        }
        let endpoints = if m.is_empty() {
            Default::default()
        } else {
            let payload = match Envelope::from_slice(m) {
                Ok(env) => env.payload_bytes()?,
                Err(_) => m.to_vec(),
            };
            serde_json::from_slice::<ServerManifest>(&payload)?.endpoints_or_default()
        };
        let h = FsipLocations::new_handle(ServerLocations::new(o, &endpoints));
        // SAFETY: see function docs.
        unsafe { handle::write(out, h) }
    })
}

/// Frees addresses and sets `*loc` to NULL.
///
/// # Safety
/// `loc` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_locations_free(loc: *mut *mut FsipLocations) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(loc) });
}

/// Address kind for `fsip_locations_url`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsipUrlKind {
    /// `/.well-known/fsip.json` (`arg` unused).
    ServerManifest = 0,
    /// `{pub}/root/{n}.json` (`n` ≥ 1).
    Root = 1,
    /// `{pub}/timestamp.json`.
    Timestamp = 2,
    /// `{pub}/<arg>/<hex>.json`: `arg` = directory (`snapshot`, `snapshot-node`,
    /// `snapshot-delta`, `catalog`, `items`, `releases`, `manifests`, `layout`,
    /// `strings`, `search-index`), `hash` = `sha256:<hex>`.
    Content = 3,
    /// First `{chunks}` mirror for `hash`; `arg` = `fsip_grant` or NULL.
    Chunk = 4,
}

const CONTENT_DIRS: &[&str] = &[
    "snapshot",
    "snapshot-node",
    "snapshot-delta",
    "catalog",
    "items",
    "releases",
    "manifests",
    "layout",
    "look",
    "strings",
    "search-index",
    "assets",
];

/// Returns an address (see [`FsipUrlKind`]). Thread-safe.
///
/// # Safety
/// `loc` is valid; `arg`/`hash` NULL or valid; free `out` with `fsip_string_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_locations_url(
    loc: *const FsipLocations,
    kind: FsipUrlKind,
    n: u64,
    arg: *const c_char,
    hash: *const c_char,
    out: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out) };
    status::run(|| {
        // SAFETY: see function docs.
        let (l, a, h) = unsafe {
            (
                &handle::get(loc)?.inner,
                mem::opt_string(arg, "arg")?,
                mem::opt_string(hash, "hash")?,
            )
        };
        let need_hash = || {
            h.ok_or_else(|| FfiError::new(FsipStatus::ErrNull, "hash is NULL"))
                .and_then(parse_hash)
        };
        let url = match kind {
            FsipUrlKind::ServerManifest => l.server_manifest(),
            FsipUrlKind::Root if n >= 1 => l.root(n),
            FsipUrlKind::Root => return Err(FfiError::arg("root version starts at 1")),
            FsipUrlKind::Timestamp => l.timestamp(),
            FsipUrlKind::Content => {
                let dir = a.ok_or_else(|| FfiError::new(FsipStatus::ErrNull, "arg is NULL"))?;
                if !CONTENT_DIRS.contains(&dir) {
                    return Err(FfiError::arg(format!("unknown directory {dir}")));
                }
                l.content(dir, &need_hash()?)
            }
            FsipUrlKind::Chunk => l
                .chunk_urls(&need_hash()?, a)
                .into_iter()
                .next()
                .ok_or_else(|| FfiError::arg("no chunk address"))?,
        };
        // SAFETY: see function docs.
        unsafe { mem::write_string(out, url) }
    })
}
