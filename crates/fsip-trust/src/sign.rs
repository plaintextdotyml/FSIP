//! Signing for the packaging tool and server.

use fsip_protocol::{Envelope, PayloadKind, ServerId};
use serde::Serialize;

use crate::dsse::sign_envelope;
use crate::error::Result;
use crate::keys::KeyPair;

/// A signed file: envelope, payload bytes and file bytes.
#[derive(Debug, Clone)]
pub struct SignedFile {
    /// Envelope.
    pub envelope: Envelope,
    /// Exact payload bytes (for the server ID of `root/1.json`).
    pub payload: Vec<u8>,
    /// Bytes of the file as served (basis for `{hash}`).
    pub file: Vec<u8>,
}

impl SignedFile {
    /// Hash of the file bytes (name of content-addressed files, snapshot entries).
    pub fn file_hash(&self) -> fsip_protocol::Sha256Hash {
        fsip_protocol::Sha256Hash::of(&self.file)
    }
}

/// Serializes `value` compactly as JSON and signs it as a file of kind `kind`.
pub fn sign_json<T: Serialize>(
    kind: PayloadKind,
    value: &T,
    signers: &[&KeyPair],
) -> Result<SignedFile> {
    let payload = serde_json::to_vec(value).map_err(fsip_protocol::ProtocolError::from)?;
    sign_bytes(kind, payload, signers)
}

/// Signs existing payload bytes unchanged.
pub fn sign_bytes(kind: PayloadKind, payload: Vec<u8>, signers: &[&KeyPair]) -> Result<SignedFile> {
    let envelope = sign_envelope(kind.media_type(), &payload, signers);
    let file = envelope.to_vec()?;
    Ok(SignedFile {
        envelope,
        payload,
        file,
    })
}

/// Server ID from a signed `root/1.json`.
pub fn server_id_of_root1(root1: &SignedFile) -> ServerId {
    ServerId::from_root1_payload(&root1.payload)
}
