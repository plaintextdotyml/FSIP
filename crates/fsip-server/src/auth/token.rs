//! Verification of access tokens (JWT, RFC 9068) against the own issuer (spec §5).

use std::sync::Arc;

use fsip_protocol::Cnf;
use serde::Deserialize;

use super::AuthError;
use super::introspect::{TokenIntrospector, active_claims};
use super::jwks::JwksSource;
use crate::jose::CompactJws;

/// `aud` as a string or a list.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn contains_any(&self, allowed: &[String]) -> bool {
        match self {
            Self::One(a) => allowed.iter().any(|x| x == a),
            Self::Many(v) => v.iter().any(|a| allowed.iter().any(|x| x == a)),
        }
    }
}

/// Claims of an access token, as far as FSIP needs them.
#[derive(Debug, Clone, Deserialize)]
pub struct AccessClaims {
    /// Issuer.
    pub iss: String,
    /// Subject.
    pub sub: String,
    aud: Audience,
    /// Expiry.
    pub exp: i64,
    /// Not before.
    #[serde(default)]
    pub nbf: Option<i64>,
    /// Issued.
    #[serde(default)]
    pub iat: Option<i64>,
    /// Binding.
    #[serde(default)]
    pub cnf: Option<Cnf>,
    /// Scope (space-separated).
    #[serde(default)]
    pub scope: Option<String>,
    /// Groups.
    #[serde(default)]
    pub groups: Option<Vec<String>>,
    /// Display name.
    #[serde(default)]
    pub name: Option<String>,
    /// Strength of the sign-in.
    #[serde(default)]
    pub acr: Option<String>,
    /// Sign-in time.
    #[serde(default)]
    pub auth_time: Option<i64>,
}

/// Where the authenticity of a token comes from.
#[derive(Clone)]
pub enum TokenSource {
    /// JWT, signature against the issuer's JWKS.
    Jwks(Arc<dyn JwksSource>),
    /// Opaque token, introspection (RFC 7662) at the issuer.
    Introspection(Arc<dyn TokenIntrospector>),
}

/// Verification rules for access tokens.
#[derive(Clone)]
pub struct TokenValidator {
    issuer: String,
    audiences: Vec<String>,
    source: TokenSource,
    leeway: i64,
}

impl std::fmt::Debug for TokenValidator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenValidator")
            .field("issuer", &self.issuer)
            .field("audiences", &self.audiences)
            .finish_non_exhaustive()
    }
}

impl TokenValidator {
    /// `audiences`: allowed values for `aud`: the base URL of this server
    /// (`auth.resource`, RFC 8707). Empty is not allowed.
    pub fn new(
        issuer: impl Into<String>,
        audiences: Vec<String>,
        jwks: Arc<dyn JwksSource>,
    ) -> Result<Self, AuthError> {
        Self::with_source(issuer, audiences, TokenSource::Jwks(jwks))
    }

    /// Like [`Self::new`], with any source (JWKS or introspection).
    pub fn with_source(
        issuer: impl Into<String>,
        audiences: Vec<String>,
        source: TokenSource,
    ) -> Result<Self, AuthError> {
        let issuer = issuer.into();
        if issuer.is_empty() {
            return Err(AuthError::Config("issuer missing"));
        }
        if audiences.is_empty() || audiences.iter().any(String::is_empty) {
            return Err(AuthError::Config("at least one audience (aud) required"));
        }
        Ok(Self {
            issuer,
            audiences,
            source,
            leeway: 30,
        })
    }

    /// Verifies authenticity (signature or introspection), `iss`, `aud`, `exp`, `nbf` and the type.
    pub async fn validate(&self, token: &str, now: i64) -> Result<AccessClaims, AuthError> {
        let c = match &self.source {
            TokenSource::Jwks(jwks) => Self::verify_jwt(jwks.as_ref(), token).await?,
            TokenSource::Introspection(i) => {
                let v = active_claims(i.introspect(token).await?)?;
                serde_json::from_value(v).map_err(|_| AuthError::Token("introspection claims"))?
            }
        };
        self.check_claims(c, now)
    }

    async fn verify_jwt(jwks: &dyn JwksSource, token: &str) -> Result<AccessClaims, AuthError> {
        let jws = CompactJws::parse(token).map_err(AuthError::Jose)?;
        // A DPoP proof or an ID token is not an access token.
        match jws
            .header
            .typ
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            None | Some("at+jwt" | "application/at+jwt" | "jwt") => {}
            Some(_) => return Err(AuthError::Token("typ")),
        }
        let key = jwks.key(jws.header.kid.as_deref()).await?;
        jws.verify(&key).map_err(AuthError::Jose)?;
        jws.claims().map_err(AuthError::Jose)
    }

    /// Common mandatory checks of the claims (the same for every source).
    fn check_claims(&self, c: AccessClaims, now: i64) -> Result<AccessClaims, AuthError> {
        if c.iss != self.issuer {
            return Err(AuthError::Token("iss"));
        }
        if !c.aud.contains_any(&self.audiences) {
            return Err(AuthError::Token("aud does not name this server"));
        }
        if c.exp + self.leeway < now {
            return Err(AuthError::Token("expired"));
        }
        if c.nbf.is_some_and(|n| n - self.leeway > now)
            || c.iat.is_some_and(|i| i - self.leeway > now)
        {
            return Err(AuthError::Token("not yet valid"));
        }
        if c.sub.is_empty() {
            return Err(AuthError::Token("sub"));
        }
        Ok(c)
    }
}
