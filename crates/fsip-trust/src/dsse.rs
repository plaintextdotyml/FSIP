//! DSSE: pre-authentication encoding, verifying and signing envelopes (spec §1).

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use ed25519_dalek::Signature;
use fsip_protocol::envelope::decode_base64_lenient;
use fsip_protocol::{Envelope, EnvelopeSignature, KeyId};

use crate::error::{Result, TrustError};
use crate::keys::{KeyPair, PublicKey};

/// PAE per DSSE v1: `"DSSEv1" SP LEN(type) SP type SP LEN(body) SP body`.
pub fn pae(payload_type: &str, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + payload_type.len() + 32);
    out.extend_from_slice(b"DSSEv1 ");
    out.extend_from_slice(payload_type.len().to_string().as_bytes());
    out.push(b' ');
    out.extend_from_slice(payload_type.as_bytes());
    out.push(b' ');
    out.extend_from_slice(payload.len().to_string().as_bytes());
    out.push(b' ');
    out.extend_from_slice(payload);
    out
}

/// Checks the `payloadType` exactly (spec §1: no passing off one file kind as another).
pub fn check_payload_type(env: &Envelope, expected: &str) -> Result<()> {
    if env.payload_type != expected {
        return Err(TrustError::PayloadType {
            expected: expected.to_owned(),
            found: env.payload_type.clone(),
        });
    }
    Ok(())
}

/// Set of trusted keys with a threshold (one role or delegation).
#[derive(Debug, Clone)]
pub struct KeySet {
    name: String,
    keys: BTreeMap<KeyId, PublicKey>,
    threshold: u32,
}

impl KeySet {
    /// New set. `threshold` must be between 1 and the number of keys.
    pub fn new(
        name: impl Into<String>,
        keys: impl IntoIterator<Item = PublicKey>,
        threshold: u32,
    ) -> Result<Self> {
        let name = name.into();
        let keys: BTreeMap<KeyId, PublicKey> = keys.into_iter().map(|k| (k.id(), k)).collect();
        if threshold < 1 || threshold as usize > keys.len() {
            return Err(TrustError::InvalidKey(format!(
                "{name}: invalid threshold {threshold}"
            )));
        }
        Ok(Self {
            name,
            keys,
            threshold,
        })
    }

    /// Name (role or delegation).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Threshold.
    pub fn threshold(&self) -> u32 {
        self.threshold
    }

    /// Key IDs.
    pub fn key_ids(&self) -> impl Iterator<Item = &KeyId> {
        self.keys.keys()
    }

    /// Counts distinct keys of this set with a valid signature over `msg`.
    /// Several signatures by the same key count once; foreign ones are ignored.
    pub fn count_valid(&self, msg: &[u8], sigs: &[EnvelopeSignature]) -> usize {
        let mut valid: BTreeSet<KeyId> = BTreeSet::new();
        for s in sigs {
            let Ok(id) = s.keyid.parse::<KeyId>() else {
                continue;
            };
            let Some(key) = self.keys.get(&id) else {
                continue;
            };
            let Ok(raw) = decode_base64_lenient(&s.sig) else {
                continue;
            };
            let Ok(raw) = <[u8; 64]>::try_from(raw.as_slice()) else {
                continue;
            };
            let sig = Signature::from_bytes(&raw);
            if key.verifying_key().verify_strict(msg, &sig).is_ok() {
                valid.insert(id);
            }
        }
        valid.len()
    }

    /// Checks the threshold over an envelope's PAE and returns the payload bytes.
    /// Does **not** check the `payloadType` (see [`verify_envelope`]).
    pub fn verify_threshold(&self, env: &Envelope) -> Result<Vec<u8>> {
        let payload = env.payload_bytes()?;
        let msg = pae(&env.payload_type, &payload);
        let valid = self.count_valid(&msg, &env.signatures);
        if valid < self.threshold as usize {
            return Err(TrustError::Threshold {
                role: self.name.clone(),
                valid,
                required: self.threshold,
            });
        }
        Ok(payload)
    }
}

/// Checks `payloadType` and threshold; returns the payload bytes.
///
/// ```
/// use fsip_trust::{KeyPair, KeySet, sign_envelope, verify_envelope};
/// let k = KeyPair::generate();
/// let env = sign_envelope("application/vnd.fsip.item+json", b"{}", &[&k]);
/// let set = KeySet::new("targets", [k.public_key()], 1).unwrap();
/// assert_eq!(verify_envelope(&env, "application/vnd.fsip.item+json", &set).unwrap(), b"{}");
/// assert!(verify_envelope(&env, "application/vnd.fsip.root+json", &set).is_err());
/// ```
pub fn verify_envelope(env: &Envelope, expected_type: &str, keys: &KeySet) -> Result<Vec<u8>> {
    check_payload_type(env, expected_type)?;
    keys.verify_threshold(env)
}

/// Creates an envelope and signs it with all `signers`.
pub fn sign_envelope(payload_type: &str, payload: &[u8], signers: &[&KeyPair]) -> Envelope {
    let mut env = Envelope {
        payload_type: payload_type.to_owned(),
        payload: base64::engine::general_purpose::STANDARD.encode(payload),
        signatures: Vec::new(),
    };
    let msg = pae(payload_type, payload);
    for s in signers {
        push_signature(&mut env, s, &msg);
    }
    env
}

/// Adds another signature (e.g. a root threshold with several people offline).
pub fn add_signature(env: &mut Envelope, signer: &KeyPair) -> Result<()> {
    let payload = env.payload_bytes()?;
    let msg = pae(&env.payload_type, &payload);
    push_signature(env, signer, &msg);
    Ok(())
}

fn push_signature(env: &mut Envelope, signer: &KeyPair, msg: &[u8]) {
    let sig = signer.sign_raw(msg);
    env.signatures.push(EnvelopeSignature {
        keyid: signer.key_id().to_string(),
        sig: base64::engine::general_purpose::STANDARD.encode(sig),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pae_matches_dsse_spec_vector() {
        // Example from the DSSE specification (protocol.md).
        assert_eq!(
            pae("http://example.com/HelloWorld", b"hello world"),
            b"DSSEv1 29 http://example.com/HelloWorld 11 hello world".to_vec()
        );
    }

    #[test]
    fn duplicate_signatures_count_once() {
        let a = KeyPair::generate();
        let b = KeyPair::generate();
        let mut env = sign_envelope("t", b"x", &[&a, &a]);
        let set = KeySet::new("r", [a.public_key(), b.public_key()], 2).unwrap();
        assert!(matches!(
            set.verify_threshold(&env),
            Err(TrustError::Threshold { valid: 1, .. })
        ));
        add_signature(&mut env, &b).unwrap();
        assert!(set.verify_threshold(&env).is_ok());
    }

    #[test]
    fn tampered_payload_fails() {
        let a = KeyPair::generate();
        let mut env = sign_envelope("t", b"x", &[&a]);
        env.payload = base64::engine::general_purpose::STANDARD.encode(b"y");
        let set = KeySet::new("r", [a.public_key()], 1).unwrap();
        assert!(set.verify_threshold(&env).is_err());
    }
}
