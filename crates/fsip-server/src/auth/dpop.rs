//! Verification of DPoP proofs (RFC 9449, section 4.3).

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::AuthError;
use super::replay::ReplayCache;
use crate::jose::CompactJws;

/// Claims of a DPoP proof.
#[derive(Debug, Deserialize)]
struct ProofClaims {
    jti: String,
    htm: String,
    htu: String,
    iat: i64,
    #[serde(default)]
    ath: Option<String>,
}

/// Time window for `iat`.
#[derive(Debug, Clone, Copy)]
pub struct DpopWindow {
    /// Maximum age in seconds.
    pub max_age: i64,
    /// Allowed deviation into the future.
    pub max_skew: i64,
}

impl DpopWindow {
    /// Maximum allowed age of a proof (seconds).
    pub const MAX_AGE_LIMIT: i64 = 300;
    /// Maximum allowed lead (seconds).
    pub const MAX_SKEW_LIMIT: i64 = 60;

    /// Clamped to safe ranges (1..=300 s age, 0..=60 s lead).
    pub fn clamped(self) -> Self {
        Self {
            max_age: self.max_age.clamp(1, Self::MAX_AGE_LIMIT),
            max_skew: self.max_skew.clamp(0, Self::MAX_SKEW_LIMIT),
        }
    }
}

impl Default for DpopWindow {
    fn default() -> Self {
        Self {
            max_age: 120,
            max_skew: 10,
        }
    }
}

/// Expectations for a proof from the request.
#[derive(Debug, Clone, Copy)]
pub struct ProofContext<'a> {
    /// HTTP method.
    pub method: &'a str,
    /// Expected URL without query and fragment.
    pub htu: &'a str,
    /// Access token (for `ath`).
    pub access_token: &'a str,
    /// `cnf.jkt` from the token.
    pub expected_jkt: &'a str,
    /// Now (Unix seconds).
    pub now: i64,
}

/// Verifies DPoP proofs and remembers used `jti` values.
#[derive(Clone)]
pub struct DpopVerifier {
    replay: Arc<dyn ReplayCache>,
    window: DpopWindow,
}

impl std::fmt::Debug for DpopVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DpopVerifier")
            .field("window", &self.window)
            .finish_non_exhaustive()
    }
}

/// Normalizes a URL for the `htu` comparison (lowercase scheme/host, default port removed,
/// without query and fragment).
pub fn normalize_htu(raw: &str) -> Option<String> {
    let mut u = url::Url::parse(raw).ok()?;
    u.set_query(None);
    u.set_fragment(None);
    Some(u.to_string())
}

impl DpopVerifier {
    /// New verifier.
    pub fn new(replay: Arc<dyn ReplayCache>, window: DpopWindow) -> Self {
        Self { replay, window }
    }

    /// Verifies a proof completely. The replay entry is set only after all
    /// other checks so that invalid proofs do not fill it.
    pub fn verify(&self, proof: &str, ctx: &ProofContext<'_>) -> Result<(), AuthError> {
        let jws = CompactJws::parse(proof).map_err(AuthError::Jose)?;
        if jws.header.typ.as_deref() != Some("dpop+jwt") {
            return Err(AuthError::Dpop("typ"));
        }
        let jwk = jws
            .header
            .jwk
            .as_ref()
            .ok_or(AuthError::Dpop("jwk missing"))?;
        if jwk.has_private_part() {
            return Err(AuthError::Dpop("private key in the header"));
        }
        jws.verify(jwk).map_err(AuthError::Jose)?;
        let c: ProofClaims = jws.claims().map_err(AuthError::Jose)?;
        if c.jti.is_empty() || c.jti.len() > 256 {
            return Err(AuthError::Dpop("jti"));
        }
        if !c.htm.eq_ignore_ascii_case(ctx.method) {
            return Err(AuthError::Dpop("htm"));
        }
        if normalize_htu(&c.htu).as_deref() != normalize_htu(ctx.htu).as_deref() {
            return Err(AuthError::Dpop("htu"));
        }
        if c.iat < ctx.now - self.window.max_age || c.iat > ctx.now + self.window.max_skew {
            return Err(AuthError::Dpop("iat outside the window"));
        }
        let ath = URL_SAFE_NO_PAD.encode(Sha256::digest(ctx.access_token.as_bytes()));
        if c.ath.as_deref() != Some(ath.as_str()) {
            return Err(AuthError::Dpop("ath"));
        }
        let jkt = jwk.thumbprint().map_err(AuthError::Jose)?;
        if jkt != ctx.expected_jkt {
            return Err(AuthError::Dpop("key does not match cnf.jkt"));
        }
        let key = format!("{jkt}:{}", c.jti);
        let until = c.iat + self.window.max_age + self.window.max_skew;
        if !self.replay.insert_new(&key, until, ctx.now) {
            return Err(AuthError::Dpop("proof reused"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::replay::MemoryReplayCache;
    use crate::jose::JwsSigner;

    fn proof(s: &JwsSigner, htm: &str, htu: &str, iat: i64, at: &str, jti: &str) -> String {
        let ath = URL_SAFE_NO_PAD.encode(Sha256::digest(at.as_bytes()));
        s.sign(
            "dpop+jwt",
            &serde_json::json!({"jti": jti, "htm": htm, "htu": htu, "iat": iat, "ath": ath}),
            true,
        )
        .unwrap()
    }

    #[test]
    fn checks() {
        let s = JwsSigner::generate_es256().unwrap();
        let jkt = s.public_jwk().thumbprint().unwrap();
        let v = DpopVerifier::new(
            Arc::new(MemoryReplayCache::default()),
            DpopWindow::default(),
        );
        let ctx = ProofContext {
            method: "GET",
            htu: "https://s.example/fsip/me/session",
            access_token: "tok",
            expected_jkt: &jkt,
            now: 1000,
        };
        let p = proof(
            &s,
            "GET",
            "https://S.example:443/fsip/me/session?x=1",
            1000,
            "tok",
            "a",
        );
        v.verify(&p, &ctx).unwrap();
        assert!(matches!(v.verify(&p, &ctx), Err(AuthError::Dpop(_))));
        for bad in [
            proof(&s, "POST", ctx.htu, 1000, "tok", "b"),
            proof(&s, "GET", "https://s.example/other", 1000, "tok", "c"),
            proof(&s, "GET", ctx.htu, 500, "tok", "d"),
            proof(&s, "GET", ctx.htu, 1000, "other", "e"),
            proof(
                &JwsSigner::generate_es256().unwrap(),
                "GET",
                ctx.htu,
                1000,
                "tok",
                "f",
            ),
        ] {
            assert!(v.verify(&bad, &ctx).is_err());
        }
    }
}
