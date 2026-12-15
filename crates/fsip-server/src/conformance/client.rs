//! Attacking test client: issues tokens of a test issuer the server
//! trusts, binds them via DPoP and talks to the server over HTTP.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::ConformanceConfig;
use crate::jose::{JoseError, JwsSigner};

/// Response in raw form.
#[derive(Debug, Clone)]
pub struct Raw {
    /// Status.
    pub status: u16,
    /// Content-Type.
    pub content_type: String,
    /// Body.
    pub body: Vec<u8>,
}

impl Raw {
    /// Body as JSON.
    pub fn json(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }

    /// `fsip_code` of a problem.
    pub fn fsip_code(&self) -> Option<String> {
        self.json()?.get("fsip_code")?.as_str().map(str::to_owned)
    }

    /// Short description for error messages.
    pub fn describe(&self) -> String {
        format!(
            "HTTP {} {}",
            self.status,
            String::from_utf8_lossy(&self.body[..self.body.len().min(300)])
        )
    }
}

/// A simulated device of an account (own DPoP key).
pub struct Device {
    /// Account.
    pub sub: String,
    /// DPoP key.
    pub dpop: JwsSigner,
    /// Thumbprint.
    pub jkt: String,
}

impl std::fmt::Debug for Device {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Device")
            .field("sub", &self.sub)
            .finish_non_exhaustive()
    }
}

impl Device {
    /// New device for a random account.
    pub fn random() -> Result<Self, JoseError> {
        Self::for_sub(crate::ids::random_id("conf-"))
    }

    /// New device for `sub`.
    pub fn for_sub(sub: String) -> Result<Self, JoseError> {
        let dpop = JwsSigner::generate_es256()?;
        let jkt = dpop.public_jwk().thumbprint()?;
        Ok(Self { sub, dpop, jkt })
    }
}

/// HTTP client of the check.
pub struct Client {
    http: reqwest::Client,
    /// Configuration.
    pub cfg: ConformanceConfig,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").finish_non_exhaustive()
    }
}

fn now() -> i64 {
    fsip_protocol::UtcTime::now_system().unix()
}

impl Client {
    /// New client.
    pub fn new(cfg: ConformanceConfig) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { http, cfg })
    }

    /// Full URL for a path.
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.cfg.base_url.trim_end_matches('/'))
    }

    /// URL under `{me}`.
    pub fn me(&self, rel: &str) -> String {
        self.url(&format!("{}{rel}", self.cfg.me_path.trim_end_matches('/')))
    }

    /// URL under `{pub}`.
    pub fn public(&self, rel: &str) -> String {
        self.url(&format!("{}{rel}", self.cfg.pub_path.trim_end_matches('/')))
    }

    /// Access token for a device; `aud` and `cnf` can be bent for attacks.
    pub fn token(&self, dev: &Device, aud: &str, bind: bool) -> Result<String, String> {
        let t = now();
        let mut claims = json!({
            "iss": self.cfg.issuer, "sub": dev.sub, "aud": aud,
            "iat": t, "exp": t + 300, "scope": "openid fsip",
            "jti": crate::ids::random_id(""),
        });
        if bind {
            claims["cnf"] = json!({"jkt": dev.jkt});
        }
        self.cfg
            .issuer_key
            .sign("at+jwt", &claims, false)
            .map_err(|e| e.to_string())
    }

    /// DPoP proof for a request.
    pub fn proof(
        &self,
        dev: &Device,
        method: &str,
        url: &str,
        token: &str,
    ) -> Result<String, String> {
        let ath = URL_SAFE_NO_PAD.encode(Sha256::digest(token.as_bytes()));
        let htu = url.split('?').next().unwrap_or(url);
        dev.dpop
            .sign(
                "dpop+jwt",
                &json!({"jti": crate::ids::random_id(""), "htm": method, "htu": htu,
                        "iat": now(), "ath": ath}),
                true,
            )
            .map_err(|e| e.to_string())
    }

    /// Raw request with freely chosen headers.
    pub async fn send(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: Option<Vec<u8>>,
    ) -> Result<Raw, String> {
        let m = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
        let mut rb = self.http.request(m, url).header("FSIP-Version", "2027-01");
        for (k, v) in headers {
            rb = rb.header(*k, v);
        }
        if let Some(b) = body {
            rb = rb.header("content-type", "application/json").body(b);
        }
        let resp = rb.send().await.map_err(|e| format!("{url}: {e}"))?;
        let status = resp.status().as_u16();
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        let body = resp.bytes().await.map_err(|e| e.to_string())?.to_vec();
        Ok(Raw {
            status,
            content_type,
            body,
        })
    }

    /// Correctly bound request to `{me}`.
    pub async fn me_call(
        &self,
        dev: &Device,
        method: &str,
        rel: &str,
        body: Option<Value>,
        idem: Option<&str>,
    ) -> Result<Raw, String> {
        let url = self.me(rel);
        let token = self.token(dev, &self.cfg.audience, true)?;
        let proof = self.proof(dev, method, &url, &token)?;
        let mut h = vec![("authorization", format!("DPoP {token}")), ("dpop", proof)];
        if let Some(k) = idem {
            h.push(("idempotency-key", k.to_owned()));
        }
        let b = body
            .map(|v| serde_json::to_vec(&v))
            .transpose()
            .map_err(|e| e.to_string())?;
        self.send(method, &url, &h, b).await
    }
}
