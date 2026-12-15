//! Issue entitlements heads and lists (role `entitlements`).

use std::ffi::c_char;

use fsip_protocol::{Cnf, Entitlement, PayloadKind, UtcTime};
use fsip_server::entitlements::{HeadParams, build_head, items_bytes};
use fsip_server::store::EntitlementSet;
use fsip_trust::sign::sign_json;

use crate::common::{from_json, parse_server_id};
use crate::handle;
use crate::mem::{self, FsipBuffer};
use crate::publish::keys::FsipKeyPair;
use crate::status::{self, FfiError, FsipStatus};

fn api(e: fsip_server::ApiError) -> FfiError {
    FfiError::new(FsipStatus::ErrInternal, e.to_string())
}

/// Issues an entitlements head and the matching list. `signer` is the
/// key of the `entitlements` role; `sub` the account; `cnf_jkt` the verified
/// DPoP thumbprint of the device (required: heads are always device-bound);
/// `items_json` the rights (list of entitlement objects); `revision` MUST increase
/// with every change. `ttl_secs` is clamped to 60 s–7 days,
/// `offline_ttl_secs` to at least `ttl_secs`. Writes the signed head file
/// and the list (bytes whose hash is in the head; serve at
/// `{me}/entitlements/items/<hex>`). Thread-safe.
///
/// # Safety
/// Pointers as documented (`rollout_seed` may be NULL); free the outputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_entitlements_issue(
    signer: *const FsipKeyPair,
    server_id: *const c_char,
    sub: *const c_char,
    cnf_jkt: *const c_char,
    revision: u64,
    items_json: *const c_char,
    ttl_secs: i64,
    offline_ttl_secs: i64,
    rollout_seed: *const c_char,
    out_head_file: *mut FsipBuffer,
    out_items: *mut FsipBuffer,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe {
        mem::reset_buffer(out_head_file);
        mem::reset_buffer(out_items);
    }
    status::run(|| {
        // SAFETY: see function docs.
        let (kp, sid, s, jkt, ij, seed) = unsafe {
            (
                handle::get(signer)?,
                mem::string(server_id, "server_id")?,
                mem::string(sub, "sub")?,
                mem::string(cnf_jkt, "cnf_jkt")?,
                mem::string(items_json, "items_json")?,
                mem::opt_string(rollout_seed, "rollout_seed")?,
            )
        };
        if s.is_empty() || jkt.is_empty() {
            return Err(FfiError::arg("sub and cnf_jkt must not be empty"));
        }
        let items: Vec<Entitlement> = from_json(ij, "items_json")?;
        let set = EntitlementSet { revision, items };
        let head = build_head(
            &HeadParams {
                server_id: parse_server_id(sid)?,
                sub: s,
                cnf: Cnf {
                    jkt: Some(jkt.to_owned()),
                    x5t_s256: None,
                },
                now: UtcTime::now_system(),
                ttl: ttl_secs,
                offline_ttl: offline_ttl_secs,
                rollout_seed: seed.map(str::to_owned),
            },
            &set,
        )
        .map_err(api)?;
        let file = sign_json(PayloadKind::Entitlements, &head, &[&kp.inner])?.file;
        let items = items_bytes(&set).map_err(api)?;
        // SAFETY: see function docs.
        unsafe {
            mem::write_buffer(out_head_file, file)?;
            mem::write_buffer(out_items, items)
        }
    })
}
