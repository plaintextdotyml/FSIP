//! `FsipRelease`: a verified release manifest head. Only
//! `fsip_verifier_verify_release_manifest` creates it.

use std::ffi::c_char;

use fsip_delivery::{InstallPlan, verify_part};
use fsip_protocol::{ReleaseManifest, ServerId};
use serde_json::json;

use super::keyring::FsipKeyring;
use crate::handle::{self, impl_handle};
use crate::mem;
use crate::status::{self, FfiError, FsipStatus};

pub(crate) struct VerifiedRelease {
    pub(crate) manifest: ReleaseManifest,
    pub(crate) server_id: ServerId,
}

/// Verified release manifest head (opaque, immutable, thread-safe).
pub struct FsipRelease {
    magic: u64,
    pub(crate) inner: VerifiedRelease,
}

impl_handle!(FsipRelease, VerifiedRelease, 0x4653_4950_5245_4c45);

/// Frees a release and sets `*r` to NULL.
///
/// # Safety
/// `r` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_release_free(r: *mut *mut FsipRelease) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(r) });
}

/// Verified head as JSON.
///
/// # Safety
/// Pointers as documented; free `out_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_release_payload(
    r: *const FsipRelease,
    out_json: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_json) };
    status::run(|| {
        // SAFETY: see function docs.
        let rel = unsafe { handle::get(r) }?;
        // SAFETY: see function docs.
        unsafe { mem::write_json(out_json, &rel.inner.manifest) }
    })
}

/// Number of parts (`parts`). Part `i` is at `{pub}/manifests/<hex>.json`.
///
/// # Safety
/// Pointers as documented.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_release_part_count(
    r: *const FsipRelease,
    out_n: *mut usize,
) -> FsipStatus {
    status::run(|| {
        // SAFETY: see function docs.
        let rel = unsafe { handle::get(r) }?;
        // SAFETY: see function docs.
        unsafe { mem::write_out(out_n, rel.inner.manifest.parts.len(), "out_n") }
    })
}

/// Hash (`sha256:<hex>`) and bucket of part `i`.
///
/// # Safety
/// Pointers as documented; free `out_hash`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_release_part(
    r: *const FsipRelease,
    i: usize,
    out_hash: *mut *mut c_char,
    out_bucket: *mut u8,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_hash) };
    status::run(|| {
        // SAFETY: see function docs.
        let rel = unsafe { handle::get(r) }?;
        let p = rel
            .inner
            .manifest
            .parts
            .get(i)
            .ok_or_else(|| FfiError::arg(format!("part {i} does not exist")))?;
        // SAFETY: see function docs.
        unsafe {
            mem::write_out(out_bucket, p.bucket, "out_bucket")?;
            mem::write_string(out_hash, p.hash.to_string())
        }
    })
}

/// Install plan (all or nothing): checks each part against its hash and its
/// bucket (`parts[i]`/`lens[i]` in the order of `fsip_release_part`), all
/// path rules, duplicate paths, links, sizes. Writes
/// `{"files": [{"path", "size", "exec", "chunks": [...]}], "symlinks": [{"path", "target", "resolved"}], "size"}`.
///
/// # Safety
/// `parts`/`lens` have `n` entries each; free `out_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_release_install_plan(
    r: *const FsipRelease,
    parts: *const *const u8,
    lens: *const usize,
    n: usize,
    out_json: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_json) };
    status::run(|| {
        // SAFETY: see function docs.
        let rel = unsafe { handle::get(r) }?;
        let head = &rel.inner.manifest;
        if n != head.parts.len() {
            return Err(FfiError::arg(format!(
                "{n} parts passed, manifest has {}",
                head.parts.len()
            )));
        }
        if n > 0 && (parts.is_null() || lens.is_null()) {
            return Err(FfiError::new(FsipStatus::ErrNull, "parts/lens is NULL"));
        }
        let mut verified = Vec::with_capacity(n);
        for (i, pref) in head.parts.iter().enumerate() {
            // SAFETY: n entries each (guaranteed by the caller).
            let b = unsafe { mem::bytes(*parts.add(i), *lens.add(i), "part")? };
            verified.push(verify_part(b, pref)?);
        }
        let plan = InstallPlan::from_parts(head, &verified)?;
        let out = json!({
            "size": head.size,
            "files": plan.files.iter().map(|f| json!({
                "path": f.path.to_string(), "size": f.size, "exec": f.exec, "chunks": f.chunks,
            })).collect::<Vec<_>>(),
            "symlinks": plan.symlinks.iter().map(|s| json!({
                "path": s.path.to_string(), "target": s.target, "resolved": s.resolved.to_string(),
            })).collect::<Vec<_>>(),
        });
        // SAFETY: see function docs.
        unsafe { mem::write_json(out_json, &out) }
    })
}

/// Unwraps content keys with a license key (selling without a backend, spec §8)
/// from `license_wrapped_keys` of the verified head into `keyring`.
/// `FSIP_STATUS_ERR_DECODE` if the license key does not match.
///
/// # Safety
/// Pointers as documented.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_release_license_unwrap(
    r: *const FsipRelease,
    license_key: *const c_char,
    keyring: *const FsipKeyring,
) -> FsipStatus {
    status::run(|| {
        // SAFETY: see function docs.
        let (rel, lk, kr) = unsafe {
            (
                handle::get(r)?,
                mem::string(license_key, "license_key")?,
                handle::get(keyring)?,
            )
        };
        let m = &rel.inner.manifest;
        let wrapped = m
            .license_wrapped_keys
            .as_deref()
            .ok_or_else(|| FfiError::new(FsipStatus::ErrKey, "manifest without license keys"))?;
        let ring = fsip_delivery::license::unwrap_license_keys_any(
            wrapped,
            lk,
            &rel.inner.server_id,
            &m.item,
        )?;
        kr.inner
            .lock()
            .map_err(|_| FfiError::new(FsipStatus::ErrInternal, "lock poisoned"))?
            .merge(ring);
        Ok(())
    })
}

/// Item ID of the release (for the AAD when decoding).
///
/// # Safety
/// Pointers as documented; free `out`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_release_item(
    r: *const FsipRelease,
    out: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out) };
    status::run(|| {
        // SAFETY: see function docs.
        let rel = unsafe { handle::get(r) }?;
        // SAFETY: see function docs.
        unsafe { mem::write_string(out, rel.inner.manifest.item.to_string()) }
    })
}
