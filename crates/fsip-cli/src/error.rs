//! Typed errors of the packaging tool.

use std::path::PathBuf;

use fsip_delivery::{DeliveryError, FetchError};
use fsip_protocol::ProtocolError;
use fsip_trust::TrustError;

/// Errors of `fsip`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CliError {
    /// File system with path.
    #[error("{path}: {source}")]
    Io {
        /// Affected path.
        path: PathBuf,
        /// Cause.
        source: std::io::Error,
    },
    /// File system without path (network, console).
    #[error("E/A: {0}")]
    IoPlain(#[from] std::io::Error),
    /// Reading/writing JSON.
    #[error("JSON in {what}: {source}")]
    Json {
        /// What was being read.
        what: String,
        /// Cause.
        source: serde_json::Error,
    },
    /// Reading TOML.
    #[error("TOML in {what}: {detail}")]
    Toml {
        /// What was being read.
        what: String,
        /// Cause.
        detail: String,
    },
    /// Data model.
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    /// Chain of trust.
    #[error(transparent)]
    Trust(#[from] TrustError),
    /// Delivery.
    #[error(transparent)]
    Delivery(#[from] DeliveryError),
    /// Fetch.
    #[error(transparent)]
    Fetch(#[from] FetchError),
    /// Key file or passphrase.
    #[error("key: {0}")]
    Key(String),
    /// Not a project folder.
    #[error("no fsip project in {0} (fsip.toml missing; run `fsip init` first)")]
    NotAProject(PathBuf),
    /// Invalid command line input.
    #[error("{0}")]
    Usage(String),
    /// Consistency check before publishing.
    #[error("consistency check failed:\n  - {}", .0.join("\n  - "))]
    Consistency(Vec<String>),
    /// `fsip verify` found errors.
    #[error("check found {0} errors")]
    VerifyFailed(usize),
    /// Offline bundle (ZIP).
    #[error("offline bundle: {0}")]
    Bundle(String),
    /// HTTP-Server.
    #[error("HTTP-Server: {0}")]
    Serve(String),
    /// Administration interface `admin@1` (server response or connection).
    #[error("Server: {0}")]
    Admin(#[from] fsip_admin::client::ClientError),
}

impl From<fsip_inspect::InspectError> for CliError {
    fn from(e: fsip_inspect::InspectError) -> Self {
        use fsip_inspect::InspectError as I;
        match e {
            I::Json { what, source } => CliError::Json { what, source },
            I::Protocol(p) => CliError::Protocol(p),
            I::Trust(t) => CliError::Trust(t),
            I::Delivery(d) => CliError::Delivery(d),
            I::Fetch(f) => CliError::Fetch(f),
            other => CliError::Usage(other.to_string()),
        }
    }
}

impl From<fsip_keyfile::KeyfileError> for CliError {
    fn from(e: fsip_keyfile::KeyfileError) -> Self {
        CliError::Key(e.to_string())
    }
}

/// Result with [`CliError`].
pub type Result<T, E = CliError> = std::result::Result<T, E>;

/// Helper: attach a path to an I/O error.
pub trait IoContext<T> {
    /// Attaches the path.
    fn at(self, path: impl Into<PathBuf>) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T> {
        self.map_err(|source| CliError::Io {
            path: path.into(),
            source,
        })
    }
}

/// Helper: JSON error with context.
pub fn json_err(what: impl Into<String>) -> impl FnOnce(serde_json::Error) -> CliError {
    let what = what.into();
    move |source| CliError::Json { what, source }
}
