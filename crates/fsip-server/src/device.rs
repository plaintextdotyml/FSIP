//! Per-device entitlements (`device@1`, spec §8 "Per-device entitlements", change 2027-01-J2).
//!
//! * Base URL `{device}` with its own router: every request carries a DPoP proof
//!   **without** a token (RFC 9449 section 4.2: `htm`, `htu`, `iat`, `jti`, `nonce`, no
//!   `ath`) and **no** `Authorization` header. Checked are the signature, `htm`, `htu`,
//!   `iat` (±60 s), a unique `jti` and the server nonce; otherwise `401` with `DPoP-Nonce`.
//! * The holder is `device:<jkt>`. Before the first successful redemption there is no
//!   record and no signature (no signing oracle): `GET {device}/entitlements` → 404.
//! * `POST {me}/device-transfer` transfers all active, transferable entitlements to the
//!   signed-in account (statement signed by the device key), never the other way round.
//! * `DELETE {device}` deletes all entitlements and data of the device at the server.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{FromRequestParts, OriginalUri, Path, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use fsip_protocol::device::{PROOF_MAX_SKEW, TRANSFER_MAX_AGE, TRANSFER_TYP, TransferClaims};
use fsip_protocol::{Cnf, EndedReason, Sha256Hash};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;

use crate::auth::{Authenticated, Principal};
use crate::context::{Ctx, FsipContext};
use crate::entitlements::{DSSE_JSON, NS_NON_TRANSFERABLE, items_bytes, redeem_for, signed_head};
use crate::error::{ApiError, ApiResult};
use crate::idempotency::{self, Reply};
use crate::jose::CompactJws;
use crate::ratelimit::{Scope, client_ip};

/// Length of a nonce window (seconds).
pub const NONCE_WINDOW: i64 = 300;

/// Verified device key of a request to `{device}`.
#[derive(Debug, Clone)]
pub struct DeviceHolder(pub Principal);

impl std::ops::Deref for DeviceHolder {
    type Target = Principal;
    fn deref(&self) -> &Principal {
        &self.0
    }
}

#[derive(Debug, Clone)]
struct VerifiedDevice(Principal);

impl<S: Send + Sync> FromRequestParts<S> for DeviceHolder {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<VerifiedDevice>()
            .map(|v| Self(v.0.clone()))
            .ok_or_else(|| ApiError::Unauthorized("route without device check".into()))
    }
}

fn nonce_for(ctx: &FsipContext, window: i64) -> String {
    let mut mac = match Hmac::<Sha256>::new_from_slice(&ctx.secrets.rollout_secret) {
        Ok(m) => m,
        Err(_) => return String::new(),
    };
    mac.update(b"fsip device nonce v1|");
    mac.update(window.to_string().as_bytes());
    URL_SAFE_NO_PAD.encode(&mac.finalize().into_bytes()[..18])
}

/// Current server nonce (changes every [`NONCE_WINDOW`] seconds; the previous one stays
/// valid for one window).
pub fn current_nonce(ctx: &FsipContext) -> String {
    nonce_for(ctx, ctx.now().div_euclid(NONCE_WINDOW))
}

fn nonce_ok(ctx: &FsipContext, n: &str) -> bool {
    let w = ctx.now().div_euclid(NONCE_WINDOW);
    !n.is_empty() && (n == nonce_for(ctx, w) || n == nonce_for(ctx, w - 1))
}

#[derive(Debug, Deserialize)]
struct ProofClaims {
    jti: String,
    htm: String,
    htu: String,
    iat: i64,
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default)]
    ath: Option<String>,
}

/// Reason for a rejection (only in the log; externally `401`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProofError {
    /// Proof missing or accompanied by an `Authorization` header.
    Missing,
    /// Nonce missing or expired (response with a new `DPoP-Nonce`).
    Nonce,
    /// Other error (signature, `htm`, `htu`, `iat`, `jti`, `ath`).
    Invalid(&'static str),
}

/// Verifies a device proof and returns the holder.
pub fn verify_proof(
    ctx: &FsipContext,
    proof: &str,
    method: &str,
    htu: &str,
) -> Result<Principal, ProofError> {
    let jws = CompactJws::parse(proof).map_err(|_| ProofError::Invalid("jws"))?;
    if jws.header.typ.as_deref() != Some("dpop+jwt") {
        return Err(ProofError::Invalid("typ"));
    }
    if jws.header.alg != "ES256" {
        return Err(ProofError::Invalid("alg"));
    }
    let jwk = jws.header.jwk.as_ref().ok_or(ProofError::Invalid("jwk"))?;
    if jwk.has_private_part() {
        return Err(ProofError::Invalid("private key"));
    }
    jws.verify(jwk)
        .map_err(|_| ProofError::Invalid("signature"))?;
    let c: ProofClaims = jws.claims().map_err(|_| ProofError::Invalid("claims"))?;
    if c.ath.is_some() {
        return Err(ProofError::Invalid("ath without token"));
    }
    if c.jti.is_empty() || c.jti.len() > 256 {
        return Err(ProofError::Invalid("jti"));
    }
    if !c.htm.eq_ignore_ascii_case(method) {
        return Err(ProofError::Invalid("htm"));
    }
    if crate::auth::dpop::normalize_htu(&c.htu) != crate::auth::dpop::normalize_htu(htu) {
        return Err(ProofError::Invalid("htu"));
    }
    let now = ctx.now();
    if (c.iat - now).abs() > PROOF_MAX_SKEW {
        return Err(ProofError::Invalid("iat"));
    }
    if !c.nonce.as_deref().is_some_and(|n| nonce_ok(ctx, n)) {
        return Err(ProofError::Nonce);
    }
    let jkt = jwk.thumbprint().map_err(|_| ProofError::Invalid("jwk"))?;
    // Remember only after all other checks (invalid proofs do not fill the cache).
    if !ctx.stores.replay.insert_new(
        &format!("device:{jkt}:{}", c.jti),
        now + 2 * PROOF_MAX_SKEW,
        now,
    ) {
        return Err(ProofError::Invalid("jti reused"));
    }
    Ok(Principal {
        sub: fsip_protocol::device::holder(&jkt),
        cnf: Cnf {
            jkt: Some(jkt),
            x5t_s256: None,
        },
        token_exp: now + 60,
        scope: Vec::new(),
        groups: Vec::new(),
        display_name: None,
        acr: None,
        auth_time: None,
    })
}

fn unauthorized(ctx: &FsipContext, nonce_error: bool) -> Response {
    let mut r = ApiError::Unauthorized("device proof".into()).into_response();
    let h = r.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&current_nonce(ctx)) {
        h.insert("dpop-nonce", v);
    }
    let www = if nonce_error {
        "DPoP algs=\"ES256\", error=\"use_dpop_nonce\""
    } else {
        "DPoP algs=\"ES256\", error=\"invalid_dpop_proof\""
    };
    h.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static(www));
    r
}

/// Middleware in front of all routes under `{device}`.
pub async fn require_device(State(ctx): State<Ctx>, req: Request, next: Next) -> Response {
    let (mut parts, body) = req.into_parts();
    if parts.headers.contains_key(header::AUTHORIZATION) {
        // No token to `{device}` (spec §5.11); a token here is a client error.
        return unauthorized(&ctx, false);
    }
    let mut proofs = parts.headers.get_all("dpop").iter();
    let proof = match (proofs.next(), proofs.next()) {
        (Some(v), None) => v.to_str().ok().map(str::to_owned),
        _ => None,
    };
    let Some(proof) = proof else {
        return unauthorized(&ctx, true);
    };
    let path = parts
        .extensions
        .get::<OriginalUri>()
        .map_or_else(|| parts.uri.path().to_owned(), |o| o.0.path().to_owned());
    let htu = format!("{}{path}", ctx.settings.public_url);
    match verify_proof(&ctx, &proof, parts.method.as_str(), &htu) {
        Ok(p) => {
            parts.extensions.insert(VerifiedDevice(p));
            let mut resp = next.run(Request::from_parts(parts, body)).await;
            let h = resp.headers_mut();
            if let Ok(v) = HeaderValue::from_str(&current_nonce(&ctx)) {
                h.insert("dpop-nonce", v);
            }
            h.insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-store"),
            );
            resp
        }
        Err(ProofError::Nonce | ProofError::Missing) => unauthorized(&ctx, true),
        Err(ProofError::Invalid(why)) => {
            tracing::info!(reason = why, "device proof rejected");
            unauthorized(&ctx, false)
        }
    }
}

/// Router under `{device}` (only with the `device` profile).
pub fn router(ctx: Ctx) -> axum::Router {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/", axum::routing::delete(delete_device))
        .route("/redeem", post(post_redeem))
        .route("/entitlements", get(get_head))
        .route("/entitlements/items/{hash}", get(get_items))
        .route("/keys/{item}", get(get_keys))
        .route(
            "/space-keys/{space}",
            get(crate::spaces::get_space_keys_device),
        )
        .fallback(|| async { ApiError::NotFound })
        .layer(axum::middleware::from_fn_with_state(
            ctx.clone(),
            require_device,
        ))
        .with_state(ctx)
}

fn has_record(ctx: &FsipContext, holder: &str) -> ApiResult<bool> {
    let set = ctx.stores.entitlements.get(holder)?;
    Ok(set.revision > 0 || !set.items.is_empty())
}

fn dsse(body: Vec<u8>) -> Response {
    let mut r = (StatusCode::OK, body).into_response();
    r.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(DSSE_JSON));
    r
}

/// `POST {device}/redeem`.
pub async fn post_redeem(
    State(ctx): State<Ctx>,
    who: DeviceHolder,
    parts: Parts,
    body: Bytes,
) -> Response {
    let ip = client_ip(&parts, &ctx.settings.trusted_proxies);
    if let Err(e) = ctx
        .limiter
        .check_account_and_ip(Scope::Redeem, &who.sub, &ip, ctx.now_ms())
    {
        return e.into_response();
    }
    let scope = format!("redeem:{}", who.sub);
    idempotency::run(
        ctx.stores.idempotency.as_ref(),
        &scope,
        &parts.headers,
        &body,
        ctx.now(),
        || async { redeem_for(&ctx, &who, "device", &ip, &body) },
    )
    .await
}

/// `GET {device}/entitlements`: 404 before the first redemption (no signature, no record).
pub async fn get_head(State(ctx): State<Ctx>, who: DeviceHolder) -> ApiResult<Response> {
    ctx.limiter.check(Scope::Me, &who.sub, ctx.now_ms())?;
    if !has_record(&ctx, &who.sub)? {
        return Err(ApiError::NotFound);
    }
    let set = ctx.stores.entitlements.get(&who.sub)?;
    Ok(dsse(signed_head(&ctx, &who, &set)?.file))
}

/// `GET {device}/entitlements/items/{hash}`.
pub async fn get_items(
    State(ctx): State<Ctx>,
    who: DeviceHolder,
    Path(hash): Path<String>,
) -> ApiResult<Response> {
    let hex = hash.strip_prefix("sha256:").unwrap_or(&hash);
    let hex = hex.strip_suffix(".json").unwrap_or(hex);
    let wanted = Sha256Hash::from_hex(hex).map_err(|_| ApiError::NotFound)?;
    let set = ctx.stores.entitlements.get(&who.sub)?;
    let bytes = items_bytes(&set)?;
    if !wanted.matches(&bytes) {
        return Err(ApiError::NotFound);
    }
    let mut r = (StatusCode::OK, bytes).into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    Ok(r)
}

/// `GET {device}/keys/{item}`.
pub async fn get_keys(
    State(ctx): State<Ctx>,
    who: DeviceHolder,
    Path(item): Path<String>,
) -> ApiResult<Response> {
    ctx.limiter.check(Scope::Me, &who.sub, ctx.now_ms())?;
    let signed = crate::keys::release_keys(&ctx, &who, &fsip_protocol::ItemId::new(item))?;
    Ok(dsse(signed.file))
}

/// `DELETE {device}`: deletes all entitlements and data of this device.
pub async fn delete_device(State(ctx): State<Ctx>, who: DeviceHolder) -> ApiResult<StatusCode> {
    ctx.stores.entitlements.delete_holder(&who.sub)?;
    for (k, _) in ctx
        .stores
        .docs
        .doc_list(NS_NON_TRANSFERABLE, &format!("{}|", who.sub))?
    {
        ctx.stores.docs.doc_delete(NS_NON_TRANSFERABLE, &k)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Checks a transfer statement (spec §8 "Per-device entitlements" item 7). Returns the holder.
pub fn verify_transfer(ctx: &FsipContext, assertion: &str, to_sub: &str) -> ApiResult<String> {
    let bad = |m: &str| ApiError::InvalidRequest(format!("assertion: {m}"));
    let jws = CompactJws::parse(assertion).map_err(|_| bad("jws"))?;
    if jws.header.typ.as_deref() != Some(TRANSFER_TYP) || jws.header.alg != "ES256" {
        return Err(bad("typ/alg"));
    }
    let jwk = jws.header.jwk.as_ref().ok_or_else(|| bad("jwk"))?;
    if jwk.has_private_part() {
        return Err(bad("jwk"));
    }
    jws.verify(jwk).map_err(|_| bad("signature"))?;
    let c: TransferClaims = jws.claims().map_err(|_| bad("claims"))?;
    let jkt = jwk.thumbprint().map_err(|_| bad("jwk"))?;
    if c.sub != fsip_protocol::device::holder(&jkt) {
        return Err(bad("sub does not match the key"));
    }
    if c.to != to_sub {
        return Err(ApiError::Forbidden(
            "statement for a different account".into(),
        ));
    }
    if c.aud != ctx.server_id.to_string() {
        return Err(bad("aud"));
    }
    let now = ctx.now();
    if c.iat > now + PROOF_MAX_SKEW || now - c.iat > TRANSFER_MAX_AGE {
        return Err(bad("iat"));
    }
    if c.jti.is_empty() || c.jti.len() > 256 {
        return Err(bad("jti"));
    }
    if !ctx.stores.replay.insert_new(
        &format!("transfer:{jkt}:{}", c.jti),
        now + TRANSFER_MAX_AGE + PROOF_MAX_SKEW,
        now,
    ) {
        return Err(bad("jti reused"));
    }
    Ok(c.sub)
}

fn transfer(ctx: &FsipContext, who: &Authenticated, body: &[u8]) -> ApiResult<Reply> {
    let req: fsip_protocol::device::TransferRequest =
        serde_json::from_slice(body).map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
    let holder = verify_transfer(ctx, &req.assertion, &who.sub)?;
    let device = ctx.stores.entitlements.get(&holder)?;
    let account = ctx.stores.entitlements.get(&who.sub)?;
    let now = ctx.now_utc();
    for e in device.items.iter().filter(|e| e.is_active()) {
        let pinned = ctx
            .stores
            .docs
            .doc_get(NS_NON_TRANSFERABLE, &format!("{holder}|{}", e.item))?
            .is_some();
        if pinned {
            continue;
        }
        let owned = account
            .items
            .iter()
            .any(|a| a.item == e.item && a.is_active());
        if !owned {
            crate::entitlements::grant(ctx, &who.sub, e.clone())?;
        }
        ctx.stores
            .entitlements
            .revoke(&holder, &e.item, EndedReason::Transferred, now)?;
    }
    let set = ctx.stores.entitlements.get(&who.sub)?;
    Ok(Reply::bytes(
        StatusCode::OK,
        DSSE_JSON,
        signed_head(ctx, who, &set)?.file,
    ))
}

/// `POST {me}/device-transfer` with `Idempotency-Key`.
pub async fn post_transfer(
    State(ctx): State<Ctx>,
    who: Authenticated,
    parts: Parts,
    body: Bytes,
) -> Response {
    let scope = format!("device-transfer:{}", who.sub);
    let ctx2: Arc<FsipContext> = ctx.clone();
    let b = body.clone();
    idempotency::run(
        ctx.stores.idempotency.as_ref(),
        &scope,
        &parts.headers,
        &body,
        ctx.now(),
        || async move { transfer(&ctx2, &who, &b) },
    )
    .await
}
