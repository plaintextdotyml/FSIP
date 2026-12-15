//! Authorization URL (RFC 6749 §4.1, RFC 7636, RFC 8707, OIDC prompt=create).

use fsip_protocol::server_manifest::{AuthConfig, DEFAULT_CLIENT_ID, DEFAULT_SCOPE, PROMPT_CREATE};
use url::Url;

use crate::discovery::ProviderMetadata;
use crate::error::{AuthError, Result};
use crate::pkce::Pkce;
use crate::random_b64url;

/// Sign-in parameters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthParams {
    /// `client_id` (`auth.client_id` or `urn:fsip:client`).
    pub client_id: String,
    /// Scope (`auth.scope` or `openid fsip`).
    pub scope: String,
    /// `resource` (`auth.resource` or the base URL of the FSIP server).
    pub resource: String,
    /// Register instead of signing in (`prompt=create`).
    pub create_account: bool,
    /// Step-up: `acr_values` (RFC 9470).
    pub acr_values: Option<String>,
    /// Step-up: `max_age`.
    pub max_age: Option<u64>,
}

impl AuthParams {
    /// From the server manifest's `auth` block; `server_base` is the base URL.
    pub fn from_manifest(auth: &AuthConfig, server_base: &str) -> Self {
        Self {
            client_id: auth
                .client_id
                .clone()
                .unwrap_or_else(|| DEFAULT_CLIENT_ID.to_owned()),
            scope: auth
                .scope
                .clone()
                .unwrap_or_else(|| DEFAULT_SCOPE.to_owned()),
            resource: auth
                .resource
                .clone()
                .unwrap_or_else(|| server_base.trim_end_matches('/').to_owned()),
            create_account: false,
            acr_values: None,
            max_age: None,
        }
    }
}

/// Prepared sign-in: URL for the browser and secrets for the redirect.
#[derive(Debug)]
pub struct AuthorizationRequest {
    /// URL for the system browser.
    pub url: String,
    /// Expected `state`.
    pub state: String,
    /// PKCE.
    pub pkce: Pkce,
    /// Redirect-URI.
    pub redirect_uri: String,
}

/// Builds the authorization URL.
pub fn build(
    meta: &ProviderMetadata,
    params: &AuthParams,
    redirect_uri: &str,
) -> Result<AuthorizationRequest> {
    let pkce = Pkce::generate();
    let state = random_b64url(16);
    let mut url = Url::parse(&meta.authorization_endpoint)
        .map_err(|_| AuthError::Discovery("authorization_endpoint invalid".into()))?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", &params.client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("scope", &params.scope)
            .append_pair("state", &state)
            .append_pair("code_challenge", pkce.challenge())
            .append_pair("code_challenge_method", "S256")
            .append_pair("resource", &params.resource);
        if params.create_account {
            q.append_pair("prompt", PROMPT_CREATE);
        }
        if let Some(a) = &params.acr_values {
            q.append_pair("acr_values", a);
        }
        if let Some(m) = params.max_age {
            q.append_pair("max_age", &m.to_string());
        }
    }
    Ok(AuthorizationRequest {
        url: url.into(),
        state,
        pkce,
        redirect_uri: redirect_uri.to_owned(),
    })
}
