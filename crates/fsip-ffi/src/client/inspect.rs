//! Full verification of a published server (like `fsip verify`).

use std::ffi::c_char;

use fsip_inspect::VerifyOptions;

use super::fetcher::{FsipFetcher, fetcher};
use crate::common::{block_on, parse_server_id};
use crate::mem;
use crate::status::{self, FfiError, FsipStatus};

/// Verifies the server at `origin` (`https://host[:port]`) like a client: root chain,
/// server manifest with origin, timestamp, snapshot tree and deltas, all
/// `targets` files, release manifests with parts and (with `check_chunks` ≠ 0) every
/// chunk. All files come through `fetcher` (e.g. from a folder).
/// `expected_server_id` (NULL = TOFU warning in the report) from an independent source.
/// Writes the report as JSON (`errors`, `warnings`, `info`, counters).
/// `FSIP_STATUS_OK` only without errors, otherwise `FSIP_STATUS_ERR_VERIFY_FAILED`.
///
/// # Safety
/// Pointers as documented; free `out_report_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_inspect_run(
    fetcher_h: *const FsipFetcher,
    origin: *const c_char,
    expected_server_id: *const c_char,
    check_chunks: i32,
    out_report_json: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_report_json) };
    status::run(|| {
        // SAFETY: see function docs.
        let (f, o, sid) = unsafe {
            (
                fetcher(fetcher_h)?,
                mem::string(origin, "origin")?,
                mem::opt_string(expected_server_id, "expected_server_id")?,
            )
        };
        let opts = VerifyOptions {
            expected_server_id: sid.map(parse_server_id).transpose()?,
            check_chunks: check_chunks != 0,
            partial: false,
            known_chunks: None,
        };
        let rep = block_on(fsip_inspect::run(
            f,
            o.trim_end_matches('/'),
            fsip_trust::SystemClock,
            &opts,
        ))??;
        // SAFETY: see function docs.
        unsafe { mem::write_json(out_report_json, &rep) }?;
        match rep.errors.first() {
            None => Ok(()),
            Some(first) => Err(FfiError::new(
                FsipStatus::ErrVerifyFailed,
                format!("{} errors, first: {first}", rep.errors.len()),
            )),
        }
    })
}
