//! Error codes and last error (thread-local).
//!
//! Every exported function returns an [`FsipStatus`]. The numbers are part of the
//! ABI and never change; new codes are only added (see `docs/c-api.md`).
//! Every code has a stable `snake_case` name in the style of
//! `fsip_code` (spec §9), e.g. `"signature_invalid"`.

use std::cell::RefCell;
use std::ffi::{CString, c_char};

use fsip_delivery::{DeliveryError, FetchError};
use fsip_protocol::ProtocolError;
use fsip_trust::TrustError;

/// Result of every FSIP function. `FSIP_STATUS_OK` = 0, anything else is an error;
/// details via `fsip_last_error()` and `fsip_last_error_code()`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsipStatus {
    /// Success.
    Ok = 0,
    /// Required pointer is NULL (`invalid_argument`).
    ErrNull = 1,
    /// String is not valid UTF-8 (`invalid_utf8`).
    ErrUtf8 = 2,
    /// Invalid JSON/Base64 or structure rule violated (`invalid_request`).
    ErrParse = 3,
    /// Wrong `payloadType` (`payload_type_mismatch`).
    ErrPayloadType = 4,
    /// Signature/threshold not met or key invalid (`signature_invalid`).
    ErrSignature = 5,
    /// Hash mismatch (`hash_mismatch`).
    ErrHash = 6,
    /// Server ID mismatch, including TOFU alarm (`server_id_mismatch`).
    ErrServerId = 7,
    /// Root version does not increase by exactly 1 (`root_version`).
    ErrVersion = 8,
    /// Expired (`expired`).
    ErrExpired = 9,
    /// Version, `seq` or `revision` decreased (`rollback`).
    ErrRollback = 10,
    /// Address not in `origins` (`origin_not_allowed`).
    ErrOrigin = 11,
    /// Binding violated: delegation, `aud`/`sub`/`cnf`, item (`binding_violated`).
    ErrBinding = 12,
    /// Decoding/decompression/decryption failed (`decode_failed`).
    ErrDecode = 13,
    /// Size exceeded (`too_large`).
    ErrTooLarge = 14,
    /// Unsupported: encoding, entry kind (`unsupported`).
    ErrUnsupported = 15,
    /// Key missing, wrong length or wrong passphrase (`key_error`).
    ErrKey = 16,
    /// No common version or profile missing (`version_unsupported`).
    ErrIncompatible = 17,
    /// Path rule violated (`path_invalid`).
    ErrPath = 18,
    /// Invalid argument value or length (`invalid_argument`).
    ErrInvalidArgument = 19,
    /// File/address does not exist – fetcher reports 404 (`not_found`).
    ErrNotFound = 20,
    /// Network or fetch error from the fetcher (`network`).
    ErrNetwork = 21,
    /// Forbidden by the admin policy (`policy_denied`).
    ErrPolicy = 22,
    /// Sign-in invalid: token, DPoP proof (`auth_required`).
    ErrAuth = 23,
    /// DPoP proof reused (`replay`).
    ErrReplay = 24,
    /// Handle is NULL, freed or of the wrong type (`invalid_handle`).
    ErrHandle = 25,
    /// File system (`io`).
    ErrIo = 26,
    /// State mismatch, e.g. snapshot without a previously verified timestamp (`invalid_state`).
    ErrState = 27,
    /// Verification found errors; details in the report (`verification_failed`).
    ErrVerifyFailed = 28,
    /// Internal error, panic caught (`internal`).
    ErrInternal = 100,
}

impl FsipStatus {
    /// Stable name in the style of `fsip_code`.
    pub const fn code_cstr(self) -> &'static std::ffi::CStr {
        match self {
            Self::Ok => c"ok",
            Self::ErrNull | Self::ErrInvalidArgument => c"invalid_argument",
            Self::ErrUtf8 => c"invalid_utf8",
            Self::ErrParse => c"invalid_request",
            Self::ErrPayloadType => c"payload_type_mismatch",
            Self::ErrSignature => c"signature_invalid",
            Self::ErrHash => c"hash_mismatch",
            Self::ErrServerId => c"server_id_mismatch",
            Self::ErrVersion => c"root_version",
            Self::ErrExpired => c"expired",
            Self::ErrRollback => c"rollback",
            Self::ErrOrigin => c"origin_not_allowed",
            Self::ErrBinding => c"binding_violated",
            Self::ErrDecode => c"decode_failed",
            Self::ErrTooLarge => c"too_large",
            Self::ErrUnsupported => c"unsupported",
            Self::ErrKey => c"key_error",
            Self::ErrIncompatible => c"version_unsupported",
            Self::ErrPath => c"path_invalid",
            Self::ErrNotFound => c"not_found",
            Self::ErrNetwork => c"network",
            Self::ErrPolicy => c"policy_denied",
            Self::ErrAuth => c"auth_required",
            Self::ErrReplay => c"replay",
            Self::ErrHandle => c"invalid_handle",
            Self::ErrIo => c"io",
            Self::ErrState => c"invalid_state",
            Self::ErrVerifyFailed => c"verification_failed",
            Self::ErrInternal => c"internal",
        }
    }

    /// Stable name as `&str`.
    pub fn code_name(self) -> &'static str {
        self.code_cstr().to_str().unwrap_or("internal")
    }

    /// All codes (tests).
    #[cfg(test)]
    pub(crate) const ALL: [FsipStatus; 30] = [
        Self::Ok,
        Self::ErrNull,
        Self::ErrUtf8,
        Self::ErrParse,
        Self::ErrPayloadType,
        Self::ErrSignature,
        Self::ErrHash,
        Self::ErrServerId,
        Self::ErrVersion,
        Self::ErrExpired,
        Self::ErrRollback,
        Self::ErrOrigin,
        Self::ErrBinding,
        Self::ErrDecode,
        Self::ErrTooLarge,
        Self::ErrUnsupported,
        Self::ErrKey,
        Self::ErrIncompatible,
        Self::ErrPath,
        Self::ErrInvalidArgument,
        Self::ErrNotFound,
        Self::ErrNetwork,
        Self::ErrPolicy,
        Self::ErrAuth,
        Self::ErrReplay,
        Self::ErrHandle,
        Self::ErrIo,
        Self::ErrState,
        Self::ErrVerifyFailed,
        Self::ErrInternal,
    ];
}

struct LastError {
    status: FsipStatus,
    message: CString,
}

thread_local! {
    static LAST_ERROR: RefCell<Option<LastError>> = const { RefCell::new(None) };
}

/// Records the error for `fsip_last_error`.
pub(crate) fn set_last_error(status: FsipStatus, msg: &str) {
    let message = CString::new(msg.replace('\0', " ")).unwrap_or_default();
    LAST_ERROR.with(|e| *e.borrow_mut() = Some(LastError { status, message }));
}

/// Clears the last error.
pub(crate) fn clear_last_error() {
    LAST_ERROR.with(|e| *e.borrow_mut() = None);
}

/// Pointer to this thread's last message (or NULL).
pub(crate) fn last_error_ptr() -> *const c_char {
    LAST_ERROR.with(|e| {
        e.borrow()
            .as_ref()
            .map_or(std::ptr::null(), |c| c.message.as_ptr())
    })
}

/// Status of this thread's last error (`Ok` if none).
pub(crate) fn last_error_status() -> FsipStatus {
    LAST_ERROR.with(|e| e.borrow().as_ref().map_or(FsipStatus::Ok, |c| c.status))
}

/// Error with a code.
#[derive(Debug)]
pub(crate) struct FfiError {
    pub status: FsipStatus,
    pub message: String,
}

impl FfiError {
    pub fn new(status: FsipStatus, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    pub fn arg(message: impl Into<String>) -> Self {
        Self::new(FsipStatus::ErrInvalidArgument, message)
    }

    pub fn parse(message: impl Into<String>) -> Self {
        Self::new(FsipStatus::ErrParse, message)
    }
}

/// Shorthand for results.
pub(crate) type FfiResult<T> = Result<T, FfiError>;

impl From<ProtocolError> for FfiError {
    fn from(e: ProtocolError) -> Self {
        let status = match e {
            ProtocolError::TooLarge { .. } => FsipStatus::ErrTooLarge,
            _ => FsipStatus::ErrParse,
        };
        Self::new(status, e.to_string())
    }
}

impl From<TrustError> for FfiError {
    fn from(e: TrustError) -> Self {
        use FsipStatus as S;
        let status = match &e {
            TrustError::Protocol(ProtocolError::TooLarge { .. }) => S::ErrTooLarge,
            TrustError::Protocol(_) => S::ErrParse,
            TrustError::PayloadType { .. } => S::ErrPayloadType,
            TrustError::Threshold { .. }
            | TrustError::InvalidKey(_)
            | TrustError::RoleMissing(_) => S::ErrSignature,
            TrustError::HashMismatch { .. } => S::ErrHash,
            TrustError::ServerIdMismatch { .. } | TrustError::TofuMismatch { .. } => S::ErrServerId,
            TrustError::RootVersion { .. } => S::ErrVersion,
            TrustError::Rollback { .. } => S::ErrRollback,
            TrustError::Expired { .. } => S::ErrExpired,
            TrustError::OriginNotAllowed(_) => S::ErrOrigin,
            TrustError::Binding(_) => S::ErrBinding,
            _ => S::ErrInternal,
        };
        Self::new(status, e.to_string())
    }
}

impl From<FetchError> for FfiError {
    fn from(e: FetchError) -> Self {
        let status = match &e {
            FetchError::NotFound(_) => FsipStatus::ErrNotFound,
            FetchError::TooLarge { .. } => FsipStatus::ErrTooLarge,
            _ => FsipStatus::ErrNetwork,
        };
        Self::new(status, e.to_string())
    }
}

impl From<DeliveryError> for FfiError {
    fn from(e: DeliveryError) -> Self {
        use FsipStatus as S;
        let e = match e {
            DeliveryError::Trust(t) => return t.into(),
            DeliveryError::Fetch(f) => return f.into(),
            DeliveryError::Protocol(p) => return p.into(),
            other => other,
        };
        let status = match &e {
            DeliveryError::HashMismatch { .. } => S::ErrHash,
            DeliveryError::Size { .. } => S::ErrTooLarge,
            DeliveryError::Unsupported(_) => S::ErrUnsupported,
            DeliveryError::MissingKey(_) => S::ErrKey,
            DeliveryError::Decrypt
            | DeliveryError::InvalidLicenseKey
            | DeliveryError::Decompress(_) => S::ErrDecode,
            DeliveryError::Path(_) => S::ErrPath,
            DeliveryError::Snapshot(_) => S::ErrParse,
            DeliveryError::Io(_) => S::ErrIo,
            _ => S::ErrInternal,
        };
        Self::new(status, e.to_string())
    }
}

impl From<fsip_inspect::InspectError> for FfiError {
    fn from(e: fsip_inspect::InspectError) -> Self {
        use fsip_inspect::InspectError as I;
        match e {
            I::Trust(t) => t.into(),
            I::Delivery(d) => d.into(),
            I::Fetch(f) => f.into(),
            I::Protocol(p) => p.into(),
            other => Self::parse(other.to_string()),
        }
    }
}

impl From<fsip_keyfile::KeyfileError> for FfiError {
    fn from(e: fsip_keyfile::KeyfileError) -> Self {
        use fsip_keyfile::KeyfileError as K;
        let status = match &e {
            K::Json(_) | K::Format(_) => FsipStatus::ErrParse,
            _ => FsipStatus::ErrKey,
        };
        Self::new(status, e.to_string())
    }
}

impl From<fsip_policy::PolicyViolation> for FfiError {
    fn from(e: fsip_policy::PolicyViolation) -> Self {
        Self::new(FsipStatus::ErrPolicy, e.to_string())
    }
}

impl From<fsip_auth::AuthError> for FfiError {
    fn from(e: fsip_auth::AuthError) -> Self {
        use fsip_auth::AuthError as A;
        let status = match &e {
            A::Crypto(_) => FsipStatus::ErrKey,
            A::InvalidResponse(_) | A::OAuth { .. } => FsipStatus::ErrAuth,
            _ => FsipStatus::ErrParse,
        };
        Self::new(status, e.to_string())
    }
}

impl From<serde_json::Error> for FfiError {
    fn from(e: serde_json::Error) -> Self {
        Self::parse(e.to_string())
    }
}

/// Runs `f`, catches panics and sets the last error.
pub(crate) fn run(f: impl FnOnce() -> FfiResult<()>) -> FsipStatus {
    clear_last_error();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(Ok(())) => FsipStatus::Ok,
        Ok(Err(e)) => {
            set_last_error(e.status, &e.message);
            e.status
        }
        Err(_) => {
            set_last_error(FsipStatus::ErrInternal, "internal error (panic caught)");
            FsipStatus::ErrInternal
        }
    }
}

/// Like [`run`] for functions without a status (free functions): panics are swallowed.
pub(crate) fn run_void(f: impl FnOnce()) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable_and_uniquely_named() {
        let nums: Vec<i32> = FsipStatus::ALL.iter().map(|s| *s as i32).collect();
        assert_eq!(&nums[..20], &(0..20).collect::<Vec<_>>()[..]);
        assert_eq!(FsipStatus::ErrInternal as i32, 100);
        for s in FsipStatus::ALL {
            assert!(!s.code_name().is_empty());
        }
    }

    #[test]
    fn panic_becomes_internal() {
        #[allow(clippy::panic)]
        let st = run(|| panic!("x"));
        assert_eq!(st, FsipStatus::ErrInternal);
        assert_eq!(last_error_status(), FsipStatus::ErrInternal);
    }
}
