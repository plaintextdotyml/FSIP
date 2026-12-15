//! Access areas, level "server" (`spaces@1`, spec §6 "Access areas" item 12).
//!
//! * Area keys per epoch are stored sealed in the key store (like
//!   content keys; item = area ID, `key_id` = `epoch-<n>`).
//! * `GET {me}/space-keys/{space}` and `GET {device}/space-keys/{space}` hand them out only with
//!   an active entitlement (DSSE of role `entitlements`, bound to `aud`/`sub`/`cnf`).
//!   Unknown area and foreign area: the same response (404). Ended entitlement: 403
//!   `entitlement_revoked`.
//! * Sealed pieces, pointers and link files are ordinary public files under
//!   `{pub}` (static delivery).

use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use fsip_protocol::spaces::{EpochKey, SpaceKeysFile, is_space_id};
use fsip_protocol::{Grant, ItemId, PayloadKind};
use fsip_trust::sign::sign_json;

use crate::auth::{Authenticated, Principal};
use crate::context::{Ctx, FsipContext};
use crate::device::DeviceHolder;
use crate::error::{ApiError, ApiResult};
use crate::ratelimit::Scope;
use crate::store::{Sealed, StoredKey};

/// `key_id` of an epoch.
pub fn epoch_key_id(epoch: u32) -> String {
    format!("epoch-{epoch}")
}

/// Stores area keys (admin, when publishing level "server").
pub fn put_keys(ctx: &FsipContext, space: &str, keys: &[EpochKey]) -> ApiResult<usize> {
    if !is_space_id(space) {
        return Err(ApiError::InvalidRequest("space".into()));
    }
    let item = ItemId::new(space);
    let mut n = 0;
    for k in keys {
        let raw = STANDARD
            .decode(&k.key)
            .map_err(|_| ApiError::InvalidRequest("key".into()))?;
        let arr: [u8; 32] = raw
            .try_into()
            .map_err(|_| ApiError::InvalidRequest("key: 32 Bytes".into()))?;
        ctx.stores.keys.put(
            &item,
            StoredKey {
                key_id: epoch_key_id(k.epoch),
                release_at: None,
                key: Sealed::new(arr),
            },
        )?;
        n += 1;
    }
    Ok(n)
}

/// The only way to area keys: check the entitlement, then sign.
pub fn release_space_keys(ctx: &FsipContext, who: &Principal, space: &str) -> ApiResult<Vec<u8>> {
    if !is_space_id(space) {
        return Err(ApiError::NotFound);
    }
    let item = ItemId::new(space);
    let stored = ctx.stores.keys.keys_for(&item)?;
    // Unknown and without entitlement answer the same (no oracle for area IDs).
    let set = ctx.stores.entitlements.get(&who.sub)?;
    let Some(e) = set.items.iter().find(|e| e.item == item) else {
        return Err(ApiError::NotFound);
    };
    if stored.is_empty() {
        return Err(ApiError::NotFound);
    }
    if !e.is_active() {
        return Err(ApiError::EntitlementRevoked {
            reason: e.ended_reason.clone(),
            at: e.ended_at,
        });
    }
    crate::keys::require_grant(ctx, &who.sub, &item, &Grant::Download)?;
    let mut keys: Vec<EpochKey> = stored
        .iter()
        .filter_map(|k| {
            let epoch = k.key_id.strip_prefix("epoch-")?.parse().ok()?;
            Some(EpochKey {
                epoch,
                key: STANDARD.encode(k.key.open()),
            })
        })
        .collect();
    keys.sort_by_key(|k| k.epoch);
    let file = SpaceKeysFile {
        aud: ctx.server_id,
        sub: who.sub.clone(),
        cnf: Some(who.cnf.clone()),
        space: space.to_owned(),
        keys,
        issued_at: Some(ctx.now_utc()),
    };
    Ok(sign_json(
        PayloadKind::SpaceKeys,
        &file,
        &[&ctx.secrets.entitlements_key],
    )
    .map_err(ApiError::internal)?
    .file)
}

fn reply(body: Vec<u8>) -> Response {
    let mut r = (StatusCode::OK, body).into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    r.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    r
}

/// `GET {me}/space-keys/{space}`.
pub async fn get_space_keys_me(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path(space): Path<String>,
) -> ApiResult<Response> {
    ctx.limiter
        .check(Scope::Me, &format!("sub:{}", who.sub), ctx.now_ms())?;
    Ok(reply(release_space_keys(&ctx, &who, &space)?))
}

/// `GET {device}/space-keys/{space}`.
pub async fn get_space_keys_device(
    State(ctx): State<Ctx>,
    who: DeviceHolder,
    Path(space): Path<String>,
) -> ApiResult<Response> {
    ctx.limiter.check(Scope::Me, &who.sub, ctx.now_ms())?;
    Ok(reply(release_space_keys(&ctx, &who, &space)?))
}
