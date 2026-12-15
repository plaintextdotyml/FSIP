//! The verified identity of a request and the extractor that requires it.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use fsip_protocol::Cnf;

use crate::error::ApiError;

/// Who made a request; only from a fully verified token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    /// Subject (pseudonymous per server, spec §5).
    pub sub: String,
    /// Device binding that was verified (`jkt` for DPoP, `x5t#S256` for mTLS).
    pub cnf: Cnf,
    /// Expiry of the access token (Unix seconds); the personal SSE stream ends here.
    pub token_exp: i64,
    /// `scope` from the token.
    pub scope: Vec<String>,
    /// Groups.
    pub groups: Vec<String>,
    /// Display name.
    pub display_name: Option<String>,
    /// Strength of the sign-in.
    pub acr: Option<String>,
    /// Time of the sign-in (Unix seconds).
    pub auth_time: Option<i64>,
}

/// Internal marker: only [`crate::auth::middleware`] can create it, so no
/// other middleware can inject such an identity.
#[derive(Debug, Clone)]
pub(crate) struct Verified(pub(crate) Principal);

/// Extractor for handlers under `{me}`. Without a prior check by
/// [`crate::me::MeRouter`] it always fails with `401` (secure by default).
#[derive(Debug, Clone)]
pub struct Authenticated(pub Principal);

impl std::ops::Deref for Authenticated {
    type Target = Principal;
    fn deref(&self) -> &Principal {
        &self.0
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Authenticated {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Verified>()
            .map(|v| Self(v.0.clone()))
            .ok_or_else(|| ApiError::Unauthorized("route without token check".into()))
    }
}
