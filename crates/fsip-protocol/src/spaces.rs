//! Access areas (`spaces@1`, spec §6 "Access areas", change 2027-01-J2) and members
//! area (`realms@1`, spec §6 "Members area"): data formats.
//!
//! The cryptography (sealing, derivations) is in `fsip-trust::spaces`; only
//! formats, constants and structural rules live here.

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::common::{Cnf, FileRef, ItemId};
use crate::error::ProtocolError;
use crate::hash::{ServerId, Sha256Hash};
use crate::time::UtcTime;

/// Magic bytes at the start of a sealed piece.
pub const SEALED_MAGIC: &[u8; 4] = b"FSP1";
/// Length of the header of a sealed piece (magic, epoch, nonce).
pub const SEALED_HEADER_LEN: usize = 4 + 4 + 12;
/// Length of the GCM tag.
pub const SEALED_TAG_LEN: usize = 16;

/// Lower and upper limits for Argon2id in link files (spec §6.11).
pub const KDF_M_KIB_MIN: u32 = 19_456;
/// Upper memory limit (KiB); the client rejects larger values without computing.
pub const KDF_M_KIB_MAX: u32 = 262_144;
/// Lower limit of iterations.
pub const KDF_T_MIN: u32 = 2;
/// Upper limit of iterations.
pub const KDF_T_MAX: u32 = 10;
/// Upper limit of parallelism.
pub const KDF_P_MAX: u32 = 4;
/// Values Studio and CLI write for new passphrase links (static level: guessable
/// offline, hence set high).
pub const KDF_DEFAULT: LinkKdf = LinkKdf {
    alg: String::new(),
    salt: String::new(),
    m_kib: 131_072,
    t: 4,
    p: 1,
};
/// Minimum length of a custom passphrase for static links (characters).
pub const PASSPHRASE_MIN_CHARS: usize = 16;
/// Minimum entropy of a custom passphrase (bits, estimated by character classes or words).
pub const PASSPHRASE_MIN_BITS: f64 = 60.0;

/// Maximum number of files in an area snapshot (flat, spec §6 "Access areas" item 4).
pub const MAX_SPACE_FILES: usize = 10_000;
/// Maximum size of a link file.
pub const MAX_LINK_FILE_BYTES: usize = 64 * 1024;

/// Is `id` a valid area ID (`s-` + 32 lowercase hex characters)?
pub fn is_space_id(id: &str) -> bool {
    id.strip_prefix("s-").is_some_and(|h| {
        h.len() == 32
            && h.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// Pointer to an area snapshot `GET {pub}/spaces/{space}/pointer.json`
/// (DSSE of role `timestamp`, type `application/vnd.fsip.space-pointer+json`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpacePointer {
    /// Area.
    pub space: String,
    /// Snapshot root of the area: `hash`/`version` of the plaintext, `sealed` of the piece.
    pub snapshot: SealedRef,
    /// Newest epoch (the root is sealed with it).
    pub epoch: u32,
    /// Expiry.
    pub expires: UtcTime,
    /// Server time.
    pub server_time: Option<UtcTime>,
}

/// Reference to a sealed file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedRef {
    /// SHA-256 of the sealed piece (`{pub}/sealed/{hash}`).
    pub sealed: Sha256Hash,
    /// SHA-256 of the plaintext (as in the public tree).
    pub hash: Sha256Hash,
    /// Version.
    pub version: u64,
}

impl SealedRef {
    /// Plaintext reference.
    pub fn plain(&self) -> FileRef {
        FileRef {
            hash: self.hash,
            version: self.version,
        }
    }
}

impl SpacePointer {
    /// Structural rules.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if !is_space_id(&self.space) {
            return Err(ProtocolError::Invalid("space-pointer: space".into()));
        }
        Ok(())
    }
}

/// Argon2id parameters of a link file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkKdf {
    /// Always `argon2id`.
    pub alg: String,
    /// Salt (Base64, 16 bytes).
    pub salt: String,
    /// Memory in KiB.
    pub m_kib: u32,
    /// Iterations.
    pub t: u32,
    /// Parallelism.
    pub p: u32,
}

impl LinkKdf {
    /// Spec §6.11: `alg` = `argon2id`, values within the limits; otherwise reject without computing.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.alg != "argon2id" {
            return Err(ProtocolError::Invalid("kdf.alg".into()));
        }
        if !(KDF_M_KIB_MIN..=KDF_M_KIB_MAX).contains(&self.m_kib)
            || !(KDF_T_MIN..=KDF_T_MAX).contains(&self.t)
            || !(1..=KDF_P_MAX).contains(&self.p)
        {
            return Err(ProtocolError::Invalid(
                "kdf: values outside the limits".into(),
            ));
        }
        Ok(())
    }
}

/// Link file `GET {pub}/links/{locator}.json` (static level).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkFile {
    /// Version, always 1.
    pub link: u32,
    /// Passphrase required: Argon2id parameters.
    pub kdf: Option<LinkKdf>,
    /// Nonce (Base64, 12 Bytes).
    pub nonce: String,
    /// Ciphertext with tag (Base64).
    pub sealed: String,
}

/// Plaintext of a link file.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkPayload {
    /// Area.
    pub space: String,
    /// Area keys of all epochs the link opens.
    pub keys: Vec<EpochKey>,
    /// What the client opens after unlocking.
    pub open: Option<LinkOpen>,
    /// Hint to honest clients: do not reopen afterwards.
    pub not_after: Option<UtcTime>,
}

/// Area key of one epoch.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpochKey {
    /// Epoch.
    pub epoch: u32,
    /// Key (Base64, 32 bytes).
    pub key: String,
}

impl std::fmt::Debug for EpochKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "EpochKey({}, …)", self.epoch)
    }
}

/// Target after unlocking.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkOpen {
    /// Product page.
    pub item: Option<ItemId>,
}

/// Area keys from an entitlement `GET {me|device}/space-keys/{space}` (DSSE of role
/// `entitlements`, type `application/vnd.fsip.space-keys+json`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceKeysFile {
    /// Server-ID.
    pub aud: ServerId,
    /// Holder.
    pub sub: String,
    /// Binding.
    pub cnf: Option<Cnf>,
    /// Area.
    pub space: String,
    /// Keys per epoch.
    pub keys: Vec<EpochKey>,
    /// Issued.
    pub issued_at: Option<UtcTime>,
}

/// `spaces` entry in the entitlement list.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceEntitlement {
    /// Area.
    pub space: String,
    /// `active` or `ended`.
    pub state: Option<crate::enums::EntitlementState>,
    /// Origin.
    pub source: Option<crate::enums::EntitlementSource>,
    /// Valid until.
    pub valid_until: Option<UtcTime>,
    /// Reason for the end.
    pub ended_reason: Option<crate::enums::EndedReason>,
}

impl SpaceEntitlement {
    /// Active?
    pub fn is_active(&self) -> bool {
        !matches!(self.state, Some(crate::enums::EntitlementState::Ended))
    }
}

// ---------------------------------------------------------------------------
// realms@1 (only `members`)
// ---------------------------------------------------------------------------

/// The only area in `realms@1`.
pub const MEMBERS: &str = "members";

/// Pointer `GET {me}/realm-pointer` (DSSE of role `timestamp`, type
/// `application/vnd.fsip.realm-pointer+json`), the same for all accounts.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RealmPointer {
    /// Always `members`.
    pub realm: String,
    /// Snapshot of the area.
    pub snapshot: FileRef,
    /// Expiry.
    pub expires: UtcTime,
    /// Server time.
    pub server_time: Option<UtcTime>,
}

/// Response of `POST {me}/realm-grant`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RealmGrant {
    /// Opaque query (`fsip_grant=…`), at most 2,048 characters.
    pub query: String,
    /// Expiry.
    pub expires_at: UtcTime,
}

/// Maximum length of [`RealmGrant::query`].
pub const MAX_GRANT_QUERY: usize = 2048;

impl RealmGrant {
    /// Spec §7 "Fetching protected files" item 3: only characters RFC 3986 allows in a query,
    /// at most 2,048 characters, no `#`.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        let ok = !self.query.is_empty()
            && self.query.len() <= MAX_GRANT_QUERY
            && self
                .query
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/?%".contains(&b));
        if ok {
            Ok(())
        } else {
            Err(ProtocolError::Invalid("realm-grant: query".into()))
        }
    }
}

/// Delivery of the area: `token` or `grant`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RealmsConfig {
    /// `token` (default) or `grant`.
    pub delivery: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_ids() {
        assert!(is_space_id("s-5b0e9c41d07a3b4e55a0c1d2e3f4a5b6"));
        assert!(!is_space_id("s-5B0E9C41D07A3B4E55A0C1D2E3F4A5B6"));
        assert!(!is_space_id("s-patrons"));
        assert!(!is_space_id("members"));
    }

    #[test]
    fn kdf_limits() {
        let mut k = LinkKdf {
            alg: "argon2id".into(),
            salt: String::new(),
            m_kib: 65_536,
            t: 3,
            p: 4,
        };
        assert!(k.validate().is_ok());
        k.m_kib = 1 << 20; // 1 GiB → rejected without computing
        assert!(k.validate().is_err());
        k.m_kib = 65_536;
        k.alg = "scrypt".into();
        assert!(k.validate().is_err());
    }

    #[test]
    fn grant_query() {
        let mut g = RealmGrant {
            query: "fsip_grant=eyJhbGciOi.abc-_".into(),
            expires_at: "2027-01-01T00:00:00Z".parse().unwrap(),
        };
        assert!(g.validate().is_ok());
        g.query = "a b".into();
        assert!(g.validate().is_err());
        g.query = "x#y".into();
        assert!(g.validate().is_err());
    }
}
