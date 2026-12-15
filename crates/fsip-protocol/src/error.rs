//! Errors while reading and writing FSIP files.

/// Errors of the protocol crate.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ProtocolError {
    /// JSON invalid or does not match the type.
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// Base64 invalid.
    #[error("invalid Base64")]
    Base64,
    /// File larger than allowed.
    #[error("file too large: {size} bytes, limit {limit}")]
    TooLarge {
        /// Actual size.
        size: usize,
        /// Limit.
        limit: usize,
    },
    /// Structural rule violated that JSON alone cannot express.
    #[error("invalid: {0}")]
    Invalid(String),
}

/// Reads JSON with a size limit. Unknown fields are ignored (spec §1).
pub fn from_json_limited<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    limit: usize,
) -> Result<T, ProtocolError> {
    if bytes.len() > limit {
        return Err(ProtocolError::TooLarge {
            size: bytes.len(),
            limit,
        });
    }
    Ok(serde_json::from_slice(bytes)?)
}
