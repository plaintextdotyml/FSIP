//! Admin policy (appendix B1): servers, transport, install steps.

use std::ffi::c_char;

use fsip_policy::Policy;
use fsip_protocol::manifest::InstallStep;
use serde_json::json;

use super::release::FsipRelease;
use crate::common::{from_json, parse_server_id};
use crate::handle::{self, impl_handle};
use crate::mem;
use crate::status::{self, FsipStatus};

/// Admin policy (opaque, immutable, thread-safe).
pub struct FsipPolicy {
    magic: u64,
    pub(crate) inner: Policy,
}

impl_handle!(FsipPolicy, Policy, 0x4653_4950_504f_4c49);

/// Reads a policy (JSON, `fsip-policy`). Empty object `{}` = safe defaults.
///
/// # Safety
/// Pointers as documented; free `out` with `fsip_policy_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_policy_new(
    json: *const u8,
    len: usize,
    out: *mut *mut FsipPolicy,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        // SAFETY: see function docs.
        let b = unsafe { mem::bytes(json, len, "json") }?;
        let h = FsipPolicy::new_handle(Policy::from_json(b)?);
        // SAFETY: see function docs.
        unsafe { handle::write(out, h) }
    })
}

/// Frees a policy and sets `*p` to NULL.
///
/// # Safety
/// `p` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_policy_free(p: *mut *mut FsipPolicy) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(p) });
}

/// May the server `origin` (`https://host[:port]`) be added? `server_id`
/// (NULL allowed) is the ID the server states. Writes
/// `{"zone", "managed", "expected_server_id"}`; `FSIP_STATUS_ERR_POLICY` if forbidden.
///
/// # Safety
/// Pointers as documented; free `out_json`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_policy_check_server(
    p: *const FsipPolicy,
    origin: *const c_char,
    server_id: *const c_char,
    out_json: *mut *mut c_char,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset_string(out_json) };
    status::run(|| {
        // SAFETY: see function docs.
        let (pol, o, sid) = unsafe {
            (
                handle::get(p)?,
                mem::string(origin, "origin")?,
                mem::opt_string(server_id, "server_id")?,
            )
        };
        let id = sid.map(parse_server_id).transpose()?;
        let d = pol.inner.check_server(o, id.as_ref())?;
        let out = json!({
            "zone": d.zone,
            "managed": d.managed,
            "expected_server_id": d.expected_server_id.map(|i| i.to_string()),
        });
        // SAFETY: see function docs.
        unsafe { mem::write_json(out_json, &out) }
    })
}

/// May `url` be loaded (HTTPS required, exceptions only via policy)?
///
/// # Safety
/// Pointers as documented.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_policy_check_transport(
    p: *const FsipPolicy,
    url: *const c_char,
) -> FsipStatus {
    status::run(|| {
        // SAFETY: see function docs.
        let (pol, u) = unsafe { (handle::get(p)?, mem::string(url, "url")?) };
        pol.inner.check_transport(u)?;
        Ok(())
    })
}

/// Checks install steps (JSON list) before the first step; unknown
/// steps are always forbidden.
///
/// # Safety
/// Pointers as documented.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_policy_check_install_steps(
    p: *const FsipPolicy,
    steps_json: *const c_char,
) -> FsipStatus {
    status::run(|| {
        // SAFETY: see function docs.
        let (pol, s) = unsafe { (handle::get(p)?, mem::string(steps_json, "steps_json")?) };
        let steps: Vec<InstallStep> = from_json(s, "steps_json")?;
        pol.inner.check_install_steps(&steps)?;
        Ok(())
    })
}

/// Checks the install steps of a verified release against the policy.
///
/// # Safety
/// Pointers as documented.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_policy_check_release(
    p: *const FsipPolicy,
    r: *const FsipRelease,
) -> FsipStatus {
    status::run(|| {
        // SAFETY: see function docs.
        let (pol, rel) = unsafe { (handle::get(p)?, handle::get(r)?) };
        let steps = rel.inner.manifest.install_steps.clone().unwrap_or_default();
        pol.inner.check_install_steps(&steps)?;
        Ok(())
    })
}
