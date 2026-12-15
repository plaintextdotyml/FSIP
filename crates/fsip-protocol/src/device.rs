//! Per-device entitlements (`device@1`, spec §8 "Per-device entitlements", change 2027-01-J2).

use serde::{Deserialize, Serialize};

/// Media type (`typ`) of the transfer statement.
pub const TRANSFER_TYP: &str = "fsip-device-transfer+jwt";
/// Maximum age of the statement (seconds).
pub const TRANSFER_MAX_AGE: i64 = 300;
/// Allowed deviation of `iat` for device proofs (seconds).
pub const PROOF_MAX_SKEW: i64 = 60;
/// Prefix of the holder.
pub const HOLDER_PREFIX: &str = "device:";

/// Holder of a device key.
pub fn holder(jkt: &str) -> String {
    format!("{HOLDER_PREFIX}{jkt}")
}

/// `jkt` from a holder `device:<jkt>`.
pub fn jkt_of(holder: &str) -> Option<&str> {
    holder.strip_prefix(HOLDER_PREFIX).filter(|j| {
        j.len() == 43
            && j.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

/// Content of the transfer statement (`POST {me}/device-transfer`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferClaims {
    /// `sha256:<server-id>`.
    pub aud: String,
    /// `device:<jkt>`.
    pub sub: String,
    /// `sub` of the target account.
    pub to: String,
    /// Issued (Unix seconds).
    pub iat: i64,
    /// Unique ID.
    pub jti: String,
}

/// Body of `POST {me}/device-transfer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferRequest {
    /// Compact JWS.
    pub assertion: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halter() {
        let j = "0ZcOCORZNYy-DWpqq30jZyJGHTN0d2HglBV3uiguA4I";
        assert_eq!(jkt_of(&holder(j)), Some(j));
        assert_eq!(jkt_of("device:x"), None);
        assert_eq!(jkt_of("anna"), None);
    }
}
