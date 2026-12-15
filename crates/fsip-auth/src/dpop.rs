//! DPoP (RFC 9449) with ES256, one key per server (spec §5, appendix B2).

use base64::Engine as _;
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use serde_json::json;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::error::{AuthError, Result};
use crate::{b64url, random_b64url};

/// DPoP key (P-256).
#[derive(Clone)]
pub struct DpopKey {
    key: SigningKey,
}

impl std::fmt::Debug for DpopKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print the private key (client guide §2).
        f.debug_struct("DpopKey")
            .field("jkt", &self.thumbprint())
            .finish_non_exhaustive()
    }
}

impl DpopKey {
    /// New random key.
    pub fn generate() -> Self {
        Self {
            key: SigningKey::random(&mut rand_core::OsRng),
        }
    }

    /// Secret bytes as Base64 (for the operating system's keystore).
    pub fn to_secret_b64(&self) -> Zeroizing<String> {
        let bytes = Zeroizing::new(self.key.to_bytes());
        Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(&bytes[..]))
    }

    /// From stored bytes.
    pub fn from_secret_b64(s: &str) -> Result<Self> {
        let bytes = Zeroizing::new(
            base64::engine::general_purpose::STANDARD
                .decode(s.trim())
                .map_err(|_| AuthError::Crypto("DPoP key unreadable".into()))?,
        );
        let key = SigningKey::from_slice(&bytes)
            .map_err(|_| AuthError::Crypto("DPoP key invalid".into()))?;
        Ok(Self { key })
    }

    fn xy(&self) -> (String, String) {
        let point = self.key.verifying_key().to_encoded_point(false);
        let x = point.x().map(|x| b64url(x)).unwrap_or_default();
        let y = point.y().map(|y| b64url(y)).unwrap_or_default();
        (x, y)
    }

    /// Public key as JWK.
    pub fn public_jwk(&self) -> serde_json::Value {
        let (x, y) = self.xy();
        json!({"kty": "EC", "crv": "P-256", "x": x, "y": y})
    }

    /// JWK thumbprint per RFC 7638 (`cnf.jkt`).
    pub fn thumbprint(&self) -> String {
        let (x, y) = self.xy();
        // Canonical form: required members in lexicographic order, no whitespace.
        let canonical = format!(r#"{{"crv":"P-256","kty":"EC","x":"{x}","y":"{y}"}}"#);
        b64url(&Sha256::digest(canonical.as_bytes()))
    }

    /// Compact JWS with embedded public key (e.g. the transfer statement
    /// `fsip-device-transfer+jwt` from `device@1`).
    pub fn sign_jwt(&self, typ: &str, claims: &serde_json::Value) -> Result<String> {
        let header = json!({"typ": typ, "alg": "ES256", "jwk": self.public_jwk()});
        let signing_input = format!(
            "{}.{}",
            b64url(&serde_json::to_vec(&header)?),
            b64url(&serde_json::to_vec(claims)?)
        );
        let sig: Signature = self.key.sign(signing_input.as_bytes());
        Ok(format!("{signing_input}.{}", b64url(&sig.to_bytes())))
    }

    /// DPoP proof for a request. `htu` without query and fragment (RFC 9449 §4.2),
    /// `ath` = hash of the access token for resource requests.
    pub fn proof(
        &self,
        method: &str,
        url: &str,
        access_token: Option<&str>,
        nonce: Option<&str>,
        iat: i64,
    ) -> Result<String> {
        let mut htu = url::Url::parse(url).map_err(|_| AuthError::Crypto(format!("htu {url}")))?;
        htu.set_query(None);
        htu.set_fragment(None);
        let header = json!({"typ": "dpop+jwt", "alg": "ES256", "jwk": self.public_jwk()});
        let mut claims = json!({
            "jti": random_b64url(16),
            "htm": method,
            "htu": htu.as_str(),
            "iat": iat,
        });
        if let Some(at) = access_token {
            claims["ath"] = json!(b64url(&Sha256::digest(at.as_bytes())));
        }
        if let Some(n) = nonce {
            claims["nonce"] = json!(n);
        }
        let signing_input = format!(
            "{}.{}",
            b64url(&serde_json::to_vec(&header)?),
            b64url(&serde_json::to_vec(&claims)?)
        );
        let sig: Signature = self.key.sign(signing_input.as_bytes());
        Ok(format!("{signing_input}.{}", b64url(&sig.to_bytes())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::VerifyingKey;
    use p256::ecdsa::signature::Verifier as _;

    #[test]
    fn proof_verifies_and_roundtrips() {
        let k = DpopKey::generate();
        let p = k
            .proof(
                "POST",
                "https://as.example/token?x=1#f",
                Some("at"),
                Some("n1"),
                100,
            )
            .unwrap();
        let parts: Vec<&str> = p.split('.').collect();
        assert_eq!(parts.len(), 3);
        let dec = |s: &str| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(s)
                .unwrap()
        };
        let claims: serde_json::Value = serde_json::from_slice(&dec(parts[1])).unwrap();
        assert_eq!(claims["htu"], "https://as.example/token");
        assert_eq!(claims["nonce"], "n1");
        let sig = Signature::from_slice(&dec(parts[2])).unwrap();
        let vk = VerifyingKey::from(&k.key);
        vk.verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &sig)
            .unwrap();
        let k2 = DpopKey::from_secret_b64(&k.to_secret_b64()).unwrap();
        assert_eq!(k.thumbprint(), k2.thumbprint());
        assert_eq!(k.thumbprint().len(), 43);
        assert!(!format!("{k:?}").contains(k.to_secret_b64().as_str()));
    }
}
