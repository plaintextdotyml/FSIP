//! Verifying, decoding and creating chunks (spec §7).
//!
//! Verification order: `hash` of the transferred bytes **before** any
//! processing → AES-256-GCM decryption if needed (nonce = first 12 bytes of
//! `plain_hash`, AAD = `fsip chunk v1|<item>|<key_id>`, spec §13) → zstd decompression
//! with a size limit → check `plain_hash` and size.

use std::io::Read;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use fsip_protocol::limits::MAX_CHUNK_PLAIN_BYTES;
use fsip_protocol::{Chunk, ChunkEncoding, ItemId, Sha256Hash};

use crate::error::{DeliveryError, Result, check_hash};
use crate::keys::{ContentKey, ContentKeyring};

/// Nonce for chunks: first 12 bytes of `plain_hash` (spec §7).
pub fn chunk_nonce(plain_hash: &Sha256Hash) -> [u8; 12] {
    let mut n = [0u8; 12];
    n.copy_from_slice(&plain_hash.as_bytes()[..12]);
    n
}

/// Prefix of the associated data (AAD) of encrypted chunks (spec §13).
pub const CHUNK_AAD_PREFIX: &str = "fsip chunk v1|";

/// Associated data (AAD) of an encrypted chunk (spec §13):
/// UTF-8 of `fsip chunk v1|<item>|<key_id>`. Binds the ciphertext to the item and
/// key epoch so it cannot be used under a different item.
pub fn chunk_aad(item: &ItemId, key_id: &str) -> Vec<u8> {
    format!("{CHUNK_AAD_PREFIX}{item}|{key_id}").into_bytes()
}

/// Maximum transferred size the client accepts for a chunk.
///
/// `stored_size` if given, otherwise the unpacked size plus headroom for the
/// zstd frame and GCM tag (assumption: 1 KiB + 1 %).
pub fn max_stored_size(chunk: &Chunk) -> usize {
    let fallback = chunk
        .size
        .saturating_add(chunk.size / 100)
        .saturating_add(1024);
    usize::try_from(chunk.stored_size.unwrap_or(fallback)).unwrap_or(usize::MAX)
}

/// Verifies and decodes a chunk of item `item`. Returns the unpacked bytes.
///
/// `item` goes into the AAD for `zstd+aes256gcm` (spec §13); it is not used for
/// unencrypted chunks.
pub fn decode_chunk(
    chunk: &Chunk,
    stored: &[u8],
    keys: &ContentKeyring,
    item: &ItemId,
) -> Result<Vec<u8>> {
    if chunk.size > MAX_CHUNK_PLAIN_BYTES {
        return Err(DeliveryError::Size {
            what: "chunk",
            detail: format!("{} > {MAX_CHUNK_PLAIN_BYTES}", chunk.size),
        });
    }
    // 1. Hash of the transferred bytes before any processing.
    check_hash("chunk", stored, &chunk.hash)?;
    let limit = chunk.size;
    // 2./3. Decrypt and decompress.
    let plain = match &chunk.encoding {
        ChunkEncoding::Identity => stored.to_vec(),
        ChunkEncoding::Zstd => zstd_decompress_limited(stored, limit)?,
        ChunkEncoding::ZstdAes256Gcm => {
            let key_id = chunk
                .key_id
                .as_deref()
                .ok_or_else(|| DeliveryError::MissingKey("(key_id missing)".into()))?;
            let key = keys
                .get(key_id)
                .ok_or_else(|| DeliveryError::MissingKey(key_id.into()))?;
            let compressed = aes_gcm_decrypt(
                key,
                &chunk_nonce(&chunk.plain_hash),
                stored,
                &chunk_aad(item, key_id),
            )?;
            zstd_decompress_limited(&compressed, limit)?
        }
        other => return Err(DeliveryError::Unsupported(format!("encoding {other}"))),
    };
    // 4. Size and plain_hash.
    if plain.len() as u64 != chunk.size {
        return Err(DeliveryError::Size {
            what: "chunk",
            detail: format!("unpacked {} instead of {}", plain.len(), chunk.size),
        });
    }
    check_hash("chunk (plain_hash)", &plain, &chunk.plain_hash)?;
    Ok(plain)
}

/// Decompresses zstd and aborts as soon as more than `limit` bytes result (spec §7).
pub fn zstd_decompress_limited(data: &[u8], limit: u64) -> Result<Vec<u8>> {
    let decoder = zstd::stream::read::Decoder::new(data)
        .map_err(|e| DeliveryError::Decompress(e.to_string()))?;
    let mut out = Vec::new();
    decoder
        .take(limit.saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| DeliveryError::Decompress(e.to_string()))?;
    if out.len() as u64 > limit {
        return Err(DeliveryError::Size {
            what: "chunk",
            detail: format!("unpacks to more than {limit} bytes"),
        });
    }
    Ok(out)
}

/// AES-256-GCM decryption (ciphertext incl. 16-byte tag).
pub fn aes_gcm_decrypt(
    key: &ContentKey,
    nonce: &[u8; 12],
    data: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>> {
    let cipher = Aes256Gcm::new_from_slice(key.as_bytes()).map_err(|_| DeliveryError::Decrypt)?;
    cipher
        .decrypt(&Nonce::from(*nonce), Payload { msg: data, aad })
        .map_err(|_| DeliveryError::Decrypt)
}

/// AES-256-GCM encryption (result incl. 16-byte tag).
pub fn aes_gcm_encrypt(
    key: &ContentKey,
    nonce: &[u8; 12],
    data: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>> {
    let cipher = Aes256Gcm::new_from_slice(key.as_bytes()).map_err(|_| DeliveryError::Decrypt)?;
    cipher
        .encrypt(&Nonce::from(*nonce), Payload { msg: data, aad })
        .map_err(|_| DeliveryError::Decrypt)
}

/// Key for encryption when creating chunks.
#[derive(Debug, Clone, Copy)]
pub struct EncryptWith<'a> {
    /// Item the chunk belongs to (AAD, spec §13).
    pub item: &'a ItemId,
    /// `key_id` in the manifest.
    pub key_id: &'a str,
    /// Key.
    pub key: &'a ContentKey,
}

/// Creates a chunk (packaging tool): compress first, then encrypt (spec §7).
///
/// Returns the description for the manifest and the bytes to store.
/// `encrypt` is only needed for `zstd+aes256gcm`.
pub fn encode_chunk(
    plain: &[u8],
    encoding: ChunkEncoding,
    encrypt: Option<EncryptWith<'_>>,
    zstd_level: i32,
) -> Result<(Chunk, Vec<u8>)> {
    if plain.len() as u64 > MAX_CHUNK_PLAIN_BYTES {
        return Err(DeliveryError::Size {
            what: "chunk",
            detail: "larger than 16 MiB".into(),
        });
    }
    let plain_hash = Sha256Hash::of(plain);
    let compress = |d: &[u8]| {
        zstd::bulk::compress(d, zstd_level).map_err(|e| DeliveryError::Decompress(e.to_string()))
    };
    let (stored, key_id) = match &encoding {
        ChunkEncoding::Identity => (plain.to_vec(), None),
        ChunkEncoding::Zstd => (compress(plain)?, None),
        ChunkEncoding::ZstdAes256Gcm => {
            let e =
                encrypt.ok_or_else(|| DeliveryError::MissingKey("key for encryption".into()))?;
            let c = compress(plain)?;
            (
                aes_gcm_encrypt(
                    e.key,
                    &chunk_nonce(&plain_hash),
                    &c,
                    &chunk_aad(e.item, e.key_id),
                )?,
                Some(e.key_id.to_owned()),
            )
        }
        other => return Err(DeliveryError::Unsupported(format!("encoding {other}"))),
    };
    let chunk = Chunk {
        hash: Sha256Hash::of(&stored),
        plain_hash,
        size: plain.len() as u64,
        stored_size: Some(stored.len() as u64),
        encoding,
        key_id,
    };
    Ok((chunk, stored))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring() -> (ContentKeyring, ContentKey) {
        let k = ContentKey::from_bytes([7; 32]);
        let mut r = ContentKeyring::new();
        r.insert("k1", k.clone());
        (r, k)
    }

    fn item() -> ItemId {
        ItemId::new("de.firma.tool")
    }

    #[test]
    fn roundtrip_all_encodings() {
        let (r, k) = ring();
        let it = item();
        let data = b"Hallo FSIP ".repeat(1000);
        for enc in [
            ChunkEncoding::Identity,
            ChunkEncoding::Zstd,
            ChunkEncoding::ZstdAes256Gcm,
        ] {
            let (c, stored) = encode_chunk(
                &data,
                enc.clone(),
                Some(EncryptWith {
                    item: &it,
                    key_id: "k1",
                    key: &k,
                }),
                3,
            )
            .unwrap();
            assert_eq!(
                decode_chunk(&c, &stored, &r, &item()).unwrap(),
                data,
                "{enc}"
            );
        }
    }

    #[test]
    fn hash_checked_before_decoding() {
        let (r, k) = ring();
        let it = item();
        let (c, mut stored) = encode_chunk(
            b"abc",
            ChunkEncoding::ZstdAes256Gcm,
            Some(EncryptWith {
                item: &it,
                key_id: "k1",
                key: &k,
            }),
            3,
        )
        .unwrap();
        stored[0] ^= 1;
        assert!(matches!(
            decode_chunk(&c, &stored, &r, &item()),
            Err(DeliveryError::HashMismatch { .. })
        ));
    }

    #[test]
    fn wrong_key_and_missing_key() {
        let (_, k) = ring();
        let it = item();
        let (c, stored) = encode_chunk(
            b"abc",
            ChunkEncoding::ZstdAes256Gcm,
            Some(EncryptWith {
                item: &it,
                key_id: "k1",
                key: &k,
            }),
            3,
        )
        .unwrap();
        let mut other = ContentKeyring::new();
        other.insert("k1", ContentKey::from_bytes([8; 32]));
        assert!(matches!(
            decode_chunk(&c, &stored, &other, &item()),
            Err(DeliveryError::Decrypt)
        ));
        assert!(matches!(
            decode_chunk(&c, &stored, &ContentKeyring::new(), &item()),
            Err(DeliveryError::MissingKey(_))
        ));
    }

    #[test]
    fn zip_bomb_is_stopped() {
        let r = ContentKeyring::new();
        let big = vec![0u8; 1024 * 1024];
        let (mut c, stored) = encode_chunk(&big, ChunkEncoding::Zstd, None, 3).unwrap();
        // Manifest lies about the size: decompression must stop at `size`.
        c.size = 1000;
        assert!(matches!(
            decode_chunk(&c, &stored, &r, &item()),
            Err(DeliveryError::Size { .. })
        ));
        c.size = MAX_CHUNK_PLAIN_BYTES + 1;
        assert!(matches!(
            decode_chunk(&c, &stored, &r, &item()),
            Err(DeliveryError::Size { .. })
        ));
    }

    #[test]
    fn plain_hash_checked() {
        let r = ContentKeyring::new();
        let (mut c, stored) = encode_chunk(b"abc", ChunkEncoding::Zstd, None, 3).unwrap();
        c.plain_hash = Sha256Hash::of(b"abd");
        assert!(matches!(
            decode_chunk(&c, &stored, &r, &item()),
            Err(DeliveryError::HashMismatch { .. })
        ));
        let mut u = c.clone();
        u.encoding = ChunkEncoding::Unknown("brotli".into());
        assert!(matches!(
            decode_chunk(&u, &stored, &r, &item()),
            Err(DeliveryError::Unsupported(_))
        ));
    }

    #[test]
    fn aad_binds_item_and_key_id() {
        let (r, k) = ring();
        let it = item();
        let (c, stored) = encode_chunk(
            b"geheim",
            ChunkEncoding::ZstdAes256Gcm,
            Some(EncryptWith {
                item: &it,
                key_id: "k1",
                key: &k,
            }),
            3,
        )
        .unwrap();
        // Different item: GCM tag does not match (spec §13).
        assert!(matches!(
            decode_chunk(&c, &stored, &r, &ItemId::new("de.firma.andere")),
            Err(DeliveryError::Decrypt)
        ));
        // Same key under a different key_id: also rejected.
        let mut c2 = c.clone();
        c2.key_id = Some("k2".into());
        let mut r2 = ContentKeyring::new();
        r2.insert("k2", k.clone());
        assert!(matches!(
            decode_chunk(&c2, &stored, &r2, &it),
            Err(DeliveryError::Decrypt)
        ));
        assert_eq!(chunk_aad(&it, "k1"), b"fsip chunk v1|de.firma.tool|k1");
    }

    /// Test vector (spec §13): key 0x07×32, item `de.firma.tool`, key_id `k1`,
    /// plaintext `Hallo FSIP`, zstd level 3. Deterministic because the nonce comes from
    /// `plain_hash`.
    #[test]
    fn encrypted_chunk_test_vector() {
        let (r, k) = ring();
        let it = item();
        let (c, stored) = encode_chunk(
            b"Hallo FSIP",
            ChunkEncoding::ZstdAes256Gcm,
            Some(EncryptWith {
                item: &it,
                key_id: "k1",
                key: &k,
            }),
            3,
        )
        .unwrap();
        assert_eq!(c.hash.to_string(), CHUNK_VECTOR_HASH);
        assert_eq!(decode_chunk(&c, &stored, &r, &it).unwrap(), b"Hallo FSIP");
    }

    const CHUNK_VECTOR_HASH: &str =
        "sha256:e16db096f977d775f7f465db83ecc531e19086335786570632888782d9d723ab";
}
