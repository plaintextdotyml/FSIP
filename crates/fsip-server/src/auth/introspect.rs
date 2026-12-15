//! Token verification via introspection (RFC 7662) for authorization servers that
//! issue opaque (non-JWT) access tokens.
//!
//! The authorization server's response only replaces the signature check. The server
//! then checks `iss`, `aud`, `exp`, `sub` and the binding (`cnf`) exactly
//! as for JWT tokens; an introspection source cannot turn these duties off.

use std::future::Future;
use std::pin::Pin;

use super::AuthError;

/// Return type of [`TokenIntrospector::introspect`]: the JSON response (RFC 7662).
pub type IntrospectFuture<'a> =
    Pin<Box<dyn Future<Output = Result<serde_json::Value, AuthError>> + Send + 'a>>;

/// Asks the authorization server about a token.
pub trait TokenIntrospector: Send + Sync {
    /// Response for `token`. Only `"active": true` counts; everything else is rejected.
    fn introspect<'a>(&'a self, token: &'a str) -> IntrospectFuture<'a>;
}

/// Checks the basic form of a response and returns the claims.
pub(crate) fn active_claims(v: serde_json::Value) -> Result<serde_json::Value, AuthError> {
    if v.get("active").and_then(serde_json::Value::as_bool) != Some(true) {
        return Err(AuthError::Token("introspection: not active"));
    }
    Ok(v)
}

#[cfg(feature = "jwks-http")]
pub use http::HttpIntrospection;

#[cfg(feature = "jwks-http")]
mod http {
    use super::{AuthError, IntrospectFuture, TokenIntrospector};

    const MAX_BYTES: usize = 64 * 1024;

    /// Introspection over HTTPS with client authentication (`client_secret_basic`).
    pub struct HttpIntrospection {
        endpoint: String,
        client_id: String,
        client_secret: zeroize::Zeroizing<String>,
        client: reqwest::Client,
    }

    impl std::fmt::Debug for HttpIntrospection {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("HttpIntrospection")
                .field("endpoint", &self.endpoint)
                .field("client_id", &self.client_id)
                .finish_non_exhaustive()
        }
    }

    impl HttpIntrospection {
        /// New client. `endpoint` MUST be `https://` (except for loopback addresses).
        pub fn new(
            endpoint: impl Into<String>,
            client_id: impl Into<String>,
            client_secret: impl Into<String>,
            client: reqwest::Client,
        ) -> Result<Self, AuthError> {
            let endpoint = endpoint.into();
            let u =
                url::Url::parse(&endpoint).map_err(|_| AuthError::Config("introspection URL"))?;
            let local = u.host_str().is_some_and(crate::transport::is_loopback_host);
            if u.scheme() != "https" && !(u.scheme() == "http" && local) {
                return Err(AuthError::Config("introspection only over HTTPS"));
            }
            Ok(Self {
                endpoint,
                client_id: client_id.into(),
                client_secret: zeroize::Zeroizing::new(client_secret.into()),
                client,
            })
        }
    }

    impl TokenIntrospector for HttpIntrospection {
        fn introspect<'a>(&'a self, token: &'a str) -> IntrospectFuture<'a> {
            Box::pin(async move {
                let resp = self
                    .client
                    .post(&self.endpoint)
                    .basic_auth(&self.client_id, Some(self.client_secret.as_str()))
                    .form(&[("token", token), ("token_type_hint", "access_token")])
                    .send()
                    .await
                    .map_err(|e| AuthError::Jwks(e.to_string()))?;
                if !resp.status().is_success() {
                    return Err(AuthError::Jwks(format!("HTTP {}", resp.status())));
                }
                let bytes = resp
                    .bytes()
                    .await
                    .map_err(|e| AuthError::Jwks(e.to_string()))?;
                if bytes.len() > MAX_BYTES {
                    return Err(AuthError::Jwks("response too large".into()));
                }
                serde_json::from_slice(&bytes).map_err(|e| AuthError::Jwks(e.to_string()))
            })
        }
    }
}
