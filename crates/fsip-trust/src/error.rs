//! Trust verification errors.

use fsip_protocol::{ProtocolError, RoleName, ServerId, Sha256Hash, UtcTime};

/// Error during verification or signing. Every error means: discard the file,
/// keep the last verified state (spec §4, client guide §2).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TrustError {
    /// File unreadable or structurally invalid.
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    /// Wrong `payloadType` (file kind passed off as another).
    #[error("wrong payloadType: expected {expected}, got {found}")]
    PayloadType {
        /// Expected.
        expected: String,
        /// Received.
        found: String,
    },
    /// Too few valid signatures.
    #[error("threshold not met for {role}: {valid} valid, {required} required")]
    Threshold {
        /// Role or delegation.
        role: String,
        /// Valid, distinct keys.
        valid: usize,
        /// Required.
        required: u32,
    },
    /// The root does not name the role.
    #[error("role {0:?} missing in root")]
    RoleMissing(RoleName),
    /// Invalid key.
    #[error("invalid key: {0}")]
    InvalidKey(String),
    /// Hash mismatch.
    #[error("hash of {what} does not match: expected {expected}, got {actual}")]
    HashMismatch {
        /// What was checked.
        what: &'static str,
        /// Expected.
        expected: Sha256Hash,
        /// Actual.
        actual: Sha256Hash,
    },
    /// Server ID mismatch.
    #[error("server ID does not match: expected {expected}, got {actual}")]
    ServerIdMismatch {
        /// Expected.
        expected: ServerId,
        /// Received.
        actual: ServerId,
    },
    /// Root version does not increase by exactly 1.
    #[error("root version: expected {expected}, got {found}")]
    RootVersion {
        /// Expected.
        expected: u64,
        /// Received.
        found: u64,
    },
    /// Version or `seq` decreased (rollback).
    #[error("rollback of {what}: stored {stored}, got {found}")]
    Rollback {
        /// Was.
        what: String,
        /// Stored.
        stored: u64,
        /// Received.
        found: u64,
    },
    /// Expired (freeze).
    #[error("{what} expired at {expires} (now {now})")]
    Expired {
        /// Was.
        what: &'static str,
        /// Expiry.
        expires: UtcTime,
        /// Secured time.
        now: UtcTime,
    },
    /// Address not in `origins`.
    #[error("address {0} is not in the root origins")]
    OriginNotAllowed(String),
    /// Manifest does not match the release list entry.
    #[error("binding violated: {0}")]
    Binding(String),
    /// Remembered server ID differs (TOFU alarm).
    #[error("server ID for {origin} changed: pinned {pinned}, got {presented}")]
    TofuMismatch {
        /// Address.
        origin: String,
        /// Remembered.
        pinned: ServerId,
        /// Received.
        presented: ServerId,
    },
    /// Storage error.
    #[error("storage: {0}")]
    Store(String),
    /// Link file requires a passphrase (`spaces@1`).
    #[error("passphrase required")]
    PassphraseRequired,
    /// Link or passphrase invalid; deliberately not distinguished (spec §6.11).
    #[error("link or passphrase is not valid")]
    LinkInvalid,
    /// Snapshot belongs to a different tree (public, `members`, access area).
    #[error("snapshot scope mismatch: expected {expected}, got {found}")]
    Scope {
        /// Expected.
        expected: String,
        /// Received.
        found: String,
    },
}

/// Short form.
pub type Result<T, E = TrustError> = std::result::Result<T, E>;
