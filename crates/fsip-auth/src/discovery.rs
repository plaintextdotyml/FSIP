//! OpenID Connect Discovery (`/.well-known/openid-configuration`).

use serde::{Deserialize, Serialize};

use crate::error::{AuthError, Result};
use crate::http::{AuthHttp, HttpRequest};

/// Required metadata of the authorization server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderMetadata {
    /// Issuer, MUST match `auth.issuer`.
    pub issuer: String,
    /// Authorization endpoint.
    pub authorization_endpoint: String,
    /// Token endpoint.
    pub token_endpoint: String,
    /// Revocation (RFC 7009).
    pub revocation_endpoint: Option<String>,
    /// Supported DPoP algorithms.
    pub dpop_signing_alg_values_supported: Option<Vec<String>>,
    /// Supported PKCE methods.
    pub code_challenge_methods_supported: Option<Vec<String>>,
    /// Supported `prompt` values (for `create`).
    pub prompt_values_supported: Option<Vec<String>>,
}

fn trim(s: &str) -> &str {
    s.trim_end_matches('/')
}

/// Is the URL allowed for credentials? HTTPS; HTTP only on loopback, if allowed.
pub fn secure_endpoint(u: &str, allow_http_loopback: bool) -> bool {
    let Ok(url) = url::Url::parse(u) else {
        return false;
    };
    match url.scheme() {
        "https" => url.host_str().is_some(),
        "http" if allow_http_loopback => {
            matches!(
                url.host(),
                Some(url::Host::Ipv4(ip)) if ip.is_loopback()
            ) || matches!(url.host(), Some(url::Host::Ipv6(ip)) if ip.is_loopback())
                || url.host_str() == Some("localhost")
        }
        _ => false,
    }
}

/// Fetches and checks the issuer's discovery document.
pub async fn discover<H: AuthHttp>(
    http: &H,
    issuer: &str,
    allow_http_loopback: bool,
) -> Result<ProviderMetadata> {
    if !secure_endpoint(issuer, allow_http_loopback) {
        return Err(AuthError::Discovery(format!(
            "issuer {issuer} is not HTTPS"
        )));
    }
    let url = format!("{}/.well-known/openid-configuration", trim(issuer));
    let resp = http.send(HttpRequest::get(&url)).await?;
    if resp.status != 200 {
        return Err(AuthError::Status {
            status: resp.status,
            url,
        });
    }
    let m: ProviderMetadata = serde_json::from_slice(&resp.body)?;
    if trim(&m.issuer) != trim(issuer) {
        return Err(AuthError::Discovery(format!(
            "discovery names issuer {} instead of {issuer}",
            m.issuer
        )));
    }
    for e in [
        Some(&m.authorization_endpoint),
        Some(&m.token_endpoint),
        m.revocation_endpoint.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if !secure_endpoint(e, allow_http_loopback) {
            return Err(AuthError::Discovery(format!("endpoint {e} is not HTTPS")));
        }
    }
    if let Some(methods) = &m.code_challenge_methods_supported {
        if !methods.iter().any(|x| x == "S256") {
            return Err(AuthError::Discovery("PKCE S256 not supported".into()));
        }
    }
    Ok(m)
}
