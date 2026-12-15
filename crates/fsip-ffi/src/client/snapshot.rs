//! Pure snapshot helpers without trust state.

use std::ffi::c_char;

use fsip_protocol::FileMap;

use crate::common::from_json;
use crate::mem;
use crate::status::{self, FfiError, FsipStatus};

/// Compares two file lists (`{"name": {"hash", "version"}}`) and writes
/// `{"added": {..}, "changed": {..}, "removed": [..]}`. Thread-safe.
///
/// # Safety
/// Pointers valid as documented; free `out_json` with `fsip_string_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_snapshot_diff(
    old_files_json: *const c_char,
    new_files_json: *const c_char,
    out_json: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_json) };
    status::run(|| {
        // SAFETY: see function docs.
        let (a, b) = unsafe {
            (
                mem::string(old_files_json, "old")?,
                mem::string(new_files_json, "new")?,
            )
        };
        let old: FileMap = from_json(a, "old")?;
        let new: FileMap = from_json(b, "new")?;
        let d = fsip_delivery::diff_files(&old, &new);
        // SAFETY: see function docs.
        unsafe { mem::write_json(out_json, &d) }
    })
}

/// Bucket path of a logical name in the snapshot tree (`fanout` with `n` levels,
/// at most 8). Writes `n` indices to `out_path`. Thread-safe.
///
/// # Safety
/// `fanout` and `out_path` each point to `n` elements; `name` is valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_snapshot_bucket_path(
    name: *const c_char,
    fanout: *const u32,
    n: usize,
    out_path: *mut u32,
) -> FsipStatus {
    status::run(|| {
        // SAFETY: see function docs.
        let nm = unsafe { mem::string(name, "name")? };
        if n > 8 {
            return Err(FfiError::arg("at most 8 levels"));
        }
        if n > 0 && (fanout.is_null() || out_path.is_null()) {
            return Err(FfiError::new(
                FsipStatus::ErrNull,
                "fanout/out_path is NULL",
            ));
        }
        let f = if n == 0 {
            &[][..]
        } else {
            // SAFETY: n elements readable.
            unsafe { std::slice::from_raw_parts(fanout, n) }
        };
        for (i, v) in fsip_delivery::tree::bucket_path(nm, f)
            .into_iter()
            .enumerate()
            .take(n)
        {
            // SAFETY: n elements writable, i < n.
            unsafe { out_path.add(i).write(v) };
        }
        Ok(())
    })
}
