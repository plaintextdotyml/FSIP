//! Root file `{pub}/root/{n}.json` (spec §4).

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::common::ItemId;
use crate::envelope::RoleName;
use crate::error::ProtocolError;
use crate::hash::KeyId;
use crate::time::UtcTime;

/// The only signature scheme (spec §1).
pub const ALG_ED25519: &str = "ed25519";

/// Public key in the root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicKeyEntry {
    /// Scheme, only `ed25519`.
    pub alg: String,
    /// Raw 32-byte key in Base64 (standard alphabet with padding).
    pub public: String,
}

impl PublicKeyEntry {
    /// New Ed25519 entry from raw bytes.
    pub fn ed25519(public: &[u8; 32]) -> Self {
        Self {
            alg: ALG_ED25519.to_owned(),
            public: base64::engine::general_purpose::STANDARD.encode(public),
        }
    }

    /// Raw 32 bytes. Error on wrong length or wrong scheme.
    pub fn raw_ed25519(&self) -> Result<[u8; 32], ProtocolError> {
        if self.alg != ALG_ED25519 {
            return Err(ProtocolError::Invalid(format!(
                "unknown scheme {}",
                self.alg
            )));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&self.public)
            .map_err(|_| ProtocolError::Base64)?;
        bytes
            .try_into()
            .map_err(|_| ProtocolError::Invalid("public key must be 32 bytes".into()))
    }
}

/// Keys and threshold of a role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleKeys {
    /// Key IDs (only IDs from `keys`).
    pub keyids: Vec<KeyId>,
    /// Minimum number of valid signatures.
    pub threshold: u32,
}

/// Roles of the root.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Roles {
    /// Root.
    pub root: RoleKeys,
    /// Targets.
    pub targets: RoleKeys,
    /// Snapshot.
    pub snapshot: RoleKeys,
    /// Timestamp.
    pub timestamp: RoleKeys,
    /// Entitlements (only with the `entitlements` profile).
    pub entitlements: Option<RoleKeys>,
}

impl Roles {
    /// Role by name.
    pub fn get(&self, role: RoleName) -> Option<&RoleKeys> {
        match role {
            RoleName::Root => Some(&self.root),
            RoleName::Targets => Some(&self.targets),
            RoleName::Snapshot => Some(&self.snapshot),
            RoleName::Timestamp => Some(&self.timestamp),
            RoleName::Entitlements => self.entitlements.as_ref(),
        }
    }
}

/// Delegation of `targets` to publisher keys (spec §4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delegation {
    /// Display name.
    pub name: String,
    /// Key IDs.
    pub keyids: Vec<KeyId>,
    /// Threshold.
    pub threshold: u32,
    /// Item-IDs.
    pub items: Vec<ItemId>,
}

/// Content of the root file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Root {
    /// Starts at 1, increases by exactly 1.
    pub version: u64,
    /// Expiry (required).
    pub expires: UtcTime,
    /// Key ID → key.
    pub keys: BTreeMap<KeyId, PublicKeyEntry>,
    /// Roles.
    pub roles: Roles,
    /// Delegations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delegations: Vec<Delegation>,
    /// Allowed host names (lowercase, optionally with port).
    pub origins: Vec<String>,
}

impl Root {
    /// Delegation that covers the item.
    pub fn delegation_for(&self, item: &ItemId) -> Option<&Delegation> {
        self.delegations
            .iter()
            .find(|d| d.items.iter().any(|i| i == item))
    }

    /// Structural rules from spec §4 that JSON Schema cannot express:
    /// key ID = SHA-256 of `public`, roles name only known keys,
    /// `1 ≤ threshold ≤ |keyids|`, no duplicate IDs, an item in at most one
    /// delegation, at least one lowercase `origin`, `version ≥ 1`.
    pub fn validate_structure(&self) -> Result<(), ProtocolError> {
        let bad = |m: String| Err(ProtocolError::Invalid(m));
        if self.version < 1 {
            return bad("root.version must be ≥ 1".into());
        }
        for (id, entry) in &self.keys {
            let raw = entry.raw_ed25519()?;
            if KeyId::from_public_key(&raw) != *id {
                return bad(format!("key ID {id} does not match the key"));
            }
        }
        let check_role = |name: &str, r: &RoleKeys| -> Result<(), ProtocolError> {
            let unique: BTreeSet<_> = r.keyids.iter().collect();
            if unique.len() != r.keyids.len() {
                return Err(ProtocolError::Invalid(format!("{name}: duplicate key ID")));
            }
            if r.threshold < 1 || r.threshold as usize > r.keyids.len() {
                return Err(ProtocolError::Invalid(format!("{name}: invalid threshold")));
            }
            if let Some(k) = r.keyids.iter().find(|k| !self.keys.contains_key(k)) {
                return Err(ProtocolError::Invalid(format!("{name}: unknown key {k}")));
            }
            Ok(())
        };
        check_role("root", &self.roles.root)?;
        check_role("targets", &self.roles.targets)?;
        check_role("snapshot", &self.roles.snapshot)?;
        check_role("timestamp", &self.roles.timestamp)?;
        if let Some(e) = &self.roles.entitlements {
            check_role("entitlements", e)?;
        }
        let mut seen_items = BTreeSet::new();
        for d in &self.delegations {
            check_role(
                &format!("delegation {}", d.name),
                &RoleKeys {
                    keyids: d.keyids.clone(),
                    threshold: d.threshold,
                },
            )?;
            for item in &d.items {
                if !seen_items.insert(item.clone()) {
                    return bad(format!("item {item} is in more than one delegation"));
                }
            }
        }
        if self.origins.is_empty() {
            return bad("origins must not be empty".into());
        }
        if let Some(o) = self.origins.iter().find(|o| !is_valid_origin(o)) {
            return bad(format!("invalid origin {o}"));
        }
        Ok(())
    }
}

/// Lowercase host name without scheme and path, optionally with port (spec §4).
pub fn is_valid_origin(o: &str) -> bool {
    let (host, port) = match o.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (o, None),
    };
    if let Some(p) = port {
        if p.is_empty() || p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
    }
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        assert!(is_valid_origin("firma.de"));
        assert!(is_valid_origin("apps.firma.de:8443"));
        assert!(!is_valid_origin("https://firma.de"));
        assert!(!is_valid_origin("Firma.de"));
        assert!(!is_valid_origin("company.de/path"));
    }
}
