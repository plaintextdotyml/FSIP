//! Errors of `fsip-install`.

use fsip_delivery::PathError;

/// Error while planning, executing or undoing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum InstallError {
    /// Step not supported on this system (spec §7: reject the installation).
    #[error("install step {step} is not supported on {os}: {reason}")]
    Unsupported {
        /// Step.
        step: String,
        /// Operating system.
        os: &'static str,
        /// Reason.
        reason: String,
    },
    /// Unknown step (spec §7: MUST be rejected).
    #[error("unknown install step {0}")]
    UnknownStep(String),
    /// Step violates a rule from spec §7.
    #[error("install step {index} ({step}) is invalid: {reason}")]
    Invalid {
        /// Position in the manifest.
        index: usize,
        /// Step.
        step: String,
        /// Reason.
        reason: String,
    },
    /// Policy forbids the step.
    #[error("Policy: {0}")]
    Policy(#[from] fsip_policy::PolicyViolation),
    /// Path violates the rules from spec §7.
    #[error("path: {0}")]
    Path(#[from] PathError),
    /// File system.
    #[error("{context}: {source}")]
    Io {
        /// What was happening.
        context: String,
        /// Cause.
        #[source]
        source: std::io::Error,
    },
    /// External program failed.
    #[error("{program} exited with {status}: {stderr}")]
    Command {
        /// Program.
        program: String,
        /// Exit-Status.
        status: String,
        /// Error output (truncated).
        stderr: String,
    },
    /// Journal unreadable or mismatched.
    #[error("Journal: {0}")]
    Journal(String),
    /// Verification of the signed manifest (helper).
    #[error("trust chain: {0}")]
    Trust(#[from] fsip_trust::TrustError),
    /// Manifest parts/files (helper).
    #[error("delivery: {0}")]
    Delivery(#[from] fsip_delivery::DeliveryError),
    /// Admin helper unavailable or failed.
    #[error("install helper: {0}")]
    Helper(String),
    /// Add-on would overwrite files of the base or another add-on (spec §7 `extends`).
    #[error("add-on would overwrite files of the base: {}", .0.join(", "))]
    AddonCollision(Vec<String>),
    /// Add-on is not acknowledged by the base (spec §7 `extends` (b)).
    #[error("the base does not list this add-on")]
    AddonNotListed,
    /// Base of an add-on is not installed (spec §7 `extends` (a)).
    #[error("the base {0} is not installed")]
    BaseMissing(String),
    /// JSON.
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
}

/// Result type.
pub type Result<T, E = InstallError> = std::result::Result<T, E>;

impl InstallError {
    /// I/O error with context.
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }
}

/// Extension for `io::Result` with context.
pub trait IoContext<T> {
    /// Adds context.
    fn ctx(self, context: impl FnOnce() -> String) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn ctx(self, context: impl FnOnce() -> String) -> Result<T> {
        self.map_err(|e| InstallError::io(context(), e))
    }
}
