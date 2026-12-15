//! PKCE (RFC 7636), `S256` only.

use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{b64url, random_b64url};

/// Code verifier and challenge.
#[derive(Debug)]
pub struct Pkce {
    verifier: Zeroizing<String>,
    challenge: String,
}

impl Pkce {
    /// New verifier from 32 random bytes (43 characters).
    pub fn generate() -> Self {
        Self::from_verifier(random_b64url(32))
    }

    /// From a fixed verifier (tests, RFC example).
    pub fn from_verifier(verifier: String) -> Self {
        let challenge = challenge_s256(&verifier);
        Self {
            verifier: Zeroizing::new(verifier),
            challenge,
        }
    }

    /// Verifier (only sent to the token endpoint).
    pub fn verifier(&self) -> &str {
        &self.verifier
    }

    /// Challenge (goes into the authorization URL).
    pub fn challenge(&self) -> &str {
        &self.challenge
    }
}

/// `BASE64URL(SHA256(verifier))`.
pub fn challenge_s256(verifier: &str) -> String {
    b64url(&Sha256::digest(verifier.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc7636_appendix_b() {
        let p = Pkce::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into());
        assert_eq!(p.challenge(), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(Pkce::generate().verifier().len(), 43);
    }
}
