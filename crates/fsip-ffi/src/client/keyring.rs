//! Content keys and chunks. Keys go into the keyring
//! (key file, license, own source) but never come out again.

use std::ffi::c_char;
use std::sync::Mutex;

use fsip_delivery::keys::{ContentKey, ContentKeyring};
use fsip_protocol::{Chunk, ItemId};

use crate::common::from_json;
use crate::handle::{self, impl_handle};
use crate::mem::{self, FsipBuffer};
use crate::status::{self, FfiError, FsipStatus};

/// Keyring (opaque). Thread-safe (internally locked). Keys are overwritten
/// when freed.
pub struct FsipKeyring {
    magic: u64,
    pub(crate) inner: Mutex<ContentKeyring>,
}

impl_handle!(FsipKeyring, Mutex<ContentKeyring>, 0x4653_4950_4b45_5952);

/// Empty keyring.
///
/// # Safety
/// `out` valid; free with `fsip_keyring_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_keyring_new(out: *mut *mut FsipKeyring) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        let h = FsipKeyring::new_handle(Mutex::new(ContentKeyring::new()));
        // SAFETY: see function docs.
        unsafe { handle::write(out, h) }
    })
}

/// Frees the keyring (keys are zeroed) and sets `*k` to NULL.
///
/// # Safety
/// `k` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_keyring_free(k: *mut *mut FsipKeyring) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(k) });
}

/// Adds a key (`key_len` MUST be 32).
///
/// # Safety
/// Pointers as documented.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_keyring_add(
    k: *const FsipKeyring,
    key_id: *const c_char,
    key: *const u8,
    key_len: usize,
) -> FsipStatus {
    status::run(|| {
        // SAFETY: see function docs.
        let (kr, id, bytes) = unsafe {
            (
                handle::get(k)?,
                mem::string(key_id, "key_id")?,
                mem::key32(key, key_len, "key")?,
            )
        };
        if id.is_empty() {
            return Err(FfiError::arg("key_id is empty"));
        }
        kr.inner
            .lock()
            .map_err(|_| FfiError::new(FsipStatus::ErrInternal, "lock poisoned"))?
            .insert(id, ContentKey::from_bytes(bytes));
        Ok(())
    })
}

/// Number of keys.
///
/// # Safety
/// Pointers as documented.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_keyring_len(k: *const FsipKeyring, out_n: *mut usize) -> FsipStatus {
    status::run(|| {
        // SAFETY: see function docs.
        let kr = unsafe { handle::get(k) }?;
        let n = kr
            .inner
            .lock()
            .map_err(|_| FfiError::new(FsipStatus::ErrInternal, "lock poisoned"))?
            .len();
        // SAFETY: see function docs.
        unsafe { mem::write_out(out_n, n, "out_n") }
    })
}

/// Verifies and decodes a chunk. `chunk_json` is a chunk object from the
/// install plan (`hash`, `plain_hash`, `size`, `encoding`, `key_id`). Order:
/// hash of the transferred bytes, decryption (AES-256-GCM, AAD
/// `fsip chunk v1|<item>|<key_id>`), decompression with size limit, `plain_hash`.
/// `keyring` may be NULL if the chunk is unencrypted. Thread-safe.
///
/// # Safety
/// Pointers as documented; free `out_plain`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_chunk_decode(
    keyring: *const FsipKeyring,
    item_id: *const c_char,
    chunk_json: *const c_char,
    stored: *const u8,
    stored_len: usize,
    out_plain: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_buffer(out_plain) };
    status::run(|| {
        // SAFETY: see function docs.
        let (item, cj, data) = unsafe {
            (
                mem::string(item_id, "item_id")?,
                mem::string(chunk_json, "chunk_json")?,
                mem::bytes(stored, stored_len, "stored")?,
            )
        };
        let chunk: Chunk = from_json(cj, "chunk_json")?;
        let empty = ContentKeyring::new();
        let plain = if keyring.is_null() {
            fsip_delivery::decode_chunk(&chunk, data, &empty, &ItemId::new(item))?
        } else {
            // SAFETY: see function docs.
            let kr = unsafe { handle::get(keyring) }?;
            let ring = kr
                .inner
                .lock()
                .map_err(|_| FfiError::new(FsipStatus::ErrInternal, "lock poisoned"))?;
            fsip_delivery::decode_chunk(&chunk, data, &ring, &ItemId::new(item))?
        };
        // SAFETY: see function docs.
        unsafe { mem::write_buffer(out_plain, plain) }
    })
}
