//! Sources for the issuer's public keys (JWKS).

use std::future::Future;
use std::pin::Pin;

use super::AuthError;
use crate::jose::{Jwk, JwkSet};

/// Return type of [`JwksSource::key`].
pub type KeyFuture<'a> = Pin<Box<dyn Future<Output = Result<Jwk, AuthError>> + Send + 'a>>;

/// Returns the key for a `kid`.
pub trait JwksSource: Send + Sync {
    /// Key for `kid` (without `kid`: only with exactly one key).
    fn key<'a>(&'a self, kid: Option<&'a str>) -> KeyFuture<'a>;
}

/// Fixed key set (configuration file, tests, conformance check).
#[derive(Debug, Clone)]
pub struct StaticJwks(pub JwkSet);

impl JwksSource for StaticJwks {
    fn key<'a>(&'a self, kid: Option<&'a str>) -> KeyFuture<'a> {
        let r = self.0.find(kid).cloned().ok_or(AuthError::UnknownKey);
        Box::pin(async move { r })
    }
}

/// Several sources one after another (e.g. Keycloak plus a test issuer).
pub struct ChainedJwks(pub Vec<Box<dyn JwksSource>>);

impl std::fmt::Debug for ChainedJwks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ChainedJwks({})", self.0.len())
    }
}

impl JwksSource for ChainedJwks {
    fn key<'a>(&'a self, kid: Option<&'a str>) -> KeyFuture<'a> {
        Box::pin(async move {
            for s in &self.0 {
                if let Ok(k) = s.key(kid).await {
                    return Ok(k);
                }
            }
            Err(AuthError::UnknownKey)
        })
    }
}

#[cfg(feature = "jwks-http")]
pub use http::HttpJwks;

#[cfg(feature = "jwks-http")]
mod http {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use tokio::sync::Mutex;

    use super::{AuthError, JwkSet, JwksSource, KeyFuture};

    const TTL: Duration = Duration::from_secs(300);
    const MIN_REFRESH: Duration = Duration::from_secs(30);
    const MAX_BYTES: usize = 256 * 1024;

    #[derive(Default)]
    struct Cache {
        jwks_uri: Option<String>,
        set: Arc<JwkSet>,
        fetched: Option<Instant>,
    }

    /// Fetches the JWKS via the issuer's OpenID Connect discovery and keeps it for 5 minutes.
    /// Unknown `kid` values trigger a reload at most every 30 seconds
    /// (key rotation at the issuer without an outage).
    pub struct HttpJwks {
        issuer: String,
        client: reqwest::Client,
        cache: Mutex<Cache>,
    }

    impl std::fmt::Debug for HttpJwks {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("HttpJwks")
                .field("issuer", &self.issuer)
                .finish_non_exhaustive()
        }
    }

    impl HttpJwks {
        /// For an issuer (base of the discovery).
        pub fn new(issuer: impl Into<String>, client: reqwest::Client) -> Self {
            Self {
                issuer: issuer.into(),
                client,
                cache: Mutex::new(Cache::default()),
            }
        }

        /// Fixed JWKS URL instead of discovery (e.g. an internal address in the container network
        /// when the issuer appears under a different host from outside).
        pub fn with_jwks_uri(self, uri: impl Into<String>) -> Self {
            Self {
                cache: Mutex::new(Cache {
                    jwks_uri: Some(uri.into()),
                    ..Cache::default()
                }),
                ..self
            }
        }

        async fn get_json(&self, url: &str) -> Result<serde_json::Value, AuthError> {
            let resp = self
                .client
                .get(url)
                .send()
                .await
                .map_err(|e| AuthError::Jwks(e.to_string()))?;
            if !resp.status().is_success() {
                return Err(AuthError::Jwks(format!("HTTP {}", resp.status())));
            }
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| AuthError::Jwks(e.to_string()))?;
            if bytes.len() > MAX_BYTES {
                return Err(AuthError::Jwks("response too large".into()));
            }
            serde_json::from_slice(&bytes).map_err(|e| AuthError::Jwks(e.to_string()))
        }

        async fn refresh(&self, c: &mut Cache) -> Result<(), AuthError> {
            let uri = match &c.jwks_uri {
                Some(u) => u.clone(),
                None => {
                    let disc = format!(
                        "{}/.well-known/openid-configuration",
                        self.issuer.trim_end_matches('/')
                    );
                    let d = self.get_json(&disc).await?;
                    if d.get("issuer").and_then(|v| v.as_str()) != Some(self.issuer.as_str()) {
                        return Err(AuthError::Jwks("discovery issuer does not match".into()));
                    }
                    let u = d
                        .get("jwks_uri")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| AuthError::Jwks("jwks_uri missing".into()))?
                        .to_owned();
                    c.jwks_uri = Some(u.clone());
                    u
                }
            };
            let set: JwkSet = serde_json::from_value(self.get_json(&uri).await?)
                .map_err(|e| AuthError::Jwks(e.to_string()))?;
            c.set = Arc::new(set);
            c.fetched = Some(Instant::now());
            Ok(())
        }
    }

    impl JwksSource for HttpJwks {
        fn key<'a>(&'a self, kid: Option<&'a str>) -> KeyFuture<'a> {
            Box::pin(async move {
                let mut c = self.cache.lock().await;
                let age = c.fetched.map(|t| t.elapsed());
                if age.is_none_or(|a| a > TTL) {
                    self.refresh(&mut c).await?;
                }
                if let Some(k) = c.set.find(kid) {
                    return Ok(k.clone());
                }
                if c.fetched.is_some_and(|t| t.elapsed() > MIN_REFRESH) {
                    self.refresh(&mut c).await?;
                }
                c.set.find(kid).cloned().ok_or(AuthError::UnknownKey)
            })
        }
    }
}
