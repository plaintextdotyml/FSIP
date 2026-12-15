//! Handing out content keys and chunk access grants, only after
//! checking the entitlement (spec §7, §8, server guide §2.2).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use fsip_protocol::{
    ChunkGrantRequest, ChunkGrantResponse, ContentKeyEntry, Grant, ItemId, KeysFile, PayloadKind,
};
use fsip_trust::sign::{SignedFile, sign_json};

use crate::auth::Authenticated;
use crate::context::{Ctx, FsipContext};
use crate::error::{ApiError, ApiResult};
use crate::jose::{CompactJws, Jwk};
use crate::ratelimit::Scope;

/// Checks whether the account has right `g` for `item` now.
///
/// Ended → `entitlement_revoked` (with reason), expired → `entitlement_expired`,
/// missing → `forbidden`. When in doubt, reject.
pub fn require_grant(ctx: &FsipContext, sub: &str, item: &ItemId, g: &Grant) -> ApiResult<()> {
    let set = ctx.stores.entitlements.get(sub)?;
    let e = set
        .items
        .iter()
        .find(|e| &e.item == item)
        .ok_or_else(|| ApiError::Forbidden("no entitlement for the item".into()))?;
    if !e.is_active() {
        return Err(ApiError::EntitlementRevoked {
            reason: e.ended_reason.clone(),
            at: e.ended_at,
        });
    }
    if !e.is_valid_at(ctx.now_utc()) {
        return Err(ApiError::EntitlementExpired);
    }
    if !e.has(g) {
        return Err(ApiError::Forbidden("right missing".into()));
    }
    Ok(())
}

/// The **only** way to keys: checks `download`, filters `release_at`
/// and signs the file (role `entitlements`, bound to `aud`/`sub`/`cnf`).
pub fn release_keys(
    ctx: &FsipContext,
    who: &crate::auth::Principal,
    item: &ItemId,
) -> ApiResult<SignedFile> {
    require_grant(ctx, &who.sub, item, &Grant::Download)?;
    let stored = ctx.stores.keys.keys_for(item)?;
    if stored.is_empty() {
        return Err(ApiError::NotFound);
    }
    let now = ctx.now_utc();
    let keys = stored
        .iter()
        .filter(|k| k.release_at.is_none_or(|t| t <= now))
        .map(|k| ContentKeyEntry {
            key_id: k.key_id.clone(),
            key: STANDARD.encode(k.key.open()),
        })
        .collect();
    let file = KeysFile {
        aud: ctx.server_id,
        sub: who.sub.clone(),
        cnf: Some(who.cnf.clone()),
        item: item.clone(),
        keys,
        expires: Some(now.plus_seconds(ctx.settings.keys_ttl)),
    };
    sign_json(PayloadKind::Keys, &file, &[&ctx.secrets.entitlements_key])
        .map_err(ApiError::internal)
}

/// `GET {me}/keys/{item}`.
pub async fn get_keys(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Path(item): Path<String>,
) -> ApiResult<Response> {
    ctx.limiter
        .check(Scope::Me, &format!("sub:{}", who.sub), ctx.now_ms())?;
    let signed = release_keys(&ctx, &who, &ItemId::new(item))?;
    let mut r = (StatusCode::OK, signed.file).into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    r.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(r)
}

/// Type of the access grants.
pub const GRANT_TYP: &str = "fsip-grant+jwt";

/// `POST {me}/chunk-grant` (spec §7): short-lived grant for the CDN, without account data.
pub async fn post_chunk_grant(
    State(ctx): State<Ctx>,
    who: Authenticated,
    Json(req): Json<ChunkGrantRequest>,
) -> ApiResult<Json<ChunkGrantResponse>> {
    ctx.limiter
        .check(Scope::Me, &format!("sub:{}", who.sub), ctx.now_ms())?;
    require_grant(&ctx, &who.sub, &req.item, &Grant::Download)?;
    let now = ctx.now();
    let exp = now + ctx.settings.chunk_grant_ttl;
    let claims = serde_json::json!({
        "iss": ctx.settings.public_url, "item": req.item, "seq": req.seq,
        "iat": now, "exp": exp, "jti": crate::ids::random_id(""),
    });
    let grant = ctx
        .secrets
        .chunk_grant_key
        .sign(GRANT_TYP, &claims, false)
        .map_err(ApiError::internal)?;
    let expires_at =
        fsip_protocol::UtcTime::from_unix(exp).ok_or_else(|| ApiError::internal("time"))?;
    Ok(Json(ChunkGrantResponse { grant, expires_at }))
}

/// Verifies an access grant (for the CDN or the built-in chunk protection).
pub fn verify_chunk_grant(public: &Jwk, grant: &str, now: i64) -> bool {
    let Ok(jws) = CompactJws::parse(grant) else {
        return false;
    };
    if jws.header.typ.as_deref() != Some(GRANT_TYP) || jws.verify(public).is_err() {
        return false;
    }
    jws.claims::<serde_json::Value>()
        .ok()
        .and_then(|c| c.get("exp").and_then(serde_json::Value::as_i64))
        .is_some_and(|exp| exp >= now)
}
