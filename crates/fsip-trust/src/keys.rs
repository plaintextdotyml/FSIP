//! Ed25519 keys and key IDs (spec §1).

use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use fsip_protocol::{KeyId, PublicKeyEntry};
use zeroize::Zeroizing;

use crate::error::{Result, TrustError};

/// Public key from the root with a verified key ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicKey {
    id: KeyId,
    key: VerifyingKey,
}

impl PublicKey {
    /// From raw 32 bytes.
    pub fn from_bytes(raw: &[u8; 32]) -> Result<Self> {
        let key =
            VerifyingKey::from_bytes(raw).map_err(|e| TrustError::InvalidKey(e.to_string()))?;
        Ok(Self {
            id: KeyId::from_public_key(raw),
            key,
        })
    }

    /// From a root entry; checks that the ID is the SHA-256 of the bytes (spec §4).
    pub fn from_entry(id: &KeyId, entry: &PublicKeyEntry) -> Result<Self> {
        let raw = entry.raw_ed25519()?;
        let pk = Self::from_bytes(&raw)?;
        if pk.id != *id {
            return Err(TrustError::InvalidKey(format!(
                "key ID {id} does not match"
            )));
        }
        Ok(pk)
    }

    /// Key ID.
    pub fn id(&self) -> KeyId {
        self.id
    }

    /// Raw bytes.
    pub fn to_bytes(&self) -> [u8; 32] {
        self.key.to_bytes()
    }

    /// Access for verification.
    pub(crate) fn verifying_key(&self) -> &VerifyingKey {
        &self.key
    }
}

/// Signing key (for the packaging tool, server, tests). Zeroed on drop.
pub struct KeyPair {
    key: SigningKey,
}

impl std::fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyPair")
            .field("key_id", &self.key_id())
            .finish_non_exhaustive()
    }
}

impl KeyPair {
    /// Generates a new key from the operating system's randomness.
    pub fn generate() -> Self {
        Self {
            key: SigningKey::generate(&mut rand_core::OsRng),
        }
    }

    /// From the 32-byte secret (Ed25519 seed).
    pub fn from_secret_bytes(secret: &[u8; 32]) -> Self {
        Self {
            key: SigningKey::from_bytes(secret),
        }
    }

    /// The 32-byte secret (zeroed on drop).
    pub fn secret_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.key.to_bytes())
    }

    /// Public key.
    pub fn public_key(&self) -> PublicKey {
        let raw = self.key.verifying_key().to_bytes();
        PublicKey {
            id: KeyId::from_public_key(&raw),
            key: self.key.verifying_key(),
        }
    }

    /// Key ID.
    pub fn key_id(&self) -> KeyId {
        self.public_key().id()
    }

    /// Entry for `root.keys`.
    pub fn public_entry(&self) -> PublicKeyEntry {
        PublicKeyEntry::ed25519(&self.key.verifying_key().to_bytes())
    }

    /// Signs bytes (for DSSE: the PAE bytes).
    pub fn sign_raw(&self, msg: &[u8]) -> [u8; 64] {
        self.key.sign(msg).to_bytes()
    }
}
