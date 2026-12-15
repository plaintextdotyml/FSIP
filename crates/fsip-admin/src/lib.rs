//! # fsip-admin
//!
//! The open administration module `admin@1` (spec §14): tools like FSIP Studio
//! or `fsip push` upload **fully signed** states to a server and manage
//! accounts, reports and statistics. This crate contains everything server and
//! tool both need:
//!
//! | Module | Contents |
//! | --- | --- |
//! | [`proto`] | requests and responses of all endpoints, roles |
//! | [`sig`] | signed requests (`Authorization: FSIP-Admin …`): signing input, header, verification |
//! | [`audit`] | audit log as a hash chain, chain verification |
//! | [`paths`] | which paths may be uploaded (content-addressed only) |
//! | [`pairing`] | pairing codes (80 bits, stored only as a hash) |
//! | `client` (feature `client`) | HTTP client and uploading an `fsip publish` folder |
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod audit;
#[cfg(feature = "client")]
pub mod client;
pub mod pairing;
pub mod paths;
pub mod proto;
pub mod sig;
pub mod words;

pub use proto::Role;

/// Name and version of the module.
pub const MODULE: &str = "admin@1";

/// Errors in signatures, paths and the audit log.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AdminError {
    /// Malformed `Authorization` header.
    #[error("Authorization header: {0}")]
    Header(String),
    /// Invalid signature.
    #[error("invalid signature")]
    BadSignature,
    /// Invalid key.
    #[error("key: {0}")]
    Key(String),
    /// Audit log corrupted.
    #[error("audit log: {0}")]
    Audit(String),
}
