//! Content keys (spec §7, §8).

use std::collections::BTreeMap;

use fsip_protocol::KeysFile;
use fsip_protocol::envelope::decode_base64_lenient;
use zeroize::Zeroizing;

use crate::error::{DeliveryError, Result};

/// AES-256 key of an item. Zeroed on drop; `Debug` shows nothing.
#[derive(Clone)]
pub struct ContentKey(Zeroizing<[u8; 32]>);

impl ContentKey {
    /// Aus 32 Bytes.
    pub fn from_bytes(b: [u8; 32]) -> Self {
        Self(Zeroizing::new(b))
    }

    /// Aus Base64 (32 Bytes).
    pub fn from_base64(s: &str) -> Result<Self> {
        let raw = Zeroizing::new(decode_base64_lenient(s)?);
        let arr: [u8; 32] = raw.as_slice().try_into().map_err(|_| DeliveryError::Size {
            what: "content key",
            detail: "not 32 bytes".into(),
        })?;
        Ok(Self::from_bytes(arr))
    }

    /// Raw bytes.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for ContentKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ContentKey(…)")
    }
}

/// Keyring: `key_id` → key.
#[derive(Debug, Clone, Default)]
pub struct ContentKeyring {
    keys: BTreeMap<String, ContentKey>,
}

impl ContentKeyring {
    /// Empty.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a key.
    pub fn insert(&mut self, key_id: impl Into<String>, key: ContentKey) {
        self.keys.insert(key_id.into(), key);
    }

    /// Key by ID.
    pub fn get(&self, key_id: &str) -> Option<&ContentKey> {
        self.keys.get(key_id)
    }

    /// All keys (ID, key).
    pub fn iter(&self) -> impl Iterator<Item = (&str, &ContentKey)> {
        self.keys.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Count.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Empty?
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Takes all keys of a verified key file (`GET {me}/keys/{item}`).
    pub fn extend_from_keys_file(&mut self, file: &KeysFile) -> Result<()> {
        for k in &file.keys {
            self.insert(k.key_id.clone(), ContentKey::from_base64(&k.key)?);
        }
        Ok(())
    }

    /// Adds another keyring.
    pub fn merge(&mut self, other: ContentKeyring) {
        self.keys.extend(other.keys);
    }
}
