//! Signing key file `fsip-key-v1` (one role, one Ed25519 key).

use std::path::Path;

use fsip_protocol::{KeyId, UtcTime};
use fsip_trust::KeyPair;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{KeyfileError, Result};
use crate::sealed::{KdfParams, Sealed};

/// Format ID.
pub const KEY_FORMAT: &str = "fsip-key-v1";

/// Signing key file (`keys/<role>[-n].key.json` or export).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyFile {
    /// Always [`KEY_FORMAT`].
    pub format: String,
    /// Role (`root`, `targets`, `snapshot`, `timestamp`, `entitlements`, publisher).
    pub role: String,
    /// Key ID (plain hex).
    pub key_id: KeyId,
    /// Public key (Base64, 32 bytes).
    pub public: String,
    /// Created.
    pub created: UtcTime,
    /// Sealed Ed25519 secret.
    pub secret: Sealed,
}

fn key_label(role: &str, id: &KeyId) -> String {
    format!("fsip key v1|{role}|{id}")
}

impl KeyFile {
    /// Seals a key pair for `role`.
    pub fn seal(role: &str, kp: &KeyPair, passphrase: &str, params: KdfParams) -> Result<Self> {
        let id = kp.key_id();
        Ok(Self {
            format: KEY_FORMAT.into(),
            role: role.into(),
            key_id: id,
            public: kp.public_entry().public,
            created: UtcTime::now_system(),
            secret: Sealed::seal(
                kp.secret_bytes().as_ref(),
                passphrase,
                params,
                &key_label(role, &id),
            )?,
        })
    }

    /// Reads the file (without decrypting).
    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let f: Self = serde_json::from_slice(bytes)?;
        if f.format != KEY_FORMAT {
            return Err(KeyfileError::Format(format!(
                "format {} instead of {KEY_FORMAT}",
                f.format
            )));
        }
        Ok(f)
    }

    /// Opens the 32-byte seed and checks that it matches the stored ID.
    pub fn open_seed(&self, passphrase: &str) -> Result<Zeroizing<[u8; 32]>> {
        let raw = self
            .secret
            .open(passphrase, &key_label(&self.role, &self.key_id))?;
        let arr: [u8; 32] = raw
            .as_slice()
            .try_into()
            .map_err(|_| KeyfileError::Format("secret is not 32 bytes".into()))?;
        let seed = Zeroizing::new(arr);
        if KeyPair::from_secret_bytes(&seed).key_id() != self.key_id {
            return Err(KeyfileError::Mismatch(format!("key ID {}", self.key_id)));
        }
        Ok(seed)
    }

    /// Opens the key pair.
    pub fn open(&self, passphrase: &str) -> Result<KeyPair> {
        Ok(KeyPair::from_secret_bytes(&*self.open_seed(passphrase)?))
    }

    /// Checks that the file carries the expected role.
    pub fn expect_role(&self, role: &str) -> Result<()> {
        if self.role == role {
            Ok(())
        } else {
            Err(KeyfileError::Mismatch(format!(
                "role {} instead of {role}",
                self.role
            )))
        }
    }

    /// Serializes (for files; the caller sets permissions).
    pub fn to_json(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec_pretty(self)?)
    }

    /// Reads and opens a file in one step.
    pub fn open_path(path: &Path, passphrase: &str) -> Result<KeyPair> {
        let bytes = std::fs::read(path)
            .map_err(|e| KeyfileError::Format(format!("{}: {e}", path.display())))?;
        Self::from_slice(&bytes)?.open(passphrase)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn roundtrip_and_role_binding() {
        let kp = KeyPair::generate();
        let f = KeyFile::seal("timestamp", &kp, "secret", KdfParams::TESTING).unwrap();
        assert_eq!(f.open("secret").unwrap().key_id(), kp.key_id());
        assert!(f.open("wrong").is_err());
        let mut other = f.clone();
        other.role = "root".into();
        assert!(other.open("secret").is_err());
        let back = KeyFile::from_slice(&f.to_json().unwrap()).unwrap();
        assert!(back.expect_role("timestamp").is_ok());
        assert!(back.expect_role("entitlements").is_err());
    }
}
