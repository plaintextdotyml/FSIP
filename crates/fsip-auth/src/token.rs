//! Token endpoint: code exchange, refresh with rotation, revocation (RFC 6749, 7009, 9449).

use serde::Deserialize;
use zeroize::Zeroizing;

use crate::discovery::ProviderMetadata;
use crate::dpop::DpopKey;
use crate::error::{AuthError, Result};
use crate::http::{AuthHttp, HttpRequest, HttpResponse};

/// Tokens of a session. The access token lives in memory only (appendix B2).
#[derive(Clone)]
pub struct TokenSet {
    /// Access-Token.
    pub access_token: Zeroizing<String>,
    /// Expiry (Unix seconds).
    pub expires_at: i64,
    /// Refresh token (goes into the keystore).
    pub refresh_token: Option<Zeroizing<String>>,
    /// Granted scope.
    pub scope: Option<String>,
}

impl std::fmt::Debug for TokenSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenSet")
            .field("expires_at", &self.expires_at)
            .field("has_refresh", &self.refresh_token.is_some())
            .finish_non_exhaustive()
    }
}

impl TokenSet {
    /// Still valid for at least `margin` seconds?
    pub fn valid_for(&self, now: i64, margin: i64) -> bool {
        !self.access_token.is_empty() && self.expires_at - margin > now
    }
}

#[derive(Deserialize)]
struct RawToken {
    access_token: String,
    token_type: String,
    expires_in: Option<i64>,
    refresh_token: Option<String>,
    scope: Option<String>,
}

#[derive(Deserialize)]
struct RawError {
    error: String,
    error_description: Option<String>,
}

/// Parses a successful token endpoint response. Requires `token_type`
/// `DPoP` (unbound tokens are rejected) and a non-empty access token;
/// `expires_in` is clamped to 0–86,400 s (default 300 s).
pub fn parse_token_response(body: &[u8], now: i64) -> Result<TokenSet> {
    let raw: RawToken = serde_json::from_slice(body)?;
    if !raw.token_type.eq_ignore_ascii_case("DPoP") {
        return Err(AuthError::InvalidResponse(format!(
            "token_type {} instead of DPoP (binding missing)",
            raw.token_type
        )));
    }
    if raw.access_token.is_empty() {
        return Err(AuthError::InvalidResponse("access_token empty".into()));
    }
    Ok(TokenSet {
        access_token: Zeroizing::new(raw.access_token),
        expires_at: now + raw.expires_in.unwrap_or(300).clamp(0, 86_400),
        refresh_token: raw.refresh_token.map(Zeroizing::new),
        scope: raw.scope,
    })
}

fn oauth_error(resp: &HttpResponse, url: &str) -> AuthError {
    match serde_json::from_slice::<RawError>(&resp.body) {
        Ok(e) => AuthError::OAuth {
            error: e.error,
            description: e.error_description,
        },
        Err(_) => AuthError::Status {
            status: resp.status,
            url: url.to_owned(),
        },
    }
}

/// POST to the token endpoint with DPoP; retries once with `DPoP-Nonce`.
async fn token_request<H: AuthHttp>(
    http: &H,
    meta: &ProviderMetadata,
    form: Vec<(String, String)>,
    dpop: &DpopKey,
    now: i64,
) -> Result<TokenSet> {
    let url = &meta.token_endpoint;
    let mut nonce: Option<String> = None;
    for _ in 0..2 {
        let proof = dpop.proof("POST", url, None, nonce.as_deref(), now)?;
        let resp = http
            .send(
                HttpRequest::post_form(url.clone(), form.clone())
                    .header("DPoP", proof)
                    .header("Accept", "application/json"),
            )
            .await?;
        if resp.status == 200 {
            return parse_token_response(&resp.body, now);
        }
        let err = oauth_error(&resp, url);
        let new_nonce = resp.header("DPoP-Nonce").map(str::to_owned);
        match (&err, new_nonce) {
            (AuthError::OAuth { error, .. }, Some(n))
                if error == "use_dpop_nonce" && nonce.is_none() =>
            {
                nonce = Some(n);
            }
            _ => return Err(err),
        }
    }
    Err(AuthError::InvalidResponse(
        "DPoP nonce requested repeatedly".into(),
    ))
}

fn pair(k: &str, v: &str) -> (String, String) {
    (k.to_owned(), v.to_owned())
}

/// Exchanges the authorization code (with PKCE verifier) for tokens.
#[allow(clippy::too_many_arguments)]
pub async fn exchange_code<H: AuthHttp>(
    http: &H,
    meta: &ProviderMetadata,
    client_id: &str,
    resource: &str,
    redirect_uri: &str,
    code: &str,
    verifier: &str,
    dpop: &DpopKey,
    now: i64,
) -> Result<TokenSet> {
    let form = vec![
        pair("grant_type", "authorization_code"),
        pair("code", code),
        pair("redirect_uri", redirect_uri),
        pair("client_id", client_id),
        pair("code_verifier", verifier),
        pair("resource", resource),
    ];
    token_request(http, meta, form, dpop, now).await
}

/// Refreshes with the refresh token. If the server returns a new refresh token
/// (rotation), it replaces the old one; `invalid_grant` means "Expired" (appendix B2).
pub async fn refresh<H: AuthHttp>(
    http: &H,
    meta: &ProviderMetadata,
    client_id: &str,
    resource: &str,
    refresh_token: &str,
    dpop: &DpopKey,
    now: i64,
) -> Result<TokenSet> {
    let form = vec![
        pair("grant_type", "refresh_token"),
        pair("refresh_token", refresh_token),
        pair("client_id", client_id),
        pair("resource", resource),
    ];
    match token_request(http, meta, form, dpop, now).await {
        Ok(mut t) => {
            if t.refresh_token.is_none() {
                t.refresh_token = Some(Zeroizing::new(refresh_token.to_owned()));
            }
            Ok(t)
        }
        Err(AuthError::OAuth { error, .. }) if error == "invalid_grant" => Err(AuthError::Expired),
        Err(e) => Err(e),
    }
}

/// Revokes the refresh token (RFC 7009). Without an endpoint this is a no-op.
pub async fn revoke<H: AuthHttp>(
    http: &H,
    meta: &ProviderMetadata,
    client_id: &str,
    refresh_token: &str,
) -> Result<()> {
    let Some(url) = &meta.revocation_endpoint else {
        return Ok(());
    };
    let resp = http
        .send(HttpRequest::post_form(
            url.clone(),
            vec![
                pair("token", refresh_token),
                pair("token_type_hint", "refresh_token"),
                pair("client_id", client_id),
            ],
        ))
        .await?;
    if resp.status == 200 {
        Ok(())
    } else {
        Err(oauth_error(&resp, url))
    }
}
