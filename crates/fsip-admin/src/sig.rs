//! Signed requests (spec §14 "Admin keys and authentication").
//!
//! ```text
//! Authorization: FSIP-Admin keyid="<hex>", ts="<unix>", nonce="<b64url>", sig="<b64url>"
//! ```
//!
//! The signed line is [`signing_input`]: module ID, the server's `instance`,
//! method, path with query, time, nonce and SHA-256 of the body. The server checks time
//! and nonce (replay) with its shared state store.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use fsip_protocol::KeyId;
use fsip_trust::KeyPair;
use sha2::{Digest, Sha256};

use crate::AdminError;

/// Scheme in the `Authorization` header.
pub const SCHEME: &str = "FSIP-Admin";
/// First line of the signing input.
pub const CONTEXT: &str = "fsip-admin-v1";
/// Maximum deviation of `ts` from the server clock in seconds.
pub const MAX_SKEW_SECS: i64 = 60;
/// How long a nonce is remembered (seconds).
pub const NONCE_TTL_SECS: i64 = 120;

/// Components of an `Authorization` header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedHeader {
    /// Key ID (hex).
    pub key_id: String,
    /// Unix seconds.
    pub ts: i64,
    /// Nonce (base64url, 16–64 characters).
    pub nonce: String,
    /// Signature (64 bytes).
    pub sig: [u8; 64],
}

/// SHA-256 of the body as hex.
pub fn body_hash(body: &[u8]) -> String {
    hex::encode(Sha256::digest(body))
}

/// The signed bytes.
pub fn signing_input(
    instance: &str,
    method: &str,
    path_and_query: &str,
    ts: i64,
    nonce: &str,
    body_sha256_hex: &str,
) -> Vec<u8> {
    format!(
        "{CONTEXT}\n{instance}\n{}\n{path_and_query}\n{ts}\n{nonce}\n{body_sha256_hex}",
        method.to_ascii_uppercase()
    )
    .into_bytes()
}

/// New random nonce (16 bytes, base64url).
pub fn new_nonce() -> String {
    let mut b = [0u8; 16];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    URL_SAFE_NO_PAD.encode(b)
}

/// Signs a request and returns the value for `Authorization`.
pub fn sign_request(
    key: &KeyPair,
    instance: &str,
    method: &str,
    path_and_query: &str,
    body: &[u8],
    ts: i64,
) -> String {
    let nonce = new_nonce();
    let input = signing_input(
        instance,
        method,
        path_and_query,
        ts,
        &nonce,
        &body_hash(body),
    );
    let sig = key.sign_raw(&input);
    format!(
        "{SCHEME} keyid=\"{}\", ts=\"{ts}\", nonce=\"{nonce}\", sig=\"{}\"",
        key.key_id(),
        URL_SAFE_NO_PAD.encode(sig)
    )
}

fn valid_nonce(n: &str) -> bool {
    (16..=64).contains(&n.len())
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Parses an `Authorization` header.
pub fn parse_header(value: &str) -> Result<SignedHeader, AdminError> {
    let bad = |m: &str| AdminError::Header(m.to_owned());
    let rest = value
        .strip_prefix(SCHEME)
        .and_then(|r| r.strip_prefix(' '))
        .ok_or_else(|| bad("Schema"))?;
    let (mut key_id, mut ts, mut nonce, mut sig) = (None, None, None, None);
    for part in rest.split(',') {
        let (k, v) = part
            .trim()
            .split_once('=')
            .ok_or_else(|| bad("Parameter"))?;
        let v = v
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .ok_or_else(|| bad("quotes"))?;
        let slot = match k {
            "keyid" => &mut key_id,
            "ts" => &mut ts,
            "nonce" => &mut nonce,
            "sig" => &mut sig,
            _ => return Err(bad("unknown parameter")),
        };
        if slot.replace(v.to_owned()).is_some() {
            return Err(bad("doppelter Parameter"));
        }
    }
    let key_id = key_id.ok_or_else(|| bad("keyid missing"))?;
    if key_id.len() != 64
        || !key_id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(bad("keyid"));
    }
    let ts = ts
        .ok_or_else(|| bad("ts missing"))?
        .parse::<i64>()
        .map_err(|_| bad("ts"))?;
    let nonce = nonce.ok_or_else(|| bad("nonce missing"))?;
    if !valid_nonce(&nonce) {
        return Err(bad("nonce"));
    }
    let raw = URL_SAFE_NO_PAD
        .decode(sig.ok_or_else(|| bad("sig missing"))?)
        .map_err(|_| bad("sig"))?;
    let sig: [u8; 64] = raw.try_into().map_err(|_| bad("sig length"))?;
    Ok(SignedHeader {
        key_id,
        ts,
        nonce,
        sig,
    })
}

/// Reads a public key from Base64 (32 bytes); returns the key and its ID.
pub fn parse_public(b64: &str) -> Result<(VerifyingKey, KeyId), AdminError> {
    let raw = STANDARD
        .decode(b64.trim())
        .map_err(|_| AdminError::Key("not Base64".into()))?;
    let bytes: [u8; 32] = raw
        .try_into()
        .map_err(|_| AdminError::Key("not 32 bytes".into()))?;
    let vk = VerifyingKey::from_bytes(&bytes).map_err(|e| AdminError::Key(e.to_string()))?;
    Ok((vk, KeyId::from_public_key(&bytes)))
}

/// Public key as Base64.
pub fn public_b64(key: &KeyPair) -> String {
    STANDARD.encode(key.public_key().to_bytes())
}

/// Verifies the signature (the caller checks time and nonce).
pub fn verify(
    public: &VerifyingKey,
    h: &SignedHeader,
    instance: &str,
    method: &str,
    path_and_query: &str,
    body: &[u8],
) -> Result<(), AdminError> {
    let input = signing_input(
        instance,
        method,
        path_and_query,
        h.ts,
        &h.nonce,
        &body_hash(body),
    );
    public
        .verify(&input, &Signature::from_bytes(&h.sig))
        .map_err(|_| AdminError::BadSignature)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_and_verify() {
        let k = KeyPair::generate();
        let (vk, id) = parse_public(&public_b64(&k)).unwrap();
        assert_eq!(id, k.key_id());
        let hdr = sign_request(&k, "inst", "post", "/blobs/missing?x=1", b"{}", 1000);
        let h = parse_header(&hdr).unwrap();
        assert_eq!(h.key_id, k.key_id().to_string());
        assert_eq!(h.ts, 1000);
        verify(&vk, &h, "inst", "POST", "/blobs/missing?x=1", b"{}").unwrap();
        // Any change breaks the signature.
        assert!(verify(&vk, &h, "other", "POST", "/blobs/missing?x=1", b"{}").is_err());
        assert!(verify(&vk, &h, "inst", "PUT", "/blobs/missing?x=1", b"{}").is_err());
        assert!(verify(&vk, &h, "inst", "POST", "/blobs/missing", b"{}").is_err());
        assert!(verify(&vk, &h, "inst", "POST", "/blobs/missing?x=1", b"{ }").is_err());
        let mut later = h.clone();
        later.ts += 1;
        assert!(verify(&vk, &later, "inst", "POST", "/blobs/missing?x=1", b"{}").is_err());
        // Foreign key.
        let (other, _) = parse_public(&public_b64(&KeyPair::generate())).unwrap();
        assert!(verify(&other, &h, "inst", "POST", "/blobs/missing?x=1", b"{}").is_err());
    }

    #[test]
    fn head_is_parsed_strictly() {
        let k = KeyPair::generate();
        let good = sign_request(&k, "i", "GET", "/info", b"", 5);
        assert!(parse_header(&good).is_ok());
        assert!(parse_header(&good.replace("FSIP-Admin", "Bearer")).is_err());
        assert!(parse_header(&format!("{good}, ts=\"6\"")).is_err());
        assert!(parse_header(&good.replace("keyid=\"", "keyid=\"X")).is_err());
        assert!(parse_header("FSIP-Admin keyid=\"00\"").is_err());
        let short = format!(
            "FSIP-Admin keyid=\"{}\", ts=\"1\", nonce=\"short\", sig=\"AA\"",
            "a".repeat(64)
        );
        assert!(parse_header(&short).is_err());
    }
}
