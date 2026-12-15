//! Verifying compact JWS (RFC 7515) and, for tests and the conformance tool,
//! creating them. Only asymmetric algorithms; `none` and HMAC are always rejected.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::signature::{self, RsaPublicKeyComponents, UnparsedPublicKey};
use serde::Deserialize;

use super::JoseError;
use super::jwk::{Jwk, b64};

/// Allowed signature algorithms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alg {
    /// ECDSA P-256 / SHA-256.
    Es256,
    /// Ed25519.
    EdDsa,
    /// RSASSA-PKCS1-v1_5 / SHA-256.
    Rs256,
    /// RSASSA-PSS / SHA-256.
    Ps256,
}

impl Alg {
    /// From the `alg` header; everything unknown (including `none`, `HS256`) is an error.
    pub fn parse(s: &str) -> Result<Self, JoseError> {
        match s {
            "ES256" => Ok(Self::Es256),
            "EdDSA" | "Ed25519" => Ok(Self::EdDsa),
            "RS256" => Ok(Self::Rs256),
            "PS256" => Ok(Self::Ps256),
            _ => Err(JoseError::UnsupportedAlg),
        }
    }

    /// Name in the `alg` header.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Es256 => "ES256",
            Self::EdDsa => "EdDSA",
            Self::Rs256 => "RS256",
            Self::Ps256 => "PS256",
        }
    }
}

/// Header of a JWS (only the fields FSIP needs).
#[derive(Debug, Clone, Deserialize)]
pub struct JwsHeader {
    /// Algorithm.
    pub alg: String,
    /// Typ (`at+jwt`, `dpop+jwt`).
    #[serde(default)]
    pub typ: Option<String>,
    /// Key ID.
    #[serde(default)]
    pub kid: Option<String>,
    /// Embedded key (DPoP).
    #[serde(default)]
    pub jwk: Option<Jwk>,
    /// Critical extensions: not supported.
    #[serde(default)]
    pub crit: Option<serde_json::Value>,
}

/// A split, not yet verified JWS.
#[derive(Debug, Clone)]
pub struct CompactJws {
    /// Head.
    pub header: JwsHeader,
    /// Payload-Bytes.
    pub payload: Vec<u8>,
    signing_input: Vec<u8>,
    signature: Vec<u8>,
}

/// Maximum length of a token (protection against memory attacks).
pub const MAX_JWS_LEN: usize = 16 * 1024;

impl CompactJws {
    /// Splits `header.payload.signature`.
    pub fn parse(token: &str) -> Result<Self, JoseError> {
        if token.len() > MAX_JWS_LEN {
            return Err(JoseError::Malformed("too long"));
        }
        let mut it = token.split('.');
        let (Some(h), Some(p), Some(s), None) = (it.next(), it.next(), it.next(), it.next()) else {
            return Err(JoseError::Malformed("JWS-Teile"));
        };
        let header: JwsHeader =
            serde_json::from_slice(&b64(h)?).map_err(|_| JoseError::Malformed("JWS-Kopf"))?;
        if header.crit.is_some() {
            return Err(JoseError::Malformed("crit"));
        }
        Ok(Self {
            header,
            payload: b64(p)?,
            signing_input: format!("{h}.{p}").into_bytes(),
            signature: b64(s)?,
        })
    }

    /// Verifies the signature with `key`. The algorithm must match the key.
    pub fn verify(&self, key: &Jwk) -> Result<(), JoseError> {
        let alg = Alg::parse(&self.header.alg)?;
        if key.alg.as_deref().is_some_and(|a| a != alg.as_str()) {
            return Err(JoseError::UnsupportedAlg);
        }
        verify_raw(alg, key, &self.signing_input, &self.signature)
    }

    /// Payload as JSON.
    pub fn claims<T: serde::de::DeserializeOwned>(&self) -> Result<T, JoseError> {
        serde_json::from_slice(&self.payload).map_err(|_| JoseError::Malformed("Claims"))
    }
}

fn verify_raw(alg: Alg, key: &Jwk, msg: &[u8], sig: &[u8]) -> Result<(), JoseError> {
    let field = |v: &Option<String>| -> Result<Vec<u8>, JoseError> {
        b64(v.as_deref().ok_or(JoseError::UnsupportedKey)?)
    };
    let ok = match (alg, key.kty.as_str(), key.crv.as_deref()) {
        (Alg::Es256, "EC", Some("P-256")) => {
            let (x, y) = (field(&key.x)?, field(&key.y)?);
            if x.len() != 32 || y.len() != 32 {
                return Err(JoseError::UnsupportedKey);
            }
            let mut point = Vec::with_capacity(65);
            point.push(0x04);
            point.extend_from_slice(&x);
            point.extend_from_slice(&y);
            UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, point).verify(msg, sig)
        }
        (Alg::EdDsa, "OKP", Some("Ed25519")) => {
            UnparsedPublicKey::new(&signature::ED25519, field(&key.x)?).verify(msg, sig)
        }
        (Alg::Rs256 | Alg::Ps256, "RSA", _) => {
            let comps = RsaPublicKeyComponents {
                n: field(&key.n)?,
                e: field(&key.e)?,
            };
            let params = if alg == Alg::Rs256 {
                &signature::RSA_PKCS1_2048_8192_SHA256
            } else {
                &signature::RSA_PSS_2048_8192_SHA256
            };
            comps.verify(params, msg, sig)
        }
        _ => return Err(JoseError::UnsupportedKey),
    };
    ok.map_err(|_| JoseError::BadSignature)
}

/// Signing key for tests, the conformance tool and the built-in test issuer.
pub struct JwsSigner {
    alg: Alg,
    inner: SignerKey,
    public: Jwk,
}

enum SignerKey {
    Es256(signature::EcdsaKeyPair),
    Ed25519(signature::Ed25519KeyPair),
}

impl std::fmt::Debug for JwsSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwsSigner")
            .field("alg", &self.alg)
            .finish_non_exhaustive()
    }
}

impl JwsSigner {
    /// New random ES256 key.
    pub fn generate_es256() -> Result<Self, JoseError> {
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = signature::EcdsaKeyPair::generate_pkcs8(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &rng,
        )
        .map_err(|_| JoseError::Crypto)?;
        Self::es256_from_pkcs8(pkcs8.as_ref())
    }

    /// ES256 from PKCS#8 (DER).
    pub fn es256_from_pkcs8(der: &[u8]) -> Result<Self, JoseError> {
        let rng = ring::rand::SystemRandom::new();
        let kp = signature::EcdsaKeyPair::from_pkcs8(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            der,
            &rng,
        )
        .map_err(|_| JoseError::Crypto)?;
        let pubkey = signature::KeyPair::public_key(&kp).as_ref();
        let (x, y) = match (pubkey.get(1..33), pubkey.get(33..65)) {
            (Some(x), Some(y)) => (x, y),
            _ => return Err(JoseError::Crypto),
        };
        Ok(Self {
            alg: Alg::Es256,
            public: Jwk::ec_p256(x, y),
            inner: SignerKey::Es256(kp),
        })
    }

    /// Ed25519 from 32 secret bytes.
    pub fn ed25519_from_seed(seed: &[u8; 32]) -> Result<Self, JoseError> {
        let kp =
            signature::Ed25519KeyPair::from_seed_unchecked(seed).map_err(|_| JoseError::Crypto)?;
        let public = Jwk::ed25519(signature::KeyPair::public_key(&kp).as_ref());
        Ok(Self {
            alg: Alg::EdDsa,
            public,
            inner: SignerKey::Ed25519(kp),
        })
    }

    /// Sets the `kid` of the public key.
    pub fn with_kid(mut self, kid: impl Into<String>) -> Self {
        self.public.kid = Some(kid.into());
        self
    }

    /// Public key.
    pub fn public_jwk(&self) -> &Jwk {
        &self.public
    }

    /// Creates a compact JWS. `embed_jwk` puts the public key into the header (DPoP).
    pub fn sign(
        &self,
        typ: &str,
        claims: &serde_json::Value,
        embed_jwk: bool,
    ) -> Result<String, JoseError> {
        let mut header = serde_json::json!({"alg": self.alg.as_str(), "typ": typ});
        if embed_jwk {
            header["jwk"] =
                serde_json::to_value(&self.public).map_err(|_| JoseError::Malformed("JWK"))?;
        } else if let Some(kid) = &self.public.kid {
            header["kid"] = serde_json::Value::String(kid.clone());
        }
        let enc = |v: &serde_json::Value| -> Result<String, JoseError> {
            Ok(URL_SAFE_NO_PAD
                .encode(serde_json::to_vec(v).map_err(|_| JoseError::Malformed("JSON"))?))
        };
        let input = format!("{}.{}", enc(&header)?, enc(claims)?);
        let sig = match &self.inner {
            SignerKey::Es256(kp) => kp
                .sign(&ring::rand::SystemRandom::new(), input.as_bytes())
                .map_err(|_| JoseError::Crypto)?
                .as_ref()
                .to_vec(),
            SignerKey::Ed25519(kp) => kp.sign(input.as_bytes()).as_ref().to_vec(),
        };
        Ok(format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn es256_and_eddsa_roundtrip() {
        for s in [
            JwsSigner::generate_es256().unwrap(),
            JwsSigner::ed25519_from_seed(&[7; 32]).unwrap(),
        ] {
            let t = s
                .sign("at+jwt", &serde_json::json!({"a": 1}), false)
                .unwrap();
            let jws = CompactJws::parse(&t).unwrap();
            jws.verify(s.public_jwk()).unwrap();
            let other = JwsSigner::generate_es256().unwrap();
            assert!(jws.verify(other.public_jwk()).is_err());
        }
    }

    #[test]
    fn none_and_hmac_rejected() {
        assert!(Alg::parse("none").is_err());
        assert!(Alg::parse("HS256").is_err());
        let s = JwsSigner::generate_es256().unwrap();
        let t = s.sign("x", &serde_json::json!({}), false).unwrap();
        let mut parts: Vec<&str> = t.split('.').collect();
        let none = URL_SAFE_NO_PAD.encode(br#"{"alg":"none"}"#);
        parts[0] = &none;
        let jws = CompactJws::parse(&parts.join(".")).unwrap();
        assert_eq!(jws.verify(s.public_jwk()), Err(JoseError::UnsupportedAlg));
    }
}
