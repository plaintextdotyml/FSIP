//! General: versions, errors, memory, hashing.

use std::ffi::{CString, c_char};
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use fsip_protocol::Sha256Hash;

use crate::mem::{self, FsipBuffer};
use crate::status::{self, FfiError, FfiResult, FsipStatus};

/// C ABI version. Same major version = compatible (semver, see `docs/c-api.md`):
/// `MAJOR * 10000 + MINOR * 100 + PATCH`.
pub const FSIP_ABI_VERSION: u32 = 10_000;

/// C ABI major version.
pub const FSIP_ABI_VERSION_MAJOR: u32 = 1;

static VERSION: &[u8] = concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes();
static SPEC: &[u8] = b"2027-01\0";

/// Library version, e.g. `"0.1.0"` (static, do not free). Thread-safe.
#[unsafe(no_mangle)]
pub extern "C" fn fsip_version() -> *const c_char {
    VERSION.as_ptr().cast()
}

/// Implemented spec version, e.g. `"2027-01"` (static). Thread-safe.
#[unsafe(no_mangle)]
pub extern "C" fn fsip_spec_version() -> *const c_char {
    SPEC.as_ptr().cast()
}

/// ABI version of the loaded library (compare with `FSIP_ABI_VERSION` from the
/// header: the same major version `v / 10000` is required). Thread-safe.
#[unsafe(no_mangle)]
pub extern "C" fn fsip_abi_version() -> u32 {
    FSIP_ABI_VERSION
}

/// Last error message of this thread (UTF-8) or NULL. Valid until the next
/// FSIP call on the same thread; do not free. Thread-local.
#[unsafe(no_mangle)]
pub extern "C" fn fsip_last_error() -> *const c_char {
    status::last_error_ptr()
}

/// Status of this thread's last error (`FSIP_STATUS_OK` if none).
#[unsafe(no_mangle)]
pub extern "C" fn fsip_last_error_status() -> FsipStatus {
    status::last_error_status()
}

/// Stable name of the last error (e.g. `"rollback"`, `"auth_required"`);
/// `"ok"` if none. Static, do not free.
#[unsafe(no_mangle)]
pub extern "C" fn fsip_last_error_code() -> *const c_char {
    code_ptr(status::last_error_status())
}

/// Stable name of a status (static, do not free). Thread-safe.
#[unsafe(no_mangle)]
pub extern "C" fn fsip_status_name(status: FsipStatus) -> *const c_char {
    code_ptr(status)
}

fn code_ptr(s: FsipStatus) -> *const c_char {
    s.code_cstr().as_ptr()
}

/// Frees a buffer allocated by FSIP and resets it to empty
/// (`data = NULL`, `len = 0`); freeing the same variable twice is harmless.
/// NULL is allowed.
///
/// # Safety
/// `buf` is NULL or points to a buffer created by this library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_buffer_free(buf: *mut FsipBuffer) {
    status::run_void(|| {
        if !buf.is_null() {
            // SAFETY: guaranteed by the caller.
            unsafe { (*buf).free() }
        }
    });
}

/// Frees a string allocated by FSIP and sets `*s` to NULL. NULL and
/// `*s == NULL` are allowed.
///
/// # Safety
/// `s` is NULL or points to NULL or a string from this library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_string_free(s: *mut *mut c_char) {
    status::run_void(|| {
        if s.is_null() {
            return;
        }
        // SAFETY: guaranteed by the caller.
        let p = unsafe { s.replace(std::ptr::null_mut()) };
        if !p.is_null() {
            // SAFETY: comes from `CString::into_raw`.
            drop(unsafe { CString::from_raw(p) });
        }
    });
}

/// SHA-256 as `sha256:<hex>`. Free the result with `fsip_string_free`. Thread-safe.
///
/// # Safety
/// `data` points to `len` bytes (NULL only if `len == 0`); `out` is valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_sha256(
    data: *const u8,
    len: usize,
    out: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out) };
    status::run(|| {
        // SAFETY: see function docs.
        let d = unsafe { mem::bytes(data, len, "data") }?;
        // SAFETY: see function docs.
        unsafe { mem::write_string(out, Sha256Hash::of(d).to_string()) }
    })
}

/// Runs a future that completes without waiting (all C API fetches run
/// synchronously through callbacks). Actual waiting would be a bug.
pub(crate) fn block_on<F: Future>(f: F) -> FfiResult<F::Output> {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    for _ in 0..1_000_000 {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return Ok(v);
        }
        std::thread::yield_now();
    }
    Err(FfiError::new(
        FsipStatus::ErrInternal,
        "async flow did not complete",
    ))
}

/// Parses JSON into a type.
pub(crate) fn from_json<T: serde::de::DeserializeOwned>(s: &str, what: &str) -> FfiResult<T> {
    serde_json::from_str(s).map_err(|e| FfiError::parse(format!("{what}: {e}")))
}

/// Parses a server ID (`sha256:<hex>`).
pub(crate) fn parse_server_id(s: &str) -> FfiResult<fsip_protocol::ServerId> {
    s.parse()
        .map_err(|e| FfiError::parse(format!("Server-ID: {e}")))
}

/// Parses a hash (`sha256:<hex>`).
pub(crate) fn parse_hash(s: &str) -> FfiResult<Sha256Hash> {
    s.parse().map_err(|e| FfiError::parse(format!("Hash: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_strings() {
        assert_eq!(
            &SPEC[..SPEC.len() - 1],
            fsip_protocol::version::SPEC_VERSION.as_bytes()
        );
        assert_eq!(VERSION.last(), Some(&0));
        for s in FsipStatus::ALL {
            // SAFETY: static, NUL-terminated string.
            let c = unsafe { std::ffi::CStr::from_ptr(fsip_status_name(s)) };
            assert_eq!(c.to_str().unwrap(), s.code_name());
        }
    }
}
