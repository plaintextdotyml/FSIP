//! Minimal JOSE for access tokens and DPoP proofs (asymmetric only, via `ring`).

pub mod jwk;
pub mod jws;

pub use jwk::{Jwk, JwkSet};
pub use jws::{Alg, CompactJws, JwsHeader, JwsSigner};

/// Error while splitting or verifying.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum JoseError {
    /// Malformed.
    #[error("malformed: {0}")]
    Malformed(&'static str),
    /// Algorithm not allowed.
    #[error("algorithm not allowed")]
    UnsupportedAlg,
    /// Key type not supported or does not match the algorithm.
    #[error("key not supported")]
    UnsupportedKey,
    /// Invalid signature.
    #[error("invalid signature")]
    BadSignature,
    /// Crypto error while creating.
    #[error("crypto error")]
    Crypto,
}
