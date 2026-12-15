//! Secret sealed with a passphrase (Argon2id + AES-256-GCM).

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use rand_core::RngCore as _;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{KeyfileError, Result};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// Argon2id parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    /// Memory in KiB.
    pub m_cost_kib: u32,
    /// Iterations.
    pub t_cost: u32,
    /// Parallelism.
    pub p_cost: u32,
}

impl Default for KdfParams {
    /// 64 MiB, 3 iterations.
    fn default() -> Self {
        Self {
            m_cost_kib: 64 * 1024,
            t_cost: 3,
            p_cost: 1,
        }
    }
}

impl KdfParams {
    /// Fast parameters, tests only.
    pub const TESTING: Self = Self {
        m_cost_kib: 64,
        t_cost: 1,
        p_cost: 1,
    };
}

/// Secret sealed with a passphrase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sealed {
    /// Always `argon2id`.
    pub kdf: String,
    /// Argon2-Parameter.
    pub params: KdfParams,
    /// Salt (Base64, 16 bytes).
    pub salt: String,
    /// Always `aes-256-gcm`.
    pub cipher: String,
    /// Nonce (Base64, 12 Bytes).
    pub nonce: String,
    /// Ciphertext with tag (Base64).
    pub ciphertext: String,
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    rand_core::OsRng.fill_bytes(&mut b);
    b
}

fn derive(passphrase: &str, salt: &[u8], p: KdfParams) -> Result<Zeroizing<[u8; 32]>> {
    if passphrase.is_empty() {
        return Err(KeyfileError::NoPassphrase("empty passphrase".into()));
    }
    let params = argon2::Params::new(p.m_cost_kib, p.t_cost, p.p_cost, Some(32))
        .map_err(|e| KeyfileError::Kdf(e.to_string()))?;
    let a = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; 32]);
    a.hash_password_into(passphrase.as_bytes(), salt, out.as_mut())
        .map_err(|e| KeyfileError::Kdf(e.to_string()))?;
    Ok(out)
}

fn cipher(key: &[u8; 32]) -> Result<Aes256Gcm> {
    Aes256Gcm::new_from_slice(key).map_err(|_| KeyfileError::Format("key length".into()))
}

fn b64(field: &str, s: &str) -> Result<Vec<u8>> {
    B64.decode(s)
        .map_err(|_| KeyfileError::Format(format!("{field}: not Base64")))
}

impl Sealed {
    /// Seals `secret` for the purpose `label`.
    pub fn seal(secret: &[u8], passphrase: &str, params: KdfParams, label: &str) -> Result<Self> {
        let salt: [u8; 16] = random();
        let nonce: [u8; 12] = random();
        let key = derive(passphrase, &salt, params)?;
        let ct = cipher(&key)?
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: secret,
                    aad: label.as_bytes(),
                },
            )
            .map_err(|_| KeyfileError::Encrypt)?;
        Ok(Self {
            kdf: "argon2id".into(),
            params,
            salt: B64.encode(salt),
            cipher: "aes-256-gcm".into(),
            nonce: B64.encode(nonce),
            ciphertext: B64.encode(ct),
        })
    }

    /// Opens the secret; wrong passphrase or wrong purpose → error.
    pub fn open(&self, passphrase: &str, label: &str) -> Result<Zeroizing<Vec<u8>>> {
        if self.kdf != "argon2id" || self.cipher != "aes-256-gcm" {
            return Err(KeyfileError::Format(format!(
                "unknown algorithm {}/{}",
                self.kdf, self.cipher
            )));
        }
        let salt = b64("salt", &self.salt)?;
        let nonce: [u8; 12] = b64("nonce", &self.nonce)?
            .try_into()
            .map_err(|_| KeyfileError::Format("nonce is not 12 bytes".into()))?;
        let key = derive(passphrase, &salt, self.params)?;
        let plain = cipher(&key)?
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &b64("ciphertext", &self.ciphertext)?,
                    aad: label.as_bytes(),
                },
            )
            .map_err(|_| KeyfileError::Decrypt(label.to_owned()))?;
        Ok(Zeroizing::new(plain))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn roundtrip_and_label_binding() {
        let s = Sealed::seal(b"secret", "pw", KdfParams::TESTING, "a").unwrap();
        assert_eq!(&**s.open("pw", "a").unwrap(), b"secret");
        assert!(matches!(s.open("pw", "b"), Err(KeyfileError::Decrypt(_))));
        assert!(s.open("wrong", "a").is_err());
        assert!(s.open("", "a").is_err());
    }
}
