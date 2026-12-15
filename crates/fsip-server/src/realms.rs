//! Members area (`realms@1`, only `members`; spec §6 "Members area", spec §7
//! "Fetching protected files", change 2027-01-E).
//!
//! * Every request under `{realms}/` is checked **before** area and path are
//!   evaluated: mode `token` (access token with DPoP as at `{me}`) or mode `grant`
//!   (`fsip_grant` from `POST {me}/realm-grant`). Without valid sign-in always `401`, even
//!   for unknown files (spec §9).
//! * Area IDs other than `members` are reserved: after the check `404` with the
//!   same body as for unknown files.
//! * Responses carry `Cache-Control: private` (content-addressed ones additionally `immutable`).
//! * `GET {me}/realm-pointer` returns the file signed at publishing
//!   `{realms}/members/pointer.json` (role `timestamp`, the same for all accounts).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use fsip_protocol::spaces::{MEMBERS, RealmGrant};

use crate::auth::{Authenticated, Authenticator};
use crate::blob::{BlobPath, BlobStore};
use crate::clock::SharedClock;
use crate::context::Ctx;
use crate::error::{ApiError, ApiResult};
use crate::jose::{CompactJws, Jwk};
use crate::ratelimit::Scope;

/// Type of the area grants (deliberately different from chunk grants: a grant of one
/// never opens the other).
pub const REALM_GRANT_TYP: &str = "fsip-realm-grant+jwt";
/// Validity of an area grant (spec §7: 5 to 15 minutes, at most 60).
pub const REALM_GRANT_TTL: i64 = 900;

/// State of the guard in front of `{realms}`.
pub struct RealmGuard {
    /// Prefix `{realms}/` (path, with a trailing slash).
    pub prefix: String,
    /// Token check as at `{me}`.
    pub auth: Arc<Authenticator>,
    /// Public key for `fsip_grant`.
    pub grant_key: Jwk,
    /// Clock.
    pub clock: SharedClock,
}

impl std::fmt::Debug for RealmGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RealmGuard")
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}

/// Verifies an area grant.
pub fn verify_realm_grant(public: &Jwk, grant: &str, now: i64) -> bool {
    let Ok(jws) = CompactJws::parse(grant) else {
        return false;
    };
    if jws.header.typ.as_deref() != Some(REALM_GRANT_TYP) || jws.verify(public).is_err() {
        return false;
    }
    jws.claims::<serde_json::Value>().ok().is_some_and(|c| {
        c.get("realm").and_then(serde_json::Value::as_str) == Some(MEMBERS)
            && c.get("exp")
                .and_then(serde_json::Value::as_i64)
                .is_some_and(|exp| exp >= now)
    })
}

fn is_content_addressed(rest: &str) -> bool {
    rest.rsplit('/').next().is_some_and(|f| {
        let stem = f.strip_suffix(".json").unwrap_or(f);
        stem.len() == 64 && stem.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

/// Guard in front of static delivery: everything under `{realms}/` only after the check.
pub async fn guard_mw(State(g): State<Arc<RealmGuard>>, req: Request, next: Next) -> Response {
    let path = req.uri().path().to_owned();
    let Some(rest) = path.strip_prefix(&g.prefix) else {
        // Also protect `{realms}` without a slash.
        if path == g.prefix.trim_end_matches('/') {
            return ApiError::Unauthorized("realms".into()).into_response();
        }
        return next.run(req).await;
    };
    let rest = rest.to_owned();
    let grant = req.uri().query().and_then(|q| {
        url::form_urlencoded::parse(q.as_bytes())
            .find(|(k, _)| k == fsip_protocol::version::QUERY_FSIP_GRANT)
            .map(|(_, v)| v.into_owned())
    });
    let now = g.clock.now_unix();
    let (parts, body) = req.into_parts();
    let ok = match grant {
        Some(t) => verify_realm_grant(&g.grant_key, &t, now),
        None => g.auth.authenticate(&parts).await.is_ok(),
    };
    if !ok {
        return ApiError::Unauthorized("realms: sign-in missing".into()).into_response();
    }
    // Only after the check: only the `members` area (other IDs reserved).
    let realm = rest.split('/').next().unwrap_or_default();
    if realm != MEMBERS || rest.contains("..") {
        return ApiError::NotFound.into_response();
    }
    let req = Request::from_parts(parts, body);
    let mut resp = next.run(req).await;
    let cc = if resp.status().is_success() && is_content_addressed(&rest) {
        "private, max-age=31536000, immutable"
    } else if resp.status().is_success() {
        "private, max-age=10, must-revalidate"
    } else {
        "private, no-store"
    };
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cc));
    resp.headers_mut().insert(
        header::VARY,
        HeaderValue::from_static("Authorization, DPoP"),
    );
    resp
}

/// Read access to the published files (for `realm-pointer`).
#[derive(Clone)]
pub struct RealmFiles {
    /// Storage.
    pub store: Option<Arc<dyn BlobStore>>,
    /// Path `{realms}` without a leading slash, e.g. `fsip/realms`.
    pub base: String,
}

impl std::fmt::Debug for RealmFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RealmFiles")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

/// `GET {me}/realm-pointer`.
pub async fn get_realm_pointer(
    State(ctx): State<Ctx>,
    who: Authenticated,
    axum::Extension(files): axum::Extension<RealmFiles>,
) -> ApiResult<Response> {
    ctx.limiter
        .check(Scope::Me, &format!("sub:{}", who.sub), ctx.now_ms())?;
    let store = files.store.as_ref().ok_or(ApiError::NotFound)?;
    let path = BlobPath::parse(&format!("{}/{MEMBERS}/pointer.json", files.base))
        .ok_or(ApiError::NotFound)?;
    let bytes = store
        .get(&path)
        .await
        .map_err(ApiError::internal)?
        .ok_or(ApiError::NotFound)?;
    let mut r = (StatusCode::OK, bytes).into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    Ok(r)
}

/// `POST {me}/realm-grant` (without a body): grant for `members`, without account data.
pub async fn post_realm_grant(
    State(ctx): State<Ctx>,
    who: Authenticated,
) -> ApiResult<Json<RealmGrant>> {
    ctx.limiter
        .check(Scope::Me, &format!("sub:{}", who.sub), ctx.now_ms())?;
    let now = ctx.now();
    let exp = now + REALM_GRANT_TTL;
    let claims = serde_json::json!({
        "iss": ctx.settings.public_url, "realm": MEMBERS,
        "iat": now, "exp": exp, "jti": crate::ids::random_id(""),
    });
    let token = ctx
        .secrets
        .chunk_grant_key
        .sign(REALM_GRANT_TYP, &claims, false)
        .map_err(ApiError::internal)?;
    let g = RealmGrant {
        query: format!("{}={token}", fsip_protocol::version::QUERY_FSIP_GRANT),
        expires_at: fsip_protocol::UtcTime::from_unix(exp)
            .ok_or_else(|| ApiError::internal("time"))?,
    };
    g.validate().map_err(ApiError::internal)?;
    Ok(Json(g))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn character_kinds_are_separate() {
        let k = crate::jose::JwsSigner::ed25519_from_seed(&[3; 32]).unwrap();
        let realm = k
            .sign(
                REALM_GRANT_TYP,
                &serde_json::json!({"realm": "members", "exp": 100}),
                false,
            )
            .unwrap();
        assert!(verify_realm_grant(k.public_jwk(), &realm, 50));
        assert!(!verify_realm_grant(k.public_jwk(), &realm, 101));
        // A chunk grant opens no area and vice versa.
        let chunk = k
            .sign(
                crate::keys::GRANT_TYP,
                &serde_json::json!({"realm": "members", "exp": 100}),
                false,
            )
            .unwrap();
        assert!(!verify_realm_grant(k.public_jwk(), &chunk, 50));
        assert!(!crate::keys::verify_chunk_grant(k.public_jwk(), &realm, 50));
        let other = k
            .sign(
                REALM_GRANT_TYP,
                &serde_json::json!({"realm": "r-1", "exp": 100}),
                false,
            )
            .unwrap();
        assert!(!verify_realm_grant(k.public_jwk(), &other, 50));
    }
}
