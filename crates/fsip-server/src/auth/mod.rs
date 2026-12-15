//! Checking sign-in (spec §5, server guide §2): access token against the issuer's JWKS, binding via
//! DPoP (RFC 9449) or mTLS (RFC 8705).

pub mod dpop;
pub mod introspect;
pub mod jwks;
pub mod middleware;
pub mod mtls;
pub mod principal;
pub mod replay;
pub mod token;

use std::sync::Arc;

use axum::http::request::Parts;
use axum::http::{HeaderMap, header};
use fsip_protocol::Cnf;

pub use dpop::{DpopVerifier, DpopWindow};
pub use introspect::TokenIntrospector;
pub use jwks::{JwksSource, StaticJwks};
pub use mtls::{ClientCertBinding, NoMtls};
pub use principal::{Authenticated, Principal};
pub use replay::{MemoryReplayCache, ReplayCache};
pub use token::{AccessClaims, TokenSource, TokenValidator};

use crate::clock::SharedClock;
use crate::jose::JoseError;

/// Reasons to reject a request. Externally only `401 auth_required` is reported.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// Missing or malformed `Authorization` header.
    #[error("Authorization missing or malformed")]
    MissingToken,
    /// Invalid token.
    #[error("invalid token: {0}")]
    Token(&'static str),
    /// Invalid DPoP proof.
    #[error("invalid DPoP: {0}")]
    Dpop(&'static str),
    /// Binding missing or mismatched.
    #[error("binding: {0}")]
    Binding(&'static str),
    /// JOSE error.
    #[error("JOSE: {0}")]
    Jose(JoseError),
    /// Issuer key unknown.
    #[error("unknown key")]
    UnknownKey,
    /// JWKS cannot be loaded.
    #[error("JWKS: {0}")]
    Jwks(String),
    /// Misconfiguration.
    #[error("configuration: {0}")]
    Config(&'static str),
}

/// Credentials of a request, independent of the HTTP framework.
#[derive(Debug, Clone, Copy)]
pub struct RequestCredentials<'a> {
    /// Value of the `Authorization` header (`DPoP <token>` or `Bearer <token>`).
    pub authorization: &'a str,
    /// Value of the `DPoP` header (exactly one).
    pub dpop: Option<&'a str>,
    /// HTTP method.
    pub method: &'a str,
    /// Original path of the request (without query), e.g. `/fsip/me/session`.
    pub path: &'a str,
    /// SHA-256 thumbprint of the client certificate (mTLS), if present.
    pub client_cert_thumbprint: Option<&'a str>,
}

/// Bundles all checks for `{me}`.
#[derive(Clone)]
pub struct Authenticator {
    tokens: TokenValidator,
    dpop: DpopVerifier,
    mtls: Arc<dyn ClientCertBinding>,
    public_origin: String,
    clock: SharedClock,
}

impl std::fmt::Debug for Authenticator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Authenticator")
            .field("tokens", &self.tokens)
            .field("public_origin", &self.public_origin)
            .finish_non_exhaustive()
    }
}

fn single_header<'a>(h: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, AuthError> {
    let mut it = h.get_all(name).iter();
    match (it.next(), it.next()) {
        (None, _) => Ok(None),
        (Some(v), None) => v.to_str().map(Some).map_err(|_| AuthError::MissingToken),
        _ => Err(AuthError::Dpop("multiple headers")),
    }
}

impl Authenticator {
    /// `public_origin`: public address of the server (scheme, host, port) for `htu`.
    pub fn new(
        tokens: TokenValidator,
        dpop: DpopVerifier,
        mtls: Arc<dyn ClientCertBinding>,
        public_origin: &str,
        clock: SharedClock,
    ) -> Result<Self, AuthError> {
        let u = url::Url::parse(public_origin).map_err(|_| AuthError::Config("public_url"))?;
        Ok(Self {
            tokens,
            dpop,
            mtls,
            public_origin: u.origin().ascii_serialization(),
            clock,
        })
    }

    /// Checks a request completely and returns the identity.
    pub async fn authenticate(&self, parts: &Parts) -> Result<Principal, AuthError> {
        let authz = single_header(&parts.headers, header::AUTHORIZATION.as_str())?
            .ok_or(AuthError::MissingToken)?;
        let proof = single_header(&parts.headers, "dpop")?;
        // Under `nest` `parts.uri` is shortened; the original path is what counts.
        let path = parts
            .extensions
            .get::<axum::extract::OriginalUri>()
            .map_or_else(|| parts.uri.path().to_owned(), |o| o.0.path().to_owned());
        let thumb = self.mtls.thumbprint(parts);
        self.verify_request(&RequestCredentials {
            authorization: authz,
            dpop: proof,
            method: parts.method.as_str(),
            path: &path,
            client_cert_thumbprint: thumb.as_deref(),
        })
        .await
    }

    /// Checks the credentials of a request without an HTTP framework (e.g. for embedded
    /// servers or the C API): token, binding (DPoP or certificate) and `htu`.
    pub async fn verify_request(
        &self,
        req: &RequestCredentials<'_>,
    ) -> Result<Principal, AuthError> {
        let (scheme, token) = req
            .authorization
            .split_once(' ')
            .ok_or(AuthError::MissingToken)?;
        let token = token.trim();
        let now = self.clock.now_unix();
        let claims = self.tokens.validate(token, now).await?;
        let cnf = claims.cnf.clone().unwrap_or_default();
        if scheme.eq_ignore_ascii_case("DPoP") {
            let jkt = cnf
                .jkt
                .as_deref()
                .ok_or(AuthError::Binding("token without cnf.jkt"))?;
            let proof = req.dpop.ok_or(AuthError::Dpop("proof missing"))?;
            let htu = format!("{}{}", self.public_origin, req.path);
            self.dpop.verify(
                proof,
                &dpop::ProofContext {
                    method: req.method,
                    htu: &htu,
                    access_token: token,
                    expected_jkt: jkt,
                    now,
                },
            )?;
        } else if scheme.eq_ignore_ascii_case("Bearer") {
            // Bearer only with certificate binding; a DPoP token as Bearer is a downgrade.
            if cnf.jkt.is_some() {
                return Err(AuthError::Binding("DPoP token as Bearer"));
            }
            let expected = cnf
                .x5t_s256
                .as_deref()
                .ok_or(AuthError::Binding("unbound token"))?;
            if req.client_cert_thumbprint != Some(expected) {
                return Err(AuthError::Binding("client certificate does not match"));
            }
        } else {
            return Err(AuthError::MissingToken);
        }
        Ok(Principal {
            sub: claims.sub,
            cnf: Cnf {
                jkt: cnf.jkt,
                x5t_s256: cnf.x5t_s256,
            },
            token_exp: claims.exp,
            scope: claims
                .scope
                .map(|s| s.split_whitespace().map(str::to_owned).collect())
                .unwrap_or_default(),
            groups: claims.groups.unwrap_or_default(),
            display_name: claims.name,
            acr: claims.acr,
            auth_time: claims.auth_time,
        })
    }
}
