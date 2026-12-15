//! Problem details (RFC 9457) with `fsip_code` (spec §9).

use std::ffi::c_char;

use fsip_protocol::{FsipCode, Problem};

use crate::mem;
use crate::status::{self, FfiError, FsipStatus};

/// Builds an error response: `fsip_code` (e.g. `"auth_required"`, `"rate_limited"`;
/// only codes from spec §9), title and optional detail. Writes JSON (media type
/// `application/problem+json`) and the matching HTTP status. Thread-safe.
///
/// # Safety
/// Pointers as documented (`detail` may be NULL); free `out_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_problem_new(
    fsip_code: *const c_char,
    title: *const c_char,
    detail: *const c_char,
    out_json: *mut *mut c_char,
    out_http_status: *mut u16,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_json) };
    status::run(|| {
        // SAFETY: see function docs.
        let (c, t, d) = unsafe {
            (
                mem::string(fsip_code, "fsip_code")?,
                mem::string(title, "title")?,
                mem::opt_string(detail, "detail")?,
            )
        };
        let code: FsipCode = serde_json::from_value(serde_json::json!(c))?;
        let status = code
            .http_status()
            .ok_or_else(|| FfiError::arg(format!("unknown fsip_code {c}")))?;
        let mut p = Problem::new(code, t);
        p.detail = d.map(str::to_owned);
        // SAFETY: see function docs.
        unsafe {
            mem::write_out(out_http_status, status, "out_http_status")?;
            mem::write_json(out_json, &p)
        }
    })
}
