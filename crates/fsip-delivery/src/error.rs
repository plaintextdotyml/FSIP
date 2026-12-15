//! Delivery errors.

use fsip_protocol::{ProtocolError, Sha256Hash};
use fsip_trust::TrustError;

use crate::fetch::FetchError;
use crate::paths::PathError;

/// Error during sync, fetch, verification or installation.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DeliveryError {
    /// Invalid file.
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    /// Trust verification failed.
    #[error(transparent)]
    Trust(#[from] TrustError),
    /// Network.
    #[error(transparent)]
    Fetch(#[from] FetchError),
    /// Path rule violated (spec §7).
    #[error(transparent)]
    Path(#[from] PathError),
    /// Hash mismatch.
    #[error("hash of {what} does not match: expected {expected}, got {actual}")]
    HashMismatch {
        /// Was.
        what: &'static str,
        /// Expected.
        expected: Sha256Hash,
        /// Actual.
        actual: Sha256Hash,
    },
    /// Size exceeded or wrong.
    #[error("size of {what}: {detail}")]
    Size {
        /// Was.
        what: &'static str,
        /// Details.
        detail: String,
    },
    /// Encoding or entry type not supported (spec §1: "not supported").
    #[error("not supported: {0}")]
    Unsupported(String),
    /// Key for `key_id` missing.
    #[error("key {0} missing")]
    MissingKey(String),
    /// decryption failed (GCM-Tag).
    #[error("decryption failed")]
    Decrypt,
    /// Wrong license key (spec §8: report only "invalid license key").
    #[error("invalid license key")]
    InvalidLicenseKey,
    /// Decompression failed.
    #[error("decompression failed: {0}")]
    Decompress(String),
    /// Snapshot tree or delta chain inconsistent.
    #[error("Snapshot: {0}")]
    Snapshot(String),
    /// File system.
    #[error("file system: {0}")]
    Io(#[from] std::io::Error),
}

/// Short form.
pub type Result<T, E = DeliveryError> = std::result::Result<T, E>;

/// Checks a hash.
pub(crate) fn check_hash(what: &'static str, bytes: &[u8], expected: &Sha256Hash) -> Result<()> {
    if !expected.matches(bytes) {
        return Err(DeliveryError::HashMismatch {
            what,
            expected: *expected,
            actual: Sha256Hash::of(bytes),
        });
    }
    Ok(())
}
