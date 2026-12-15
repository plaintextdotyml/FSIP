//! Errors of `fsip-auth`.

/// Error during sign-in, refresh or storage.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AuthError {
    /// Network.
    #[error("network: {0}")]
    Network(String),
    /// Unexpected HTTP status.
    #[error("HTTP {status} from {url}")]
    Status {
        /// Status.
        status: u16,
        /// URL.
        url: String,
    },
    /// Discovery does not match (foreign issuer, insecure endpoints).
    #[error("Discovery: {0}")]
    Discovery(String),
    /// Error from the authorization server (RFC 6749 §5.2).
    #[error("authorization server: {error}{}", .description.as_deref().map(|d| format!(" ({d})")).unwrap_or_default())]
    OAuth {
        /// Error code, e.g. `invalid_grant`.
        error: String,
        /// Description.
        description: Option<String>,
    },
    /// Refresh token rejected or session expired (appendix B2 "Expired").
    #[error("sign-in expired")]
    Expired,
    /// Not signed in.
    #[error("not signed in")]
    NotSignedIn,
    /// Invalid redirect (wrong `state`, missing code).
    #[error("invalid redirect: {0}")]
    Callback(String),
    /// Timed out waiting for the browser.
    #[error("sign-in canceled (timeout)")]
    Timeout,
    /// Response does not have the expected format.
    #[error("invalid response: {0}")]
    InvalidResponse(String),
    /// Keystore.
    #[error("keyring: {0}")]
    Store(String),
    /// Cryptography.
    #[error("cryptography: {0}")]
    Crypto(String),
    /// Method not supported or blocked by policy.
    #[error("sign-in method not available: {0}")]
    Method(String),
    /// Could not open the system browser.
    #[error("browser: {0}")]
    Browser(String),
}

/// Result type.
pub type Result<T, E = AuthError> = std::result::Result<T, E>;

impl From<serde_json::Error> for AuthError {
    fn from(e: serde_json::Error) -> Self {
        Self::InvalidResponse(e.to_string())
    }
}
