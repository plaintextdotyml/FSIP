//! Signing keys (Ed25519) and encrypted key files (`fsip-key-v1`).

use std::ffi::c_char;

use fsip_keyfile::{KdfParams, KeyFile};
use fsip_trust::KeyPair;

use crate::handle::{self, impl_handle};
use crate::mem::{self, FsipBuffer};
use crate::status::{self, FfiError, FsipStatus};

/// Signing key (opaque, immutable, thread-safe). The secret part
/// leaves the library only sealed (`fsip_keypair_seal`).
pub struct FsipKeyPair {
    magic: u64,
    pub(crate) inner: KeyPair,
}

impl_handle!(FsipKeyPair, KeyPair, 0x4653_4950_4b45_5950);

/// Minimum passphrase length for sealed key files.
pub const FSIP_MIN_PASSPHRASE_LEN: usize = 12;

/// New random key.
///
/// # Safety
/// `out` valid; free with `fsip_keypair_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_keypair_generate(out: *mut *mut FsipKeyPair) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        unsafe { handle::write(out, FsipKeyPair::new_handle(KeyPair::generate())) }
    })
}

/// Key from a 32-byte seed (`seed_len` MUST be 32).
///
/// # Safety
/// Pointers as documented; free `out`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_keypair_from_seed(
    seed: *const u8,
    seed_len: usize,
    out: *mut *mut FsipKeyPair,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        let s = zeroize::Zeroizing::new(unsafe { mem::key32(seed, seed_len, "seed") }?);
        // SAFETY: see function docs.
        unsafe { handle::write(out, FsipKeyPair::new_handle(KeyPair::from_secret_bytes(&s))) }
    })
}

/// Opens a sealed key file (`fsip-key-v1`, e.g. from `fsip keys export`).
/// `expected_role` (NULL = any) MUST match the role in the file.
/// `FSIP_STATUS_ERR_KEY` on a wrong passphrase.
///
/// # Safety
/// Pointers as documented; free `out`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_keypair_open(
    file: *const u8,
    len: usize,
    passphrase: *const c_char,
    expected_role: *const c_char,
    out: *mut *mut FsipKeyPair,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        let (f, pw, role) = unsafe {
            (
                mem::bytes(file, len, "file")?,
                mem::string(passphrase, "passphrase")?,
                mem::opt_string(expected_role, "expected_role")?,
            )
        };
        let kf = KeyFile::from_slice(f)?;
        if let Some(r) = role {
            kf.expect_role(r)?;
        }
        let kp = kf.open(pw)?;
        // SAFETY: see function docs.
        unsafe { handle::write(out, FsipKeyPair::new_handle(kp)) }
    })
}

/// Seals the key for `role` (Argon2id + AES-256-GCM; role and
/// key ID in the AAD). The passphrase needs at least
/// `FSIP_MIN_PASSPHRASE_LEN` characters. Writes the file (JSON).
///
/// # Safety
/// Pointers as documented; free `out_file`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_keypair_seal(
    kp: *const FsipKeyPair,
    role: *const c_char,
    passphrase: *const c_char,
    out_file: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_file) };
    status::run(|| {
        // SAFETY: see function docs.
        let (k, r, pw) = unsafe {
            (
                handle::get(kp)?,
                mem::string(role, "role")?,
                mem::string(passphrase, "passphrase")?,
            )
        };
        if pw.chars().count() < FSIP_MIN_PASSPHRASE_LEN {
            return Err(FfiError::new(
                FsipStatus::ErrKey,
                format!("passphrase needs at least {FSIP_MIN_PASSPHRASE_LEN} characters"),
            ));
        }
        if r.is_empty() {
            return Err(FfiError::arg("role is empty"));
        }
        let file = KeyFile::seal(r, &k.inner, pw, KdfParams::default())?.to_json()?;
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_file, file) }
    })
}

/// Frees a key (the secret part is overwritten) and sets `*kp` to NULL.
///
/// # Safety
/// `kp` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_keypair_free(kp: *mut *mut FsipKeyPair) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(kp) });
}

/// Key ID (hex) and public key (Base64, for `root.keys`).
///
/// # Safety
/// Pointers as documented; free the outputs (`out_public_b64` may be NULL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_keypair_public(
    kp: *const FsipKeyPair,
    out_key_id: *mut *mut c_char,
    out_public_b64: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe {
        mem::reset_string(out_key_id);
        mem::reset_string(out_public_b64);
    }
    status::run(|| {
        // SAFETY: see function docs.
        let k = unsafe { handle::get(kp) }?;
        // SAFETY: see function docs.
        unsafe {
            mem::write_string(out_key_id, k.inner.key_id().to_string())?;
            if !out_public_b64.is_null() {
                mem::write_string(out_public_b64, k.inner.public_entry().public)?;
            }
        }
        Ok(())
    })
}

/// Reads an array of key handles.
///
/// # Safety
/// `p` points to `n` valid handles.
pub(crate) unsafe fn keypairs<'a>(
    p: *const *const FsipKeyPair,
    n: usize,
) -> crate::status::FfiResult<Vec<&'a KeyPair>> {
    if n == 0 {
        return Err(FfiError::arg("at least one key required"));
    }
    if p.is_null() {
        return Err(FfiError::new(FsipStatus::ErrNull, "signers is NULL"));
    }
    if n > 64 {
        return Err(FfiError::arg("at most 64 keys"));
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        // SAFETY: n entries (guaranteed by the caller).
        out.push(&unsafe { handle::get(*p.add(i)) }?.inner);
    }
    Ok(out)
}
