//! Errors.

/// Result with [`KeyfileError`].
pub type Result<T> = std::result::Result<T, KeyfileError>;

/// Error while sealing or opening.
#[derive(Debug, thiserror::Error)]
pub enum KeyfileError {
    /// Argon2 parameters or run.
    #[error("Argon2: {0}")]
    Kdf(String),
    /// Unknown algorithm or broken fields.
    #[error("key file: {0}")]
    Format(String),
    /// Decryption failed (wrong passphrase, wrong purpose, tampered).
    #[error("wrong passphrase or corrupted file ({0})")]
    Decrypt(String),
    /// Encryption failed.
    #[error("encryption failed")]
    Encrypt,
    /// File does not match its key ID or item.
    #[error("key file does not match: {0}")]
    Mismatch(String),
    /// Passphrase missing.
    #[error("no passphrase: {0}")]
    NoPassphrase(String),
    /// JSON.
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
}
