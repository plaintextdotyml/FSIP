//! Profile `entitlements` (spec §8): signed head, list via `items_hash`, redeeming.

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use fsip_protocol::{
    Entitlement, EntitlementSource, EntitlementsHead, EntitlementsItems, EventData, EventName,
    PayloadKind, Sha256Hash,
};
use fsip_trust::sign::{SignedFile, sign_json};
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::auth::{Authenticated, Principal};
use crate::context::{Ctx, FsipContext};
use crate::error::{ApiError, ApiResult};
use crate::idempotency::{self, Reply};
use crate::ratelimit::{Scope, client_ip};
use crate::store::{Claim, EntitlementSet, code_hash};

/// Media type of signed files.
pub const DSSE_JSON: &str = "application/json";

/// Bytes of the list, deterministic (sorted by item).
///
/// Entitlements to access areas (`spaces@1`) live in the same storage with the area ID
/// (`s-…`, never a valid item ID) and appear in the list under `spaces`.
pub fn items_bytes(set: &EntitlementSet) -> ApiResult<Vec<u8>> {
    let (spaces, mut items): (Vec<Entitlement>, Vec<Entitlement>) = set
        .items
        .iter()
        .cloned()
        .partition(|e| fsip_protocol::spaces::is_space_id(e.item.as_str()));
    items.sort_by(|a, b| a.item.as_str().cmp(b.item.as_str()));
    let mut spaces: Vec<fsip_protocol::spaces::SpaceEntitlement> = spaces
        .into_iter()
        .map(|e| fsip_protocol::spaces::SpaceEntitlement {
            space: e.item.to_string(),
            state: e.state.clone(),
            source: Some(e.source.clone()),
            valid_until: e.valid_until,
            ended_reason: e.ended_reason.clone(),
        })
        .collect();
    spaces.sort_by(|a, b| a.space.cmp(&b.space));
    serde_json::to_vec(&EntitlementsItems { items, spaces }).map_err(ApiError::internal)
}

fn rollout_seed(ctx: &FsipContext, sub: &str) -> ApiResult<String> {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(&ctx.secrets.rollout_secret).map_err(ApiError::internal)?;
    mac.update(sub.as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}

/// Details for an entitlements head (without secrets).
#[derive(Debug, Clone)]
pub struct HeadParams<'a> {
    /// Server-ID (`aud`).
    pub server_id: fsip_protocol::ServerId,
    /// Account.
    pub sub: &'a str,
    /// Device binding.
    pub cnf: fsip_protocol::Cnf,
    /// Now.
    pub now: fsip_protocol::UtcTime,
    /// Validity in seconds (clamped to 60 s to 7 days).
    pub ttl: i64,
    /// Offline validity in seconds (at least `ttl`).
    pub offline_ttl: i64,
    /// `rollout_seed`.
    pub rollout_seed: Option<String>,
}

/// Builds a head for the list `set` (shared by the server and the C API).
pub fn build_head(p: &HeadParams<'_>, set: &EntitlementSet) -> ApiResult<EntitlementsHead> {
    let ttl = p.ttl.clamp(60, 7 * 86_400);
    Ok(EntitlementsHead {
        aud: p.server_id,
        sub: p.sub.to_owned(),
        cnf: Some(p.cnf.clone()),
        revision: set.revision,
        issued_at: Some(p.now),
        expires: p.now.plus_seconds(ttl),
        offline_until: Some(p.now.plus_seconds(p.offline_ttl.max(ttl))),
        items_hash: Sha256Hash::of(&items_bytes(set)?),
        rollout_seed: p.rollout_seed.clone(),
        notices_seq: None,
    })
}

/// Builds and signs the head for an account (role `entitlements`, bound to
/// `aud`, `sub`, `cnf`).
pub fn signed_head(
    ctx: &FsipContext,
    who: &Principal,
    set: &EntitlementSet,
) -> ApiResult<SignedFile> {
    let head = build_head(
        &HeadParams {
            server_id: ctx.server_id,
            sub: &who.sub,
            cnf: who.cnf.clone(),
            now: ctx.now_utc(),
            ttl: ctx.settings.entitlements_ttl,
            offline_ttl: ctx.settings.offline_ttl,
            rollout_seed: Some(rollout_seed(ctx, &who.sub)?),
        },
        set,
    )?;
    sign_json(
        PayloadKind::Entitlements,
        &head,
        &[&ctx.secrets.entitlements_key],
    )
    .map_err(ApiError::internal)
}

fn no_store(body: Vec<u8>, content_type: &'static str) -> Response {
    let mut r = (StatusCode::OK, body).into_response();
    r.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    r.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    r
}

/// `GET {me}/entitlements`.
pub async fn get_head(State(ctx): State<Ctx>, who: Authenticated) -> ApiResult<Response> {
    ctx.limiter
        .check(Scope::Me, &format!("sub:{}", who.sub), ctx.now_ms())?;
    let set = ctx.stores.entitlements.get(&who.sub)?;
    Ok(no_store(signed_head(&ctx, &who, &set)?.file, DSSE_JSON))
}

/// `GET {me}/entitlements/items/{hash}`: only the account's current list.
pub async fn get_items(
    State(ctx): State<Ctx>,
    who: Authenticated,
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
    Ok(no_store(bytes, "application/json"))
}

/// Grants an entitlement, reports `entitlements.changed` and returns the new revision.
pub fn grant(ctx: &FsipContext, sub: &str, e: Entitlement) -> ApiResult<u64> {
    let revision = ctx.stores.entitlements.upsert(sub, e)?;
    ctx.events.publish(
        Some(sub),
        EventName::EntitlementsChanged,
        EventData {
            revision: Some(revision),
            ..EventData::default()
        },
    );
    Ok(revision)
}

/// Ends an entitlement (spec §8 "End of an entitlement"): the entry stays with its reason,
/// the revision increases, `entitlements.changed` is reported. Afterwards
/// `{me}/keys` and `chunk-grant` refuse with `entitlement_revoked`.
pub fn end(
    ctx: &FsipContext,
    sub: &str,
    item: &fsip_protocol::ItemId,
    reason: fsip_protocol::EndedReason,
) -> ApiResult<u64> {
    let revision = ctx
        .stores
        .entitlements
        .revoke(sub, item, reason, ctx.now_utc())?;
    ctx.events.publish(
        Some(sub),
        EventName::EntitlementsChanged,
        EventData {
            revision: Some(revision),
            ..EventData::default()
        },
    );
    Ok(revision)
}

/// Namespace: entitlements of a device that are not transferable (`device@1`).
pub const NS_NON_TRANSFERABLE: &str = "device.nt";

/// `POST {me}/redeem` (spec §8 "Redeeming", change 2027-01-J): the response is the new head.
/// Rate-limited per account and address; passphrases additionally per code and holder or code
/// and address. Failed attempts on a code count; from [`crate::store::PAUSE_AFTER_FAILURES`]
/// per day the code is paused for everyone.
pub async fn post_redeem(
    State(ctx): State<Ctx>,
    who: Authenticated,
    parts: axum::http::request::Parts,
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
    let headers: &HeaderMap = &parts.headers;
    idempotency::run(
        ctx.stores.idempotency.as_ref(),
        &scope,
        headers,
        &body,
        ctx.now(),
        || async { redeem_for(&ctx, &who, "account", &ip, &body) },
    )
    .await
}

/// Redeeming for a holder (`account`: account from the token, `device`: device key,
/// spec §8 "Per-device entitlements"). The response is the holder's new head.
pub fn redeem_for(
    ctx: &FsipContext,
    who: &Principal,
    holder_kind: &str,
    ip: &str,
    body: &[u8],
) -> ApiResult<Reply> {
    let req: fsip_protocol::orders::RedeemRequest =
        serde_json::from_slice(body).map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
    let code = fsip_protocol::link::normalize_code(&req.code)
        .ok_or_else(|| ApiError::InvalidRequest("code".into()))?;
    if req.passphrase.as_ref().is_some_and(|p| p.len() > 512) {
        return Err(ApiError::InvalidRequest("passphrase".into()));
    }
    let hash = code_hash(&code);
    let rec = ctx.stores.redeem.lookup(&hash)?.ok_or(ApiError::NotFound)?;
    let now = ctx.now_utc();
    if !rec.batch.allows(holder_kind) {
        return Err(ApiError::HolderNotAllowed);
    }
    if rec.revoked || rec.batch.revoked_at.is_some() || !rec.batch.in_window(now) {
        return Err(ApiError::CodeExpired);
    }
    if rec.paused {
        // Paused for everyone; says nothing about the number of attempts.
        return Err(ApiError::RateLimited { retry_after: 3600 });
    }
    if let Some(phc) = &rec.batch.passphrase_hash {
        let Some(given) = req.passphrase.as_deref() else {
            return Err(ApiError::PassphraseRequired);
        };
        let now_ms = ctx.now_ms();
        ctx.limiter.check(
            Scope::Passphrase,
            &format!("{hash}:sub:{}", who.sub),
            now_ms,
        )?;
        ctx.limiter
            .check(Scope::Passphrase, &format!("{hash}:ip:{ip}"), now_ms)?;
        if !passphrase_ok(phc, given) {
            ctx.stores.redeem.fail(&hash, ctx.now() / 86_400)?;
            return Err(ApiError::PassphraseInvalid);
        }
    }
    let set = ctx.stores.entitlements.get(&who.sub)?;
    let owns = |item: &str| {
        set.items.iter().any(|e| {
            e.item.as_str() == item && e.is_active() && e.source != EntitlementSource::Redeem
        })
    };
    let owned_elsewhere = rec.batch.items.iter().all(|g| owns(g.item.as_str()))
        && rec.batch.spaces.iter().all(|s| owns(s));
    if owned_elsewhere {
        // Nothing consumed: the holder already owns everything from another source (spec §8).
        return Err(ApiError::AlreadyOwned);
    }
    match ctx.stores.redeem.claim(&hash, &who.sub, ctx.now())? {
        Claim::Unknown => return Err(ApiError::NotFound),
        Claim::Exhausted => return Err(ApiError::CodeExhausted),
        Claim::Again => {}
        Claim::Claimed => {
            let until = rec.batch.right_until(now);
            for g in &rec.batch.items {
                let e = Entitlement {
                    item: g.item.clone(),
                    grant: g.grant.clone(),
                    source: EntitlementSource::Redeem,
                    channels: None,
                    valid_until: until,
                    on_revoke: rec.batch.on_revoke.clone(),
                    seat: None,
                    state: None,
                    ended_reason: None,
                    ended_at: None,
                };
                grant(ctx, &who.sub, e)?;
                if !rec.batch.transferable && holder_kind == "device" {
                    ctx.stores.docs.doc_put(
                        NS_NON_TRANSFERABLE,
                        &format!("{}|{}", who.sub, g.item),
                        b"1",
                    )?;
                }
            }
            for space in &rec.batch.spaces {
                let e = Entitlement {
                    item: fsip_protocol::ItemId::new(space),
                    grant: vec![fsip_protocol::Grant::Download],
                    source: EntitlementSource::Redeem,
                    channels: None,
                    valid_until: until,
                    on_revoke: None,
                    seat: None,
                    state: None,
                    ended_reason: None,
                    ended_at: None,
                };
                grant(ctx, &who.sub, e)?;
                if !rec.batch.transferable && holder_kind == "device" {
                    ctx.stores.docs.doc_put(
                        NS_NON_TRANSFERABLE,
                        &format!("{}|{space}", who.sub),
                        b"1",
                    )?;
                }
            }
        }
    }
    let set = ctx.stores.entitlements.get(&who.sub)?;
    let head = signed_head(ctx, who, &set)?;
    Ok(Reply::bytes(StatusCode::OK, DSSE_JSON, head.file))
}

/// Checks a passphrase against the Argon2id hash (PHC), after NFKC as when creating
/// (here: unchanged; the tools normalize before sending).
pub fn passphrase_ok(phc: &str, given: &str) -> bool {
    use argon2::PasswordVerifier as _;
    let Ok(parsed) = argon2::PasswordHash::new(phc) else {
        return false;
    };
    argon2::Argon2::default()
        .verify_password(given.as_bytes(), &parsed)
        .is_ok()
}

/// Argon2id hash (PHC) of a passphrase with a random salt.
pub fn passphrase_hash(passphrase: &str) -> ApiResult<String> {
    use argon2::PasswordHasher as _;
    let salt = argon2::password_hash::SaltString::generate(&mut rand_core::OsRng);
    argon2::Argon2::default()
        .hash_password(passphrase.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(ApiError::internal)
}
