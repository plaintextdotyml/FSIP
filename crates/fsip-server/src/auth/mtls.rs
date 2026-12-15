//! Binding via client certificate (RFC 8705, `cnf.x5t#S256`), prepared as a trait.
//!
//! The reference server does not terminate TLS itself. Whoever offers mTLS plugs in an
//! implementation that provides the thumbprint of the verified client certificate,
//! e.g. from an extension set by their own TLS listener.

use axum::http::request::Parts;

/// Returns the SHA-256 thumbprint (Base64url) of the connection's client certificate.
pub trait ClientCertBinding: Send + Sync {
    /// `None` if the connection has no verified certificate.
    fn thumbprint(&self, parts: &Parts) -> Option<String>;
}

/// No mTLS: tokens with `cnf.x5t#S256` are always rejected.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoMtls;

impl ClientCertBinding for NoMtls {
    fn thumbprint(&self, _parts: &Parts) -> Option<String> {
        None
    }
}

/// Thumbprint that a custom TLS listener stores as a request extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerCertThumbprint(pub String);

/// Reads [`PeerCertThumbprint`] from the extensions (never from headers: those could be forged).
#[derive(Debug, Clone, Copy, Default)]
pub struct MtlsFromExtension;

impl ClientCertBinding for MtlsFromExtension {
    fn thumbprint(&self, parts: &Parts) -> Option<String> {
        parts
            .extensions
            .get::<PeerCertThumbprint>()
            .map(|t| t.0.clone())
    }
}
