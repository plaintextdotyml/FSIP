//! Cryptography of access areas (`spaces@1`, spec §6 "Access areas" items 2 and 11).
//!
//! Only proven building blocks from existing crates: AES-256-GCM (`aes-gcm`),
//! HKDF-SHA-256 (`hkdf`), HMAC-SHA-256 (`hmac`), Argon2id (`argon2`). No custom
//! primitives. The definitions:
//!
//! * **Sealed piece:** `"FSP1"` ‖ epoch (u32, BE) ‖ nonce (12) ‖ ciphertext+tag.
//!   Associated data `fsip space v1|<server-id hex>|<space-id>|<epoch>`. Nonce = the first
//!   12 bytes of HMAC-SHA-256(K_n, plaintext), K_n = HKDF-SHA-256(IKM = area key,
//!   empty salt, `info` = `fsip space v1|nonce`). Same plaintext ⇒ same piece
//!   (synthetic nonce: no nonce reuse risk, unchanged files keep
//!   their name). Cost: equality of two files of the same epoch is observable.
//! * **Link:** derivations from the link secret K (32 bytes) with HKDF-SHA-256, salt =
//!   raw 32 bytes of the server ID: `locator` (16 bytes, hex), key without passphrase
//!   (`fsip link v1|seal`) or from K ‖ P (`fsip link v1|seal+pass`), P = Argon2id
//!   (passphrase after NFKC). Associated data `fsip link v1|<server-id hex>|<locator>`.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use fsip_protocol::ServerId;
use fsip_protocol::spaces::{
    EpochKey, KDF_DEFAULT, LinkFile, LinkKdf, LinkPayload, PASSPHRASE_MIN_BITS,
    PASSPHRASE_MIN_CHARS, SEALED_HEADER_LEN, SEALED_MAGIC, SEALED_TAG_LEN,
};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use rand_core::RngCore;
use sha2::Sha256;
use unicode_normalization::UnicodeNormalization;
use zeroize::{Zeroize, Zeroizing};

use crate::error::{Result, TrustError};

/// Area key (32 bytes), overwritten on drop.
pub type SpaceKey = Zeroizing<[u8; 32]>;

fn invalid(m: &str) -> TrustError {
    TrustError::Protocol(fsip_protocol::ProtocolError::Invalid(m.to_owned()))
}

fn hkdf32(salt: Option<&[u8]>, ikm: &[u8], info: &str) -> Zeroizing<[u8; 32]> {
    let hk = Hkdf::<Sha256>::new(salt, ikm);
    let mut out = Zeroizing::new([0u8; 32]);
    // 32 bytes is far below the HKDF-SHA-256 limit (8160 bytes).
    if hk.expand(info.as_bytes(), out.as_mut()).is_err() {
        out.zeroize();
    }
    out
}

fn sid_hex(server_id: &ServerId) -> String {
    server_id
        .to_string()
        .trim_start_matches("sha256:")
        .to_owned()
}

fn sid_raw(server_id: &ServerId) -> [u8; 32] {
    let mut out = [0u8; 32];
    if let Ok(v) = hex::decode(sid_hex(server_id)) {
        if v.len() == 32 {
            out.copy_from_slice(&v);
        }
    }
    out
}

/// Associated data of a sealed piece.
pub fn space_aad(server_id: &ServerId, space: &str, epoch: u32) -> String {
    format!("fsip space v1|{}|{space}|{epoch}", sid_hex(server_id))
}

/// Synthetic nonce of a piece (spec §6.2).
pub fn space_nonce(key: &[u8; 32], plain: &[u8]) -> [u8; 12] {
    let kn = hkdf32(None, key, "fsip space v1|nonce");
    let mut mac = match <Hmac<Sha256> as Mac>::new_from_slice(kn.as_ref()) {
        Ok(m) => m,
        Err(_) => unreachable_mac(),
    };
    mac.update(plain);
    let tag = mac.finalize().into_bytes();
    let mut n = [0u8; 12];
    n.copy_from_slice(&tag[..12]);
    n
}

// HMAC accepts keys of any length; this branch is never reached.
#[allow(clippy::panic)]
fn unreachable_mac() -> Hmac<Sha256> {
    panic!("HMAC-SHA-256 rejects no key")
}

/// Seals one file of an area.
pub fn seal(
    key: &[u8; 32],
    server_id: &ServerId,
    space: &str,
    epoch: u32,
    plain: &[u8],
) -> Result<Vec<u8>> {
    let nonce = space_nonce(key, plain);
    let aad = space_aad(server_id, space, epoch);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| invalid("key length"))?;
    let ct = cipher
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: plain,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| invalid("sealing failed"))?;
    let mut out = Vec::with_capacity(SEALED_HEADER_LEN + ct.len());
    out.extend_from_slice(SEALED_MAGIC);
    out.extend_from_slice(&epoch.to_be_bytes());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Epoch from the header of a piece (without unsealing).
pub fn sealed_epoch(bytes: &[u8]) -> Result<u32> {
    if bytes.len() < SEALED_HEADER_LEN + SEALED_TAG_LEN || &bytes[..4] != SEALED_MAGIC {
        return Err(invalid("not a sealed piece"));
    }
    let mut e = [0u8; 4];
    e.copy_from_slice(&bytes[4..8]);
    Ok(u32::from_be_bytes(e))
}

/// Unseals a piece. `key_for` returns the key of an epoch. Additionally checks
/// that the nonce matches the synthetic nonce of the plaintext.
pub fn open(
    key_for: &dyn Fn(u32) -> Option<SpaceKey>,
    server_id: &ServerId,
    space: &str,
    bytes: &[u8],
) -> Result<Vec<u8>> {
    let epoch = sealed_epoch(bytes)?;
    let key = key_for(epoch).ok_or_else(|| invalid("no key for this epoch"))?;
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&bytes[8..20]);
    let aad = space_aad(server_id, space, epoch);
    let cipher = Aes256Gcm::new_from_slice(key.as_ref()).map_err(|_| invalid("key length"))?;
    let plain = cipher
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &bytes[SEALED_HEADER_LEN..],
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| invalid("piece cannot be unsealed"))?;
    if space_nonce(&key, &plain) != nonce {
        return Err(invalid("nonce does not match the content"));
    }
    Ok(plain)
}

/// New random area key.
pub fn new_key() -> SpaceKey {
    let mut k = Zeroizing::new([0u8; 32]);
    rand_core::OsRng.fill_bytes(k.as_mut());
    k
}

/// New link secret (256 bits).
pub fn new_link_secret() -> SpaceKey {
    new_key()
}

/// New area ID (`s-` + 128 random bits).
pub fn new_space_id() -> String {
    let mut b = [0u8; 16];
    rand_core::OsRng.fill_bytes(&mut b);
    format!("s-{}", hex::encode(b))
}

/// Link secret as `s1.<base64url>`.
pub fn link_secret_text(secret: &[u8; 32]) -> Zeroizing<String> {
    Zeroizing::new(format!(
        "s1.{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(secret)
    ))
}

/// Locator of a link file (hex of the first 16 bytes).
pub fn link_locator(secret: &[u8; 32], server_id: &ServerId) -> String {
    let salt = sid_raw(server_id);
    let k = hkdf32(Some(&salt), secret, "fsip link v1|locator");
    hex::encode(&k[..16])
}

fn link_aad(server_id: &ServerId, locator: &str) -> String {
    format!("fsip link v1|{}|{locator}", sid_hex(server_id))
}

/// Argon2id over the passphrase (NFKC, UTF-8). Checks the parameters first (no
/// computation for invalid values).
pub fn passphrase_key(passphrase: &str, kdf: &LinkKdf) -> Result<Zeroizing<[u8; 32]>> {
    kdf.validate()?;
    let salt = B64.decode(&kdf.salt).map_err(|_| invalid("kdf.salt"))?;
    if salt.len() != 16 {
        return Err(invalid("kdf.salt: 16 Bytes"));
    }
    let params = argon2::Params::new(kdf.m_kib, kdf.t, kdf.p, Some(32))
        .map_err(|_| invalid("kdf: Parameter"))?;
    let a = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let norm: Zeroizing<String> = Zeroizing::new(passphrase.nfkc().collect());
    let mut out = Zeroizing::new([0u8; 32]);
    a.hash_password_into(norm.as_bytes(), &salt, out.as_mut())
        .map_err(|_| invalid("Argon2id"))?;
    Ok(out)
}

fn link_key(
    secret: &[u8; 32],
    server_id: &ServerId,
    pass: Option<&[u8; 32]>,
) -> Zeroizing<[u8; 32]> {
    let salt = sid_raw(server_id);
    match pass {
        None => hkdf32(Some(&salt), secret, "fsip link v1|seal"),
        Some(p) => {
            let mut ikm = Zeroizing::new([0u8; 64]);
            ikm[..32].copy_from_slice(secret);
            ikm[32..].copy_from_slice(p);
            hkdf32(Some(&salt), ikm.as_ref(), "fsip link v1|seal+pass")
        }
    }
}

/// New Argon2id parameters with a random salt (values from [`KDF_DEFAULT`]).
pub fn new_kdf() -> LinkKdf {
    let mut salt = [0u8; 16];
    rand_core::OsRng.fill_bytes(&mut salt);
    LinkKdf {
        alg: "argon2id".into(),
        salt: B64.encode(salt),
        ..KDF_DEFAULT
    }
}

/// Seals a link file. With `passphrase`, `kdf` is required (e.g. [`new_kdf`]).
pub fn seal_link(
    secret: &[u8; 32],
    server_id: &ServerId,
    payload: &LinkPayload,
    passphrase: Option<(&str, LinkKdf)>,
    nonce: Option<[u8; 12]>,
) -> Result<(String, LinkFile)> {
    let locator = link_locator(secret, server_id);
    let (kdf, pass) = match passphrase {
        Some((p, kdf)) => {
            let pk = passphrase_key(p, &kdf)?;
            (Some(kdf), Some(pk))
        }
        None => (None, None),
    };
    let key = link_key(secret, server_id, pass.as_deref());
    let nonce = nonce.unwrap_or_else(|| {
        let mut n = [0u8; 12];
        rand_core::OsRng.fill_bytes(&mut n);
        n
    });
    let plain =
        Zeroizing::new(serde_json::to_vec(payload).map_err(fsip_protocol::ProtocolError::from)?);
    let cipher = Aes256Gcm::new_from_slice(key.as_ref()).map_err(|_| invalid("key length"))?;
    let aad = link_aad(server_id, &locator);
    let ct = cipher
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &plain,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| invalid("sealing failed"))?;
    Ok((
        locator,
        LinkFile {
            link: 1,
            kdf,
            nonce: B64.encode(nonce),
            sealed: B64.encode(ct),
        },
    ))
}

/// Like [`seal_link`], but with an already derived passphrase key (for resealing
/// after an epoch change without knowing the passphrase).
pub fn seal_link_with_key(
    secret: &[u8; 32],
    server_id: &ServerId,
    payload: &LinkPayload,
    kdf: LinkKdf,
    pass_key: &[u8; 32],
) -> Result<(String, LinkFile)> {
    kdf.validate()?;
    let locator = link_locator(secret, server_id);
    let key = link_key(secret, server_id, Some(pass_key));
    let mut nonce = [0u8; 12];
    rand_core::OsRng.fill_bytes(&mut nonce);
    let plain =
        Zeroizing::new(serde_json::to_vec(payload).map_err(fsip_protocol::ProtocolError::from)?);
    let cipher = Aes256Gcm::new_from_slice(key.as_ref()).map_err(|_| invalid("key length"))?;
    let aad = link_aad(server_id, &locator);
    let ct = cipher
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &plain,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| invalid("sealing failed"))?;
    Ok((
        locator,
        LinkFile {
            link: 1,
            kdf: Some(kdf),
            nonce: B64.encode(nonce),
            sealed: B64.encode(ct),
        },
    ))
}

/// Opens a link file. Every error after the parameter check just says "link or
/// passphrase invalid" (spec §6.11).
pub fn open_link(
    secret: &[u8; 32],
    server_id: &ServerId,
    file: &LinkFile,
    passphrase: Option<&str>,
) -> Result<LinkPayload> {
    if file.link != 1 {
        return Err(invalid("link: unknown version"));
    }
    let pass = match (&file.kdf, passphrase) {
        (Some(kdf), Some(p)) => Some(passphrase_key(p, kdf)?),
        (Some(kdf), None) => {
            kdf.validate()?;
            return Err(TrustError::PassphraseRequired);
        }
        (None, _) => None,
    };
    let locator = link_locator(secret, server_id);
    let key = link_key(secret, server_id, pass.as_deref());
    let nonce: [u8; 12] = B64
        .decode(&file.nonce)
        .ok()
        .and_then(|n| n.try_into().ok())
        .ok_or(TrustError::LinkInvalid)?;
    let ct = B64
        .decode(&file.sealed)
        .map_err(|_| TrustError::LinkInvalid)?;
    let cipher = Aes256Gcm::new_from_slice(key.as_ref()).map_err(|_| TrustError::LinkInvalid)?;
    let plain = Zeroizing::new(
        cipher
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &ct,
                    aad: link_aad(server_id, &locator).as_bytes(),
                },
            )
            .map_err(|_| TrustError::LinkInvalid)?,
    );
    let payload: LinkPayload =
        serde_json::from_slice(&plain).map_err(|_| TrustError::LinkInvalid)?;
    if !fsip_protocol::spaces::is_space_id(&payload.space) || payload.keys.is_empty() {
        return Err(TrustError::LinkInvalid);
    }
    Ok(payload)
}

/// Key from an epoch list.
pub fn key_of(keys: &[EpochKey], epoch: u32) -> Option<SpaceKey> {
    let k = keys.iter().find(|k| k.epoch == epoch)?;
    let raw = Zeroizing::new(B64.decode(&k.key).ok()?);
    let arr: [u8; 32] = raw.as_slice().try_into().ok()?;
    Some(Zeroizing::new(arr))
}

/// Key as Base64 for an epoch list.
pub fn epoch_key(epoch: u32, key: &[u8; 32]) -> EpochKey {
    EpochKey {
        epoch,
        key: B64.encode(key),
    }
}

/// Estimated entropy of a custom passphrase in bits (conservative): words from the
/// tools' word list count 8 bits; otherwise length (at most twice the number of
/// distinct characters) times log2 of the character classes.
pub fn passphrase_bits(pass: &str, wordlist: &[&str]) -> f64 {
    let words: Vec<&str> = pass.split_whitespace().collect();
    if words.len() >= 2
        && words
            .iter()
            .all(|w| wordlist.contains(&w.to_lowercase().as_str()))
    {
        let mut distinct = words.clone();
        distinct.sort_unstable();
        distinct.dedup();
        return distinct.len() as f64 * (wordlist.len().max(2) as f64).log2();
    }
    let chars: Vec<char> = pass.chars().collect();
    let mut pool = 0u32;
    if chars.iter().any(char::is_ascii_lowercase) {
        pool += 26;
    }
    if chars.iter().any(char::is_ascii_uppercase) {
        pool += 26;
    }
    if chars.iter().any(char::is_ascii_digit) {
        pool += 10;
    }
    if chars.iter().any(|c| c.is_ascii_punctuation() || *c == ' ') {
        pool += 33;
    }
    if chars.iter().any(|c| !c.is_ascii()) {
        pool += 100;
    }
    let mut distinct = chars.clone();
    distinct.sort_unstable();
    distinct.dedup();
    let effective = chars.len().min(distinct.len() * 2);
    effective as f64 * f64::from(pool.max(1)).log2()
}

/// Checks a custom passphrase for static links: minimum length and minimum entropy.
pub fn passphrase_strong_enough(pass: &str, wordlist: &[&str]) -> bool {
    pass.chars().count() >= PASSPHRASE_MIN_CHARS
        && passphrase_bits(pass, wordlist) >= PASSPHRASE_MIN_BITS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sid() -> ServerId {
        format!("sha256:{}", "ab".repeat(32)).parse().unwrap()
    }

    const SPACE: &str = "s-5b0e9c41d07a3b4e55a0c1d2e3f4a5b6";

    /// Fixed test vectors, computed independently with Python `cryptography`
    /// (`scripts/spaces-vectors.py` → `schemas/vectors/spaces-v1.json`).
    fn vectors() -> serde_json::Value {
        serde_json::from_str(include_str!("../../../schemas/vectors/spaces-v1.json")).unwrap()
    }

    fn hex32(v: &serde_json::Value) -> [u8; 32] {
        hex::decode(v.as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap()
    }

    #[test]
    fn test_vectors_sealing() {
        let v = vectors();
        let sid: ServerId = v["server_id"].as_str().unwrap().parse().unwrap();
        let space = v["space"].as_str().unwrap();
        let s = &v["sealed"];
        let key = hex32(&s["key"]);
        let plain = s["plaintext"].as_str().unwrap().as_bytes();
        let epoch = u32::try_from(s["epoch"].as_u64().unwrap()).unwrap();
        assert_eq!(space_aad(&sid, space, epoch), s["aad"].as_str().unwrap());
        assert_eq!(
            hex::encode(space_nonce(&key, plain)),
            s["nonce"].as_str().unwrap()
        );
        let sealed = seal(&key, &sid, space, epoch, plain).unwrap();
        assert_eq!(hex::encode(&sealed), s["sealed"].as_str().unwrap());
        let k = |e: u32| (e == epoch).then(|| Zeroizing::new(key));
        assert_eq!(open(&k, &sid, space, &sealed).unwrap(), plain);
    }

    #[test]
    fn test_vectors_link() {
        let v = vectors();
        let sid: ServerId = v["server_id"].as_str().unwrap().parse().unwrap();
        let l = &v["link"];
        let secret = hex32(&l["secret"]);
        assert_eq!(
            link_secret_text(&secret).as_str(),
            l["secret_text"].as_str().unwrap()
        );
        assert_eq!(link_locator(&secret, &sid), l["locator"].as_str().unwrap());
        assert_eq!(
            hex::encode(link_key(&secret, &sid, None).as_ref()),
            l["seal_key"].as_str().unwrap()
        );
        let payload: LinkPayload = serde_json::from_str(l["payload"].as_str().unwrap()).unwrap();
        assert_eq!(
            serde_json::to_string(&payload).unwrap(),
            l["payload"].as_str().unwrap()
        );
        let (loc, file) = seal_link(&secret, &sid, &payload, None, Some([7u8; 12])).unwrap();
        assert_eq!(loc, l["locator"].as_str().unwrap());
        assert_eq!(file.sealed, l["sealed_b64"].as_str().unwrap());
        assert_eq!(open_link(&secret, &sid, &file, None).unwrap(), payload);
    }

    #[test]
    fn test_vectors_link_passphrase() {
        let v = vectors();
        let sid: ServerId = v["server_id"].as_str().unwrap().parse().unwrap();
        let l = &v["link"];
        let p = &v["link_passphrase"];
        let secret = hex32(&l["secret"]);
        let kdf: LinkKdf = serde_json::from_value(p["kdf"].clone()).unwrap();
        let input = p["passphrase_input"].as_str().unwrap();
        let pk = passphrase_key(input, &kdf).unwrap();
        assert_eq!(hex::encode(pk.as_ref()), p["argon2id"].as_str().unwrap());
        assert_eq!(
            hex::encode(link_key(&secret, &sid, Some(&pk)).as_ref()),
            p["seal_key"].as_str().unwrap()
        );
        let payload: LinkPayload = serde_json::from_str(l["payload"].as_str().unwrap()).unwrap();
        let (_, file) =
            seal_link(&secret, &sid, &payload, Some((input, kdf)), Some([7u8; 12])).unwrap();
        assert_eq!(file.sealed, p["sealed_b64"].as_str().unwrap());
        assert_eq!(
            open_link(
                &secret,
                &sid,
                &file,
                Some(p["passphrase_nfkc"].as_str().unwrap())
            )
            .unwrap(),
            payload
        );
    }

    #[test]
    fn wrong_associated_data_is_rejected() {
        let key = [0x44u8; 32];
        let s = seal(&key, &sid(), SPACE, 3, b"x").unwrap();
        let k = |e: u32| (e == 3).then(|| Zeroizing::new(key));
        let other_sid: ServerId = format!("sha256:{}", "cd".repeat(32)).parse().unwrap();
        assert!(
            open(&k, &other_sid, SPACE, &s).is_err(),
            "different server ID"
        );
        assert!(
            open(&k, &sid(), "s-00000000000000000000000000000000", &s).is_err(),
            "different area"
        );
        let mut wrong_epoch = s.clone();
        wrong_epoch[7] = 4;
        let k4 = |e: u32| (e == 4).then(|| Zeroizing::new(key));
        assert!(
            open(&k4, &sid(), SPACE, &wrong_epoch).is_err(),
            "different epoch"
        );
        let mut flipped = s.clone();
        let last = flipped.len() - 1;
        flipped[last] ^= 1;
        assert!(open(&k, &sid(), SPACE, &flipped).is_err(), "Tag");
        assert!(open(&k, &sid(), SPACE, b"FSP1").is_err(), "too short");
    }

    #[test]
    fn same_file_same_chunk_new_epoch_different() {
        let a = [1u8; 32];
        let b = [2u8; 32];
        assert_eq!(
            seal(&a, &sid(), SPACE, 1, b"x").unwrap(),
            seal(&a, &sid(), SPACE, 1, b"x").unwrap()
        );
        assert_ne!(
            seal(&a, &sid(), SPACE, 1, b"x").unwrap(),
            seal(&b, &sid(), SPACE, 2, b"x").unwrap()
        );
    }

    #[test]
    fn link_with_passphrase() {
        let secret = [9u8; 32];
        let payload = LinkPayload {
            space: SPACE.into(),
            keys: vec![epoch_key(1, &[1; 32])],
            open: None,
            not_after: None,
        };
        // Lowest allowed cost so the test stays fast.
        let kdf = LinkKdf {
            alg: "argon2id".into(),
            salt: B64.encode([5u8; 16]),
            m_kib: fsip_protocol::spaces::KDF_M_KIB_MIN,
            t: 2,
            p: 1,
        };
        let (_, file) = seal_link(
            &secret,
            &sid(),
            &payload,
            Some(("correct horse battery", kdf)),
            None,
        )
        .unwrap();
        assert!(matches!(
            open_link(&secret, &sid(), &file, None),
            Err(TrustError::PassphraseRequired)
        ));
        assert!(matches!(
            open_link(&secret, &sid(), &file, Some("wrong")),
            Err(TrustError::LinkInvalid)
        ));
        assert_eq!(
            open_link(&secret, &sid(), &file, Some("correct horse battery")).unwrap(),
            payload
        );
        // NFKC: full-width characters yield the same passphrase.
        assert!(open_link(&secret, &sid(), &file, Some("ｃｏｒｒｅｃｔ horse battery")).is_ok());
        // Wrong secret → same message.
        assert!(matches!(
            open_link(&[8u8; 32], &sid(), &file, Some("correct horse battery")),
            Err(TrustError::LinkInvalid)
        ));
    }

    #[test]
    fn kdf_rejected_without_computation() {
        let file = LinkFile {
            link: 1,
            kdf: Some(LinkKdf {
                alg: "argon2id".into(),
                salt: B64.encode([0u8; 16]),
                m_kib: 1 << 20,
                t: 3,
                p: 4,
            }),
            nonce: B64.encode([0u8; 12]),
            sealed: String::new(),
        };
        let t = std::time::Instant::now();
        assert!(open_link(&[0; 32], &sid(), &file, Some("x")).is_err());
        assert!(t.elapsed().as_millis() < 100);
    }

    #[test]
    fn passphrase_strength() {
        let words = ["acorn", "amber", "anchor", "apple"];
        assert!(!passphrase_strong_enough("password", &words));
        assert!(!passphrase_strong_enough(
            "aaaaaaaaaaaaaaaaaaaaaaaa",
            &words
        ));
        assert!(passphrase_strong_enough("T7#kq!Vz2&mP9xLw", &words));
        assert!(!passphrase_strong_enough(
            "acorn amber anchor apple",
            &words
        ));
    }
}
