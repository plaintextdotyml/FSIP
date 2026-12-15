//! Encrypted content and license keys of an item (passphrase `secrets`).

use std::collections::BTreeMap;

use base64::Engine as _;
use fsip_delivery::ContentKey;
use fsip_protocol::ItemId;
use rand_core::RngCore as _;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{CliError, Result, json_err};
use crate::fsutil;
use crate::keystore::{Passphrases, Sealed};
use crate::project::Project;

/// Passphrase scope for content and license keys.
pub const SCOPE: &str = "secrets";

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// Content keys per epoch (`key_id` → key, Base64).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ContentKeys {
    /// All epochs.
    pub epochs: BTreeMap<String, String>,
}

impl ContentKeys {
    /// Creates a new epoch `e<n>` and returns its ID.
    pub fn new_epoch(&mut self) -> String {
        let id = format!("e{}", self.epochs.len() + 1);
        let mut k = Zeroizing::new([0u8; 32]);
        rand_core::OsRng.fill_bytes(k.as_mut());
        self.epochs.insert(id.clone(), B64.encode(k.as_ref()));
        id
    }

    /// Key of an epoch.
    pub fn get(&self, id: &str) -> Result<ContentKey> {
        let b64 = self
            .epochs
            .get(id)
            .ok_or_else(|| CliError::Key(format!("content key {id} missing")))?;
        ContentKey::from_base64(b64).map_err(CliError::from)
    }
}

/// Sold or issued license keys of an item (spec §8 "Selling without a backend").
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Licenses {
    /// License keys in display form (`XXXX-XXXX-XXXX-XXXX`).
    pub keys: Vec<String>,
}

impl Licenses {
    /// Creates a new license key (80 bits, Base32 without confusable characters).
    pub fn generate() -> String {
        const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
        let mut raw = [0u8; 16];
        rand_core::OsRng.fill_bytes(&mut raw);
        let chars: Vec<char> = raw
            .iter()
            .map(|b| char::from(ALPHABET[usize::from(*b) % ALPHABET.len()]))
            .collect();
        chars
            .chunks(4)
            .map(|c| c.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join("-")
    }
}

fn label(kind: &str, item: &ItemId) -> String {
    format!("fsip secret v1|{kind}|{item}")
}

/// Loads a secret or returns the default if there is none yet.
pub fn load<T: DeserializeOwned + Default>(
    p: &Project,
    item: &ItemId,
    kind: &str,
    pw: &mut Passphrases,
) -> Result<T> {
    let path = p.secret_path(item, kind);
    let Some(sealed) = fsutil::read_json_opt::<Sealed>(&path)? else {
        return Ok(T::default());
    };
    let plain = sealed.open(&pw.get(SCOPE, false)?, &label(kind, item))?;
    serde_json::from_slice(&plain).map_err(json_err(path.display().to_string()))
}

/// Stores a secret encrypted (permissions 0600).
pub fn save<T: Serialize>(
    p: &Project,
    item: &ItemId,
    kind: &str,
    value: &T,
    pw: &mut Passphrases,
) -> Result<()> {
    let path = p.secret_path(item, kind);
    let plain = Zeroizing::new(fsutil::to_json(kind, value)?);
    let sealed = Sealed::seal(
        &plain,
        &pw.get(SCOPE, false)?,
        p.config.keys.kdf,
        &label(kind, item),
    )?;
    fsutil::write_json_pretty(&path, &sealed)?;
    fsutil::restrict_permissions(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn license_format() {
        let k = Licenses::generate();
        assert_eq!(k.len(), 19);
        assert_eq!(k.matches('-').count(), 3);
        assert_ne!(k, Licenses::generate());
    }

    #[test]
    fn epochs() {
        let mut c = ContentKeys::default();
        assert_eq!(c.new_epoch(), "e1");
        assert_eq!(c.new_epoch(), "e2");
        assert!(c.get("e2").is_ok());
        assert!(c.get("e3").is_err());
    }
}
