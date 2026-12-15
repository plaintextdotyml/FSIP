//! Hash types (spec §1): `sha256:` plus 64 lowercase hex characters.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};

/// Prefix of all hashes in JSON.
pub const HASH_PREFIX: &str = "sha256:";

/// Error while reading a hash or key ID.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HashParseError {
    /// Prefix `sha256:` missing.
    #[error("hash must start with 'sha256:'")]
    MissingPrefix,
    /// Not exactly 64 lowercase hex characters.
    #[error("expected 64 lowercase hex characters")]
    InvalidHex,
}

fn parse_hex32(s: &str) -> Result<[u8; 32], HashParseError> {
    if s.len() != 64
        || !s
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(HashParseError::InvalidHex);
    }
    let mut out = [0u8; 32];
    hex::decode_to_slice(s, &mut out).map_err(|_| HashParseError::InvalidHex)?;
    Ok(out)
}

/// SHA-256 hash. JSON form `sha256:<hex>`, in paths only `<hex>` ([`Sha256Hash::to_hex`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Sha256Hash([u8; 32]);

impl Sha256Hash {
    /// Hash from raw 32 bytes.
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Computes the SHA-256 of the bytes.
    pub fn of(data: &[u8]) -> Self {
        Self(Sha256::digest(data).into())
    }

    /// Raw 32 bytes.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Only the 64 hex characters (path notation, spec §1).
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    /// Reads the plain hex notation without prefix.
    pub fn from_hex(s: &str) -> Result<Self, HashParseError> {
        parse_hex32(s).map(Self)
    }

    /// Compares in constant time with the hash of the bytes.
    pub fn matches(&self, data: &[u8]) -> bool {
        let other = Self::of(data);
        self.0
            .iter()
            .zip(other.0.iter())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
    }
}

impl fmt::Display for Sha256Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{HASH_PREFIX}{}", self.to_hex())
    }
}

impl fmt::Debug for Sha256Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl FromStr for Sha256Hash {
    type Err = HashParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let hex = s
            .strip_prefix(HASH_PREFIX)
            .ok_or(HashParseError::MissingPrefix)?;
        Self::from_hex(hex)
    }
}

impl Serialize for Sha256Hash {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Sha256Hash {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// Key ID (spec §1): SHA-256 of the raw 32 bytes of the public key as
/// plain hex (64 lowercase characters, no prefix).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyId([u8; 32]);

impl KeyId {
    /// Computes the key ID of a raw public key.
    pub fn from_public_key(public: &[u8; 32]) -> Self {
        Self(Sha256::digest(public).into())
    }

    /// Raw 32 bytes.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Hex notation.
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }
}

impl fmt::Display for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KeyId({})", self.to_hex())
    }
}

impl FromStr for KeyId {
    type Err = HashParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_hex32(s).map(Self)
    }
}

impl Serialize for KeyId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for KeyId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// Server ID (spec §4): SHA-256 of the content (payload) of `root/1.json`. Never changes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ServerId(pub Sha256Hash);

impl ServerId {
    /// Computes the server ID from the payload bytes of `root/1.json`.
    pub fn from_root1_payload(payload: &[u8]) -> Self {
        Self(Sha256Hash::of(payload))
    }

    /// The underlying hash.
    pub const fn hash(&self) -> &Sha256Hash {
        &self.0
    }

    /// Raw 32 bytes (e.g. `salt` for `license_wrapped_keys`, spec §8).
    pub const fn as_bytes(&self) -> &[u8; 32] {
        self.0.as_bytes()
    }
}

impl fmt::Display for ServerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl fmt::Debug for ServerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ServerId({})", self.0)
    }
}

impl FromStr for ServerId {
    type Err = HashParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.parse().map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_roundtrip_and_validation() {
        let h = Sha256Hash::of(b"abc");
        let s = h.to_string();
        assert_eq!(
            s,
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(s.parse::<Sha256Hash>().unwrap(), h);
        assert!(h.matches(b"abc"));
        assert!(!h.matches(b"abd"));
        assert_eq!(
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
                .parse::<Sha256Hash>(),
            Err(HashParseError::MissingPrefix)
        );
        let upper = "sha256:BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        assert_eq!(upper.parse::<Sha256Hash>(), Err(HashParseError::InvalidHex));
        assert!("sha256:abc".parse::<Sha256Hash>().is_err());
    }

    #[test]
    fn key_id_is_plain_hex() {
        let id = KeyId::from_public_key(&[7u8; 32]);
        assert_eq!(id.to_string().len(), 64);
        assert_eq!(id.to_string().parse::<KeyId>().unwrap(), id);
        assert!(format!("sha256:{id}").parse::<KeyId>().is_err());
    }
}
