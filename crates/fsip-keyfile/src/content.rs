//! Export of an item's content keys (`fsip-content-keys-v1`).
//!
//! Plaintext form (`keys`) for secret stores, sealed form (`sealed`) for
//! everything else. The sealed form is bound to the item (AAD).

use base64::Engine as _;
use fsip_protocol::{ItemId, UtcTime};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::{KeyfileError, Result};
use crate::sealed::{KdfParams, Sealed};

/// Format ID.
pub const CONTENT_KEYS_FORMAT: &str = "fsip-content-keys-v1";

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// One content key (epoch).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct ExportedKey {
    /// `key_id` from the manifest (e.g. `e1`).
    pub key_id: String,
    /// 32 Bytes, Base64.
    pub key: String,
    /// Release the key only from this time on (pre-download).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[zeroize(skip)]
    pub release_at: Option<UtcTime>,
}

impl std::fmt::Debug for ExportedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExportedKey")
            .field("key_id", &self.key_id)
            .field("key", &"<redacted>")
            .finish()
    }
}

impl ExportedKey {
    /// Key bytes (32).
    pub fn bytes(&self) -> Result<Zeroizing<[u8; 32]>> {
        let raw = Zeroizing::new(
            B64.decode(self.key.trim())
                .map_err(|_| KeyfileError::Format(format!("{}: not Base64", self.key_id)))?,
        );
        let arr: [u8; 32] = raw
            .as_slice()
            .try_into()
            .map_err(|_| KeyfileError::Format(format!("{}: not 32 bytes", self.key_id)))?;
        Ok(Zeroizing::new(arr))
    }
}

/// File with the content keys of one item.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContentKeyFile {
    /// Always [`CONTENT_KEYS_FORMAT`].
    pub format: String,
    /// Item.
    pub item: ItemId,
    /// Plaintext keys (only without `sealed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<Vec<ExportedKey>>,
    /// Sealed list (JSON array of [`ExportedKey`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<Sealed>,
}

fn label(item: &ItemId) -> String {
    format!("fsip content keys v1|{item}")
}

impl ContentKeyFile {
    /// Plaintext file.
    pub fn plain(item: ItemId, keys: Vec<ExportedKey>) -> Self {
        Self {
            format: CONTENT_KEYS_FORMAT.into(),
            item,
            keys: Some(keys),
            sealed: None,
        }
    }

    /// Sealed file.
    pub fn seal(
        item: ItemId,
        keys: &[ExportedKey],
        passphrase: &str,
        params: KdfParams,
    ) -> Result<Self> {
        let json = Zeroizing::new(serde_json::to_vec(keys)?);
        let sealed = Sealed::seal(&json, passphrase, params, &label(&item))?;
        Ok(Self {
            format: CONTENT_KEYS_FORMAT.into(),
            item,
            keys: None,
            sealed: Some(sealed),
        })
    }

    /// Reads the file (without decrypting).
    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let f: Self = serde_json::from_slice(bytes)?;
        if f.format != CONTENT_KEYS_FORMAT {
            return Err(KeyfileError::Format(format!(
                "format {} instead of {CONTENT_KEYS_FORMAT}",
                f.format
            )));
        }
        if f.keys.is_some() == f.sealed.is_some() {
            return Err(KeyfileError::Format(
                "expected exactly one of keys and sealed".into(),
            ));
        }
        Ok(f)
    }

    /// Does the file need a passphrase?
    pub fn is_sealed(&self) -> bool {
        self.sealed.is_some()
    }

    /// Returns the keys; `passphrase` is only needed for sealed files.
    pub fn open(&self, passphrase: Option<&str>) -> Result<Vec<ExportedKey>> {
        let keys = match (&self.keys, &self.sealed) {
            (Some(k), None) => k.clone(),
            (None, Some(s)) => {
                let pw = passphrase.ok_or_else(|| {
                    KeyfileError::NoPassphrase(format!("content keys {}", self.item))
                })?;
                let plain = s.open(pw, &label(&self.item))?;
                serde_json::from_slice(&plain)?
            }
            _ => {
                return Err(KeyfileError::Format(
                    "expected exactly one of keys and sealed".into(),
                ));
            }
        };
        for k in &keys {
            k.bytes()?;
        }
        Ok(keys)
    }

    /// Serializes.
    pub fn to_json(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec_pretty(self)?)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn keys() -> Vec<ExportedKey> {
        vec![ExportedKey {
            key_id: "e1".into(),
            key: B64.encode([7u8; 32]),
            release_at: None,
        }]
    }

    #[test]
    fn plain_and_sealed() {
        let item = ItemId::new("de.x.game");
        let p = ContentKeyFile::plain(item.clone(), keys());
        let p = ContentKeyFile::from_slice(&p.to_json().unwrap()).unwrap();
        assert_eq!(*p.open(None).unwrap()[0].bytes().unwrap(), [7u8; 32]);

        let s = ContentKeyFile::seal(item, &keys(), "pw", KdfParams::TESTING).unwrap();
        let mut s = ContentKeyFile::from_slice(&s.to_json().unwrap()).unwrap();
        assert!(s.is_sealed());
        assert!(s.open(None).is_err());
        assert_eq!(s.open(Some("pw")).unwrap()[0].key_id, "e1");
        // Bound to the item.
        s.item = ItemId::new("de.x.other");
        assert!(s.open(Some("pw")).is_err());
        assert!(!format!("{:?}", keys()).contains(&B64.encode([7u8; 32])));
    }
}
