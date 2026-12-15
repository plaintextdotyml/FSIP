//! Public JSON Web Keys (RFC 7517) and thumbprint (RFC 7638).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::JoseError;

/// A public key. Private parts (`d`, `p`, …) are never read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Jwk {
    /// `EC`, `OKP` or `RSA`.
    pub kty: String,
    /// Curve (`P-256`, `Ed25519`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crv: Option<String>,
    /// x coordinate or public key (OKP).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<String>,
    /// y coordinate (EC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<String>,
    /// RSA-Modulus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<String>,
    /// RSA-Exponent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub e: Option<String>,
    /// Key ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kid: Option<String>,
    /// Use (`sig`).
    #[serde(default, rename = "use", skip_serializing_if = "Option::is_none")]
    pub use_: Option<String>,
    /// Intended algorithm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alg: Option<String>,
    /// Private part: only for detection and rejection.
    #[serde(default, skip_serializing)]
    d: Option<serde_json::Value>,
}

/// Key set `{"keys": […]}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JwkSet {
    /// Keys.
    pub keys: Vec<Jwk>,
}

impl JwkSet {
    /// Key by `kid`; without `kid` only if there is exactly one.
    pub fn find(&self, kid: Option<&str>) -> Option<&Jwk> {
        match kid {
            Some(k) => self.keys.iter().find(|j| j.kid.as_deref() == Some(k)),
            None if self.keys.len() == 1 => self.keys.first(),
            None => None,
        }
    }
}

pub(crate) fn b64(s: &str) -> Result<Vec<u8>, JoseError> {
    URL_SAFE_NO_PAD
        .decode(s.trim_end_matches('='))
        .map_err(|_| JoseError::Malformed("Base64url"))
}

fn req<'a>(v: &'a Option<String>, what: &'static str) -> Result<&'a str, JoseError> {
    v.as_deref().ok_or(JoseError::Malformed(what))
}

impl Jwk {
    /// Public EC P-256 key from coordinates.
    pub fn ec_p256(x: &[u8], y: &[u8]) -> Self {
        Self::public("EC", Some("P-256"), Some(x), Some(y))
    }

    /// Public Ed25519 key.
    pub fn ed25519(x: &[u8]) -> Self {
        Self::public("OKP", Some("Ed25519"), Some(x), None)
    }

    fn public(kty: &str, crv: Option<&str>, x: Option<&[u8]>, y: Option<&[u8]>) -> Self {
        Self {
            kty: kty.into(),
            crv: crv.map(Into::into),
            x: x.map(|b| URL_SAFE_NO_PAD.encode(b)),
            y: y.map(|b| URL_SAFE_NO_PAD.encode(b)),
            n: None,
            e: None,
            kid: None,
            use_: None,
            alg: None,
            d: None,
        }
    }

    /// Does the key contain private parts? (Then it MUST NEVER be accepted.)
    pub fn has_private_part(&self) -> bool {
        self.d.is_some()
    }

    /// Thumbprint per RFC 7638 (SHA-256, Base64url): the value for `cnf.jkt`.
    pub fn thumbprint(&self) -> Result<String, JoseError> {
        // Required members in lexicographic order, without whitespace.
        let canon = match self.kty.as_str() {
            "EC" => serde_json::json!({
                "crv": req(&self.crv, "crv")?, "kty": "EC",
                "x": req(&self.x, "x")?, "y": req(&self.y, "y")?}),
            "OKP" => serde_json::json!({
                "crv": req(&self.crv, "crv")?, "kty": "OKP", "x": req(&self.x, "x")?}),
            "RSA" => serde_json::json!({
                "e": req(&self.e, "e")?, "kty": "RSA", "n": req(&self.n, "n")?}),
            _ => return Err(JoseError::UnsupportedKey),
        };
        // serde_json::Map is a BTreeMap: keys are sorted.
        let bytes = serde_json::to_vec(&canon).map_err(|_| JoseError::Malformed("JWK"))?;
        Ok(URL_SAFE_NO_PAD.encode(Sha256::digest(&bytes)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbprint_rfc7638_example() {
        // RFC 7638, section 3.1.
        let jwk: Jwk = serde_json::from_str(r#"{"kty":"RSA","n":"0vx7agoebGcQSuuPiLJXZptN9nndrQmbXEps2aiAFbWhM78LhWx4cbbfAAtVT86zwu1RK7aPFFxuhDR1L6tSoc_BJECPebWKRXjBZCiFV4n3oknjhMstn64tZ_2W-5JsGY4Hc5n9yBXArwl93lqt7_RN5w6Cf0h4QyQ5v-65YGjQR0_FDW2QvzqY368QQMicAtaSqzs8KJZgnYb9c7d0zgdAZHzu6qMQvRL5hajrn1n91CbOpbISD08qNLyrdkt-bFTWhAI4vMQFh6WeZu0fM4lFd2NcRwr3XPksINHaQ-G_xBniIqbw0Ls1jF44-csFCur-kEgU8awapJzKnqDKgw","e":"AQAB","alg":"RS256","kid":"2011-04-29"}"#).unwrap();
        assert_eq!(
            jwk.thumbprint().unwrap(),
            "NzbLsXh8uDCcd-6MNwXF4W_7noWXFZAfHkxZsRGC9Xs"
        );
    }

    #[test]
    fn private_part_is_detected() {
        let jwk: Jwk =
            serde_json::from_str(r#"{"kty":"OKP","crv":"Ed25519","x":"AA","d":"AA"}"#).unwrap();
        assert!(jwk.has_private_part());
        assert!(!serde_json::to_string(&jwk).unwrap().contains("\"d\""));
    }
}
