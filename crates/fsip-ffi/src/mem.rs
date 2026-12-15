//! Memory management across the C boundary.
//!
//! * Inputs: pointer + length or NUL-terminated UTF-8 strings; read only during
//!   the call.
//! * Outputs: [`FsipBuffer`] and `char*` then belong to the caller and MUST be
//!   freed with `fsip_buffer_free` or `fsip_string_free`.

use std::ffi::{CStr, CString, c_char};

use crate::status::{FfiError, FfiResult, FsipStatus};

/// Memory block allocated by the library. Free with `fsip_buffer_free`.
#[repr(C)]
#[derive(Debug)]
pub struct FsipBuffer {
    /// Data (NULL for an empty buffer).
    pub data: *mut u8,
    /// Length in bytes.
    pub len: usize,
}

impl FsipBuffer {
    /// Empty buffer.
    pub const fn empty() -> Self {
        Self {
            data: std::ptr::null_mut(),
            len: 0,
        }
    }

    pub(crate) fn from_vec(v: Vec<u8>) -> Self {
        if v.is_empty() {
            return Self::empty();
        }
        let b = v.into_boxed_slice();
        let len = b.len();
        let data = Box::into_raw(b).cast::<u8>();
        Self { data, len }
    }

    /// Frees the memory and resets the buffer to empty.
    ///
    /// # Safety
    /// The buffer must come from this library (or be empty).
    pub(crate) unsafe fn free(&mut self) {
        let data = std::mem::replace(&mut self.data, std::ptr::null_mut());
        let len = std::mem::replace(&mut self.len, 0);
        if !data.is_null() && len > 0 {
            // SAFETY: data/len come from `from_vec` (Box<[u8]>); the caller frees once.
            unsafe {
                drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(data, len)));
            }
        }
    }
}

/// Reads a byte range. NULL is only allowed if `len == 0`.
///
/// # Safety
/// `ptr` must point to `len` readable bytes that stay valid during the call.
pub(crate) unsafe fn bytes<'a>(
    ptr: *const u8,
    len: usize,
    what: &str,
) -> Result<&'a [u8], FfiError> {
    if len == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err(FfiError::new(
            FsipStatus::ErrNull,
            format!("{what} is NULL"),
        ));
    }
    // SAFETY: guaranteed by the caller (see function docs).
    Ok(unsafe { std::slice::from_raw_parts(ptr, len) })
}

/// Reads a NUL-terminated UTF-8 string.
///
/// # Safety
/// `ptr` must be NULL or a valid, NUL-terminated string.
pub(crate) unsafe fn string<'a>(ptr: *const c_char, what: &str) -> Result<&'a str, FfiError> {
    if ptr.is_null() {
        return Err(FfiError::new(
            FsipStatus::ErrNull,
            format!("{what} is NULL"),
        ));
    }
    // SAFETY: guaranteed by the caller.
    let c = unsafe { CStr::from_ptr(ptr) };
    c.to_str()
        .map_err(|_| FfiError::new(FsipStatus::ErrUtf8, format!("{what} is not UTF-8")))
}

/// Writes a buffer to an output pointer.
///
/// # Safety
/// `out` must be NULL or a valid, writable pointer.
pub(crate) unsafe fn write_buffer(out: *mut FsipBuffer, v: Vec<u8>) -> Result<(), FfiError> {
    if out.is_null() {
        return Err(FfiError::new(FsipStatus::ErrNull, "output buffer is NULL"));
    }
    // SAFETY: `out` is valid (caller); the old content is not read.
    unsafe { out.write(FsipBuffer::from_vec(v)) };
    Ok(())
}

/// Writes a string (UTF-8, NUL-terminated) to an output pointer.
///
/// # Safety
/// `out` must be NULL or a valid, writable pointer.
pub(crate) unsafe fn write_string(out: *mut *mut c_char, s: String) -> Result<(), FfiError> {
    if out.is_null() {
        return Err(FfiError::new(FsipStatus::ErrNull, "output pointer is NULL"));
    }
    let c = CString::new(s).map_err(|_| FfiError::new(FsipStatus::ErrInternal, "NUL in result"))?;
    // SAFETY: `out` is valid (caller).
    unsafe { out.write(c.into_raw()) };
    Ok(())
}

/// Presets an output pointer to an empty value (if not NULL).
///
/// # Safety
/// `out` must be NULL or valid.
pub(crate) unsafe fn reset_buffer(out: *mut FsipBuffer) {
    if !out.is_null() {
        // SAFETY: valid per caller.
        unsafe { out.write(FsipBuffer::empty()) };
    }
}

/// Presets a string output pointer to NULL (if not NULL).
///
/// # Safety
/// `out` must be NULL or valid.
pub(crate) unsafe fn reset_string(out: *mut *mut c_char) {
    if !out.is_null() {
        // SAFETY: valid per caller.
        unsafe { out.write(std::ptr::null_mut()) };
    }
}

/// Reads an optional string (NULL = `None`).
///
/// # Safety
/// As for [`string`].
pub(crate) unsafe fn opt_string<'a>(ptr: *const c_char, what: &str) -> FfiResult<Option<&'a str>> {
    if ptr.is_null() {
        return Ok(None);
    }
    // SAFETY: guaranteed by the caller.
    unsafe { string(ptr, what) }.map(Some)
}

/// Reads an array of `n` strings.
///
/// # Safety
/// `ptr` points to `n` valid string pointers (NULL only if `n == 0`).
pub(crate) unsafe fn string_array<'a>(
    ptr: *const *const c_char,
    n: usize,
    what: &str,
) -> FfiResult<Vec<&'a str>> {
    if n == 0 {
        return Ok(Vec::new());
    }
    if ptr.is_null() {
        return Err(FfiError::new(
            FsipStatus::ErrNull,
            format!("{what} is NULL"),
        ));
    }
    if n > 1_000_000 {
        return Err(FfiError::arg(format!("{what}: too many entries")));
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        // SAFETY: array with n entries (guaranteed by the caller).
        out.push(unsafe { string(*ptr.add(i), what)? });
    }
    Ok(out)
}

/// Reads exactly 32 bytes.
///
/// # Safety
/// `ptr` points to `len` readable bytes.
pub(crate) unsafe fn key32(ptr: *const u8, len: usize, what: &str) -> FfiResult<[u8; 32]> {
    if len != 32 {
        return Err(FfiError::new(
            FsipStatus::ErrInvalidArgument,
            format!("{what}: expected 32 bytes, got {len}"),
        ));
    }
    // SAFETY: guaranteed by the caller.
    let b = unsafe { bytes(ptr, len, what)? };
    b.try_into()
        .map_err(|_| FfiError::arg(format!("{what}: expected 32 bytes")))
}

/// Writes a value to an output pointer.
///
/// # Safety
/// `out` must be NULL or valid and writable.
pub(crate) unsafe fn write_out<T>(out: *mut T, v: T, what: &str) -> FfiResult<()> {
    if out.is_null() {
        return Err(FfiError::new(
            FsipStatus::ErrNull,
            format!("{what} is NULL"),
        ));
    }
    // SAFETY: valid per caller.
    unsafe { out.write(v) };
    Ok(())
}

/// Presets an output pointer (if not NULL).
///
/// # Safety
/// `out` must be NULL or valid.
pub(crate) unsafe fn reset<T>(out: *mut T, v: T) {
    if !out.is_null() {
        // SAFETY: valid per caller.
        unsafe { out.write(v) };
    }
}

/// Serializes `v` as a JSON string into `out`.
///
/// # Safety
/// As for [`write_string`].
pub(crate) unsafe fn write_json<T: serde::Serialize>(
    out: *mut *mut c_char,
    v: &T,
) -> FfiResult<()> {
    let s = serde_json::to_string(v)?;
    // SAFETY: guaranteed by the caller.
    unsafe { write_string(out, s) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_free_is_harmless() {
        let mut b = FsipBuffer::from_vec(vec![1, 2, 3]);
        // SAFETY: buffer comes from from_vec.
        unsafe {
            b.free();
            b.free();
        }
        assert!(b.data.is_null());
        assert_eq!(b.len, 0);
    }
}
