//! Selling without a backend: `license_wrapped_keys` (spec §8).
//!
//! 1. Normalize the license key: remove spaces and hyphens,
//!    uppercase `a–z`; UTF-8 is the input material.
//! 2. HKDF-SHA-256 with `salt` = 32 raw bytes of the server ID,
//!    `info` = `fsip license v1|<item>`, length 32.
//! 3. Every content key is wrapped with AES-256-GCM; nonce of 12 random bytes,
//!    AAD = `key_id`, `wrapped` = ciphertext + tag (48 bytes).

use base64::Engine as _;
use fsip_protocol::envelope::decode_base64_lenient;
use fsip_protocol::{ItemId, LicenseWrappedKey, ServerId};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::chunk::{aes_gcm_decrypt, aes_gcm_encrypt};
use crate::error::{DeliveryError, Result};
use crate::keys::{ContentKey, ContentKeyring};

/// Prefix of `info` in the key derivation.
pub const LICENSE_INFO_PREFIX: &str = "fsip license v1|";

/// Normalizes a license key.
///
/// ```
/// assert_eq!(fsip_delivery::license::normalize_license_key("abcd-efgh ijkl-mnop"), "ABCDEFGHIJKLMNOP");
/// ```
pub fn normalize_license_key(input: &str) -> String {
    input
        .chars()
        .filter(|c| *c != ' ' && *c != '-')
        .map(|c| {
            if c.is_ascii_lowercase() {
                c.to_ascii_uppercase()
            } else {
                c
            }
        })
        .collect()
}

/// Derives the unwrapping key from the license key, server ID and item.
pub fn derive_license_kek(
    license_key: &str,
    server_id: &ServerId,
    item: &ItemId,
) -> Result<ContentKey> {
    let ikm = Zeroizing::new(normalize_license_key(license_key));
    let hk = Hkdf::<Sha256>::new(Some(server_id.as_bytes()), ikm.as_bytes());
    let info = format!("{LICENSE_INFO_PREFIX}{item}");
    let mut okm = Zeroizing::new([0u8; 32]);
    hk.expand(info.as_bytes(), okm.as_mut())
        .map_err(|_| DeliveryError::Size {
            what: "HKDF",
            detail: "length".into(),
        })?;
    Ok(ContentKey::from_bytes(*okm))
}

fn nonce12(b64: &str) -> Result<[u8; 12]> {
    decode_base64_lenient(b64)?
        .as_slice()
        .try_into()
        .map_err(|_| DeliveryError::Size {
            what: "Nonce",
            detail: "not 12 bytes".into(),
        })
}

/// Unwraps all content keys. Every GCM error means "invalid license key".
pub fn unwrap_license_keys(
    wrapped: &[LicenseWrappedKey],
    license_key: &str,
    server_id: &ServerId,
    item: &ItemId,
) -> Result<ContentKeyring> {
    let kek = derive_license_kek(license_key, server_id, item)?;
    let mut ring = ContentKeyring::new();
    for w in wrapped {
        let nonce = nonce12(&w.nonce)?;
        let ct = decode_base64_lenient(&w.wrapped)?;
        let plain = Zeroizing::new(
            aes_gcm_decrypt(&kek, &nonce, &ct, w.key_id.as_bytes())
                .map_err(|_| DeliveryError::InvalidLicenseKey)?,
        );
        let arr: [u8; 32] = plain
            .as_slice()
            .try_into()
            .map_err(|_| DeliveryError::InvalidLicenseKey)?;
        ring.insert(w.key_id.clone(), ContentKey::from_bytes(arr));
    }
    Ok(ring)
}

/// Like [`unwrap_license_keys`], but for manifests with entries for **several**
/// license keys (one wrapping per license and `key_id`): entries whose GCM tag
/// does not match this license key are skipped. Error
/// [`DeliveryError::InvalidLicenseKey`] only if not a single entry matches.
pub fn unwrap_license_keys_any(
    wrapped: &[LicenseWrappedKey],
    license_key: &str,
    server_id: &ServerId,
    item: &ItemId,
) -> Result<ContentKeyring> {
    let kek = derive_license_kek(license_key, server_id, item)?;
    let mut ring = ContentKeyring::new();
    for w in wrapped {
        let nonce = nonce12(&w.nonce)?;
        let ct = decode_base64_lenient(&w.wrapped)?;
        let Ok(plain) = aes_gcm_decrypt(&kek, &nonce, &ct, w.key_id.as_bytes()) else {
            continue;
        };
        let plain = Zeroizing::new(plain);
        let arr: [u8; 32] = plain
            .as_slice()
            .try_into()
            .map_err(|_| DeliveryError::InvalidLicenseKey)?;
        ring.insert(w.key_id.clone(), ContentKey::from_bytes(arr));
    }
    if ring.is_empty() {
        return Err(DeliveryError::InvalidLicenseKey);
    }
    Ok(ring)
}

/// Wraps a content key (packaging tool). `nonce` MUST be random per entry.
pub fn wrap_content_key(
    kek: &ContentKey,
    key_id: &str,
    key: &ContentKey,
    nonce: [u8; 12],
) -> Result<LicenseWrappedKey> {
    let ct = aes_gcm_encrypt(kek, &nonce, key.as_bytes(), key_id.as_bytes())?;
    let b64 = base64::engine::general_purpose::STANDARD;
    Ok(LicenseWrappedKey {
        key_id: key_id.to_owned(),
        nonce: b64.encode(nonce),
        wrapped: b64.encode(ct),
    })
}

/// Like [`wrap_content_key`], with a random nonce from the operating system.
pub fn wrap_content_key_random(
    kek: &ContentKey,
    key_id: &str,
    key: &ContentKey,
) -> Result<LicenseWrappedKey> {
    use rand_core::RngCore as _;
    let mut nonce = [0u8; 12];
    rand_core::OsRng.fill_bytes(&mut nonce);
    wrap_content_key(kek, key_id, key, nonce)
}
