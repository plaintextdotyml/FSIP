//! Stateless checks: root chain (bytes in, verified payload out), DSSE.
//! For the full flow with rollback protection: `FsipVerifier`.

use std::ffi::c_char;

use fsip_protocol::Envelope;
use fsip_trust::{KeySet, PublicKey, TrustedRoot, verify_envelope};

use crate::common::parse_server_id;
use crate::mem::{self, FsipBuffer};
use crate::status::{self, FfiError, FsipStatus};

/// First contact: verifies `root/1.json` against the expected server ID
/// (`sha256:<hex>`) and the own root threshold. Writes the verified payload
/// (for storage). Thread-safe.
///
/// # Safety
/// Pointers valid as documented; free `out_payload` with `fsip_buffer_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_root_bootstrap(
    root1_file: *const u8,
    len: usize,
    server_id: *const c_char,
    out_payload: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_payload) };
    status::run(|| {
        // SAFETY: see function docs.
        let (f, sid) = unsafe {
            (
                mem::bytes(root1_file, len, "root1_file")?,
                mem::string(server_id, "server_id")?,
            )
        };
        let root = TrustedRoot::bootstrap(f, &parse_server_id(sid)?)?;
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_payload, root.payload().to_vec()) }
    })
}

/// Update: verifies `root/{n+1}.json` against the stored payload of the
/// verified root `n` (from `fsip_root_bootstrap`/`fsip_root_update`; version +1,
/// old and new threshold). Writes the new payload. Thread-safe.
///
/// # Safety
/// Pointers valid as documented; free `out_payload` with `fsip_buffer_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_root_update(
    trusted_payload: *const u8,
    trusted_len: usize,
    server_id: *const c_char,
    next_file: *const u8,
    next_len: usize,
    out_payload: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_payload) };
    status::run(|| {
        // SAFETY: see function docs.
        let (tp, sid, nf) = unsafe {
            (
                mem::bytes(trusted_payload, trusted_len, "trusted_payload")?,
                mem::string(server_id, "server_id")?,
                mem::bytes(next_file, next_len, "next_file")?,
            )
        };
        let cur = TrustedRoot::from_stored(tp, parse_server_id(sid)?)?;
        let next = cur.update(nf)?;
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_payload, next.payload().to_vec()) }
    })
}

/// Verifies a signed server manifest file against a verified root (payload from
/// `fsip_root_bootstrap`/`fsip_root_update`): role `targets`, `id` = server ID,
/// `host[:port]` in `origins` (`port` 0 = default). Writes the payload. Thread-safe.
///
/// # Safety
/// Pointers valid as documented; free `out_payload` with `fsip_buffer_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_server_manifest_verify(
    root_payload: *const u8,
    root_len: usize,
    server_id: *const c_char,
    manifest_file: *const u8,
    manifest_len: usize,
    host: *const c_char,
    port: u16,
    out_payload: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_payload) };
    status::run(|| {
        // SAFETY: see function docs.
        let (rp, sid, mf, h) = unsafe {
            (
                mem::bytes(root_payload, root_len, "root_payload")?,
                mem::string(server_id, "server_id")?,
                mem::bytes(manifest_file, manifest_len, "manifest_file")?,
                mem::string(host, "host")?,
            )
        };
        let root = TrustedRoot::from_stored(rp, parse_server_id(sid)?)?;
        let port = (port != 0).then_some(port);
        let now = fsip_protocol::UtcTime::now_system();
        fsip_trust::verify_server_manifest(&root, mf, h, port, None, now)?;
        let env = Envelope::from_slice(mf)?;
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_payload, env.payload_bytes()?) }
    })
}

/// Verifies a DSSE envelope: `payloadType` exactly equal to `payload_type`, at least
/// `threshold` (≥ 1) distinct valid Ed25519 signatures from the `n_keys` public
/// keys (32 bytes Base64 each). Writes the payload. Thread-safe.
///
/// # Safety
/// `public_keys_b64` points to `n_keys` valid strings; other pointers as
/// documented; free `out_payload` with `fsip_buffer_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_dsse_verify(
    envelope: *const u8,
    len: usize,
    payload_type: *const c_char,
    public_keys_b64: *const *const c_char,
    n_keys: usize,
    threshold: u32,
    out_payload: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_payload) };
    status::run(|| {
        // SAFETY: see function docs.
        let (e, pt, ks) = unsafe {
            (
                mem::bytes(envelope, len, "envelope")?,
                mem::string(payload_type, "payload_type")?,
                mem::string_array(public_keys_b64, n_keys, "public_keys_b64")?,
            )
        };
        if threshold == 0 {
            return Err(FfiError::arg("threshold must be at least 1"));
        }
        let mut keys = Vec::with_capacity(ks.len());
        for s in ks {
            keys.push(public_key_b64(s)?);
        }
        let set = KeySet::new("ffi", keys, threshold)?;
        let env = Envelope::from_slice(e)?;
        let payload = verify_envelope(&env, pt, &set)?;
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_payload, payload) }
    })
}

/// Ed25519 public key from Base64 (32 bytes).
pub(crate) fn public_key_b64(s: &str) -> crate::status::FfiResult<PublicKey> {
    let raw = fsip_protocol::envelope::decode_base64_lenient(s)?;
    let arr: [u8; 32] = raw
        .as_slice()
        .try_into()
        .map_err(|_| FfiError::new(FsipStatus::ErrKey, "public key needs 32 bytes"))?;
    Ok(PublicKey::from_bytes(&arr)?)
}
