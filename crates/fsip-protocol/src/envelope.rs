//! DSSE envelope (spec §1) and `payloadType` constants.
//!
//! Only the data format lives here. Verification and signing: crate `fsip-trust`.

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::error::ProtocolError;

/// `payloadType` constants (spec §1, §11).
pub mod payload_type {
    /// Server manifest (`/.well-known/fsip.json`), role `targets`.
    pub const SERVER: &str = "application/vnd.fsip.server+json";
    /// Root, role `root`.
    pub const ROOT: &str = "application/vnd.fsip.root+json";
    /// Timestamp, role `timestamp`.
    pub const TIMESTAMP: &str = "application/vnd.fsip.timestamp+json";
    /// Snapshot root, role `snapshot`.
    pub const SNAPSHOT: &str = "application/vnd.fsip.snapshot+json";
    /// Catalog part, role `targets`.
    pub const CATALOG: &str = "application/vnd.fsip.catalog+json";
    /// Product page, role `targets`.
    pub const ITEM: &str = "application/vnd.fsip.item+json";
    /// Release list, role `targets`.
    pub const RELEASES: &str = "application/vnd.fsip.releases+json";
    /// Release manifest (head), role `targets` (+ publisher).
    pub const MANIFEST: &str = "application/vnd.fsip.manifest+json";
    /// Layout, role `targets`.
    pub const LAYOUT: &str = "application/vnd.fsip.layout+json";
    /// Store design (profile `look@1`), role `targets`.
    pub const LOOK: &str = "application/vnd.fsip.look+json";
    /// Head and archive of a news feed (spec §6 "News"), role `targets`.
    pub const NEWS: &str = "application/vnd.fsip.news+json";
    /// A post of a news feed, role `targets`.
    pub const POST: &str = "application/vnd.fsip.post+json";
    /// Translations, role `targets`.
    pub const STRINGS: &str = "application/vnd.fsip.strings+json";
    /// Search data, role `targets`.
    pub const SEARCH_INDEX: &str = "application/vnd.fsip.search-index+json";
    /// Entitlements head, role `entitlements`.
    pub const ENTITLEMENTS: &str = "application/vnd.fsip.entitlements+json";
    /// Content keys, role `entitlements`.
    pub const KEYS: &str = "application/vnd.fsip.keys+json";
    /// Pointer to the `members` area (`realms@1`), role `timestamp`.
    pub const REALM_POINTER: &str = "application/vnd.fsip.realm-pointer+json";
    /// Pointer to an access area (`spaces@1`), role `timestamp`.
    pub const SPACE_POINTER: &str = "application/vnd.fsip.space-pointer+json";
    /// Area keys from an entitlement (`spaces@1`), role `entitlements`.
    pub const SPACE_KEYS: &str = "application/vnd.fsip.space-keys+json";
    /// Attestation (in-toto Statement v1).
    pub const IN_TOTO: &str = "application/vnd.in-toto+json";
}

/// Kind of a signed file, derived from the `payloadType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PayloadKind {
    /// Server-Manifest.
    Server,
    /// Root.
    Root,
    /// Timestamp.
    Timestamp,
    /// Snapshot root.
    Snapshot,
    /// Catalog part.
    Catalog,
    /// Product page.
    Item,
    /// Release list.
    Releases,
    /// Release manifest head.
    Manifest,
    /// Layout.
    Layout,
    /// Design (`look@1`).
    Look,
    /// Translations.
    Strings,
    /// Search data.
    SearchIndex,
    /// News head or archive part.
    News,
    /// News post.
    Post,
    /// Entitlements head.
    Entitlements,
    /// Content keys.
    Keys,
    /// Attestation.
    Attestation,
    /// Pointer to the `members` area.
    RealmPointer,
    /// Pointer to an access area.
    SpacePointer,
    /// Area keys.
    SpaceKeys,
}

/// Role that signs a file kind (spec §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoleName {
    /// Root.
    Root,
    /// Content.
    Targets,
    /// Table of contents.
    Snapshot,
    /// Freshness.
    Timestamp,
    /// Entitlements.
    Entitlements,
}

impl RoleName {
    /// Name as in the JSON.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::Targets => "targets",
            Self::Snapshot => "snapshot",
            Self::Timestamp => "timestamp",
            Self::Entitlements => "entitlements",
        }
    }
}

impl PayloadKind {
    /// All kinds.
    pub const ALL: [PayloadKind; 20] = [
        Self::Server,
        Self::Root,
        Self::Timestamp,
        Self::Snapshot,
        Self::Catalog,
        Self::Item,
        Self::Releases,
        Self::Manifest,
        Self::Layout,
        Self::Look,
        Self::Strings,
        Self::SearchIndex,
        Self::News,
        Self::Post,
        Self::Entitlements,
        Self::Keys,
        Self::Attestation,
        Self::RealmPointer,
        Self::SpacePointer,
        Self::SpaceKeys,
    ];

    /// The fixed `payloadType`.
    pub fn media_type(&self) -> &'static str {
        use payload_type as p;
        match self {
            Self::Server => p::SERVER,
            Self::Root => p::ROOT,
            Self::Timestamp => p::TIMESTAMP,
            Self::Snapshot => p::SNAPSHOT,
            Self::Catalog => p::CATALOG,
            Self::Item => p::ITEM,
            Self::Releases => p::RELEASES,
            Self::Manifest => p::MANIFEST,
            Self::Layout => p::LAYOUT,
            Self::Look => p::LOOK,
            Self::Strings => p::STRINGS,
            Self::SearchIndex => p::SEARCH_INDEX,
            Self::News => p::NEWS,
            Self::Post => p::POST,
            Self::Entitlements => p::ENTITLEMENTS,
            Self::Keys => p::KEYS,
            Self::Attestation => p::IN_TOTO,
            Self::RealmPointer => p::REALM_POINTER,
            Self::SpacePointer => p::SPACE_POINTER,
            Self::SpaceKeys => p::SPACE_KEYS,
        }
    }

    /// Kind from a `payloadType` (exact comparison).
    pub fn from_media_type(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.media_type() == s)
    }

    /// Role that signs this kind. `None` for attestations (auditor, appendix B).
    pub fn role(&self) -> Option<RoleName> {
        Some(match self {
            Self::Root => RoleName::Root,
            Self::Timestamp | Self::RealmPointer | Self::SpacePointer => RoleName::Timestamp,
            Self::Snapshot => RoleName::Snapshot,
            Self::Entitlements | Self::Keys | Self::SpaceKeys => RoleName::Entitlements,
            Self::Attestation => return None,
            _ => RoleName::Targets,
        })
    }
}

/// A signature in the envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvelopeSignature {
    /// Key ID (plain hex). Kept as a string so that foreign signatures
    /// do not make the envelope unreadable.
    pub keyid: String,
    /// Signature in Base64.
    pub sig: String,
}

/// DSSE envelope: the bytes of the JSON content unchanged in Base64 plus signatures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    /// Fixed type of the file.
    #[serde(rename = "payloadType")]
    pub payload_type: String,
    /// Content in Base64.
    pub payload: String,
    /// Signatures.
    pub signatures: Vec<EnvelopeSignature>,
}

/// Decodes Base64 in the standard or URL alphabet, with or without padding
/// (the schema allows both).
pub fn decode_base64_lenient(s: &str) -> Result<Vec<u8>, ProtocolError> {
    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
    let trimmed = s.trim_end_matches('=');
    let url = s.contains('-') || s.contains('_');
    let res = if url {
        URL_SAFE_NO_PAD
            .decode(trimmed)
            .or_else(|_| URL_SAFE.decode(s))
    } else {
        STANDARD_NO_PAD
            .decode(trimmed)
            .or_else(|_| STANDARD.decode(s))
    };
    res.map_err(|_| ProtocolError::Base64)
}

impl Envelope {
    /// Reads an envelope from the bytes of a file.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, ProtocolError> {
        Ok(serde_json::from_slice(bytes)?)
    }

    /// Serializes the envelope as JSON.
    pub fn to_vec(&self) -> Result<Vec<u8>, ProtocolError> {
        Ok(serde_json::to_vec(self)?)
    }

    /// Decoded payload bytes, **without** signature verification.
    pub fn payload_bytes(&self) -> Result<Vec<u8>, ProtocolError> {
        decode_base64_lenient(&self.payload)
    }

    /// Kind according to `payloadType`, if known.
    pub fn kind(&self) -> Option<PayloadKind> {
        PayloadKind::from_media_type(&self.payload_type)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_roundtrip() {
        for k in PayloadKind::ALL {
            assert_eq!(PayloadKind::from_media_type(k.media_type()), Some(k));
        }
        assert_eq!(PayloadKind::Keys.role(), Some(RoleName::Entitlements));
        assert_eq!(PayloadKind::Layout.role(), Some(RoleName::Targets));
        assert_eq!(PayloadKind::from_media_type("application/json"), None);
    }

    #[test]
    fn lenient_base64() {
        assert_eq!(decode_base64_lenient("aGk=").unwrap(), b"hi");
        assert_eq!(decode_base64_lenient("aGk").unwrap(), b"hi");
        assert_eq!(decode_base64_lenient("-_8").unwrap(), vec![0xfb, 0xff]);
        assert!(decode_base64_lenient("**").is_err());
    }
}
