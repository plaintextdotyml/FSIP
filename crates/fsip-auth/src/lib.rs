//! # fsip-auth
//!
//! Sign-in to FSIP servers (spec §5) and credential storage (appendix B2):
//!
//! * [`discovery`]: OpenID Connect discovery, checking `issuer` and endpoints.
//! * [`pkce`], [`authorize`]: authorization code with PKCE (S256), `resource` (RFC 8707),
//!   `prompt=create` with `auth.registration`, `acr_values`/`max_age` for step-up.
//! * [`loopback`]: redirect via `http://127.0.0.1:{port}/callback` (RFC 8252), never
//!   via custom URL schemes; [`browser`] opens the system browser.
//! * [`token`]: code exchange, refresh with rotation, revocation (RFC 7009), DPoP nonce.
//! * [`dpop`]: ES256 key **per server**, proofs per RFC 9449, `jkt` (RFC 7638).
//! * [`store`]: refresh tokens and DPoP keys only in the operating system's
//!   keystore ([`store::KeyringStore`]); without Secret Service there is no persistent
//!   sign-in ([`store::MemoryStore`]).
//! * [`session`]: session per server with the states from appendix B2; access token in memory only.
//!
//! Network via the [`http::AuthHttp`] trait, so everything is testable offline.
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod authorize;
pub mod browser;
pub mod discovery;
pub mod dpop;
pub mod error;
pub mod http;
pub mod loopback;
pub mod pkce;
pub mod session;
pub mod store;
pub mod token;

pub use discovery::ProviderMetadata;
pub use dpop::DpopKey;
pub use error::{AuthError, Result};
pub use session::{LoginOptions, ServerSession, SessionState};
pub use store::{MemoryStore, SecretStore};
pub use token::TokenSet;

pub(crate) fn b64url(data: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

pub(crate) fn random_b64url(n: usize) -> String {
    use rand_core::RngCore as _;
    let mut b = vec![0u8; n];
    rand_core::OsRng.fill_bytes(&mut b);
    b64url(&b)
}
