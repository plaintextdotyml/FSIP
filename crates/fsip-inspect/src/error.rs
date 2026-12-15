//! Inspector errors.

use fsip_delivery::{DeliveryError, FetchError};
use fsip_protocol::ProtocolError;
use fsip_trust::TrustError;

/// Hard errors (abort the check; everything else goes into the report).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum InspectError {
    /// JSON of a file.
    #[error("JSON in {what}: {source}")]
    Json {
        /// What was being read.
        what: String,
        /// Cause.
        source: serde_json::Error,
    },
    /// Data model.
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    /// Trust chain.
    #[error(transparent)]
    Trust(#[from] TrustError),
    /// Delivery.
    #[error(transparent)]
    Delivery(#[from] DeliveryError),
    /// Fetch.
    #[error(transparent)]
    Fetch(#[from] FetchError),
    /// Invalid input.
    #[error("{0}")]
    Usage(String),
}

/// Result.
pub type Result<T> = std::result::Result<T, InspectError>;

/// Error conversion for `serde_json` that names what was being read.
pub(crate) fn json_err(what: &str) -> impl FnOnce(serde_json::Error) -> InspectError + '_ {
    move |source| InspectError::Json {
        what: what.to_owned(),
        source,
    }
}
