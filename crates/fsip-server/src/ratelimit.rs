//! Rate limiting (server guide §2.6) as a token bucket per (scope, key).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::http::request::Parts;

use crate::error::ApiError;

/// Limit of a scope: `burst` requests at once, then `per_minute`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limit {
    /// Maximum at once.
    pub burst: u32,
    /// Refill rate per minute.
    pub per_minute: u32,
}

impl Limit {
    /// New limit.
    pub const fn new(burst: u32, per_minute: u32) -> Self {
        Self { burst, per_minute }
    }
}

/// Scopes with their own limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Personal endpoints in general.
    Me,
    /// Redeeming (spec §8: MUST per account and address).
    Redeem,
    /// Order.
    Orders,
    /// Reports without sign-in (spec §10: MUST per address).
    Reports,
    /// SSE connections.
    Events,
    /// Webhooks of the payment provider.
    Webhook,
    /// Passphrase attempts per code and holder or code and address.
    Passphrase,
    /// Writing ratings (`feedback@1`, per account and address).
    Feedback,
    /// Reading summaries (`feedback@1`, per address).
    FeedbackRead,
}

/// Limits per scope.
#[derive(Debug, Clone)]
pub struct Limits(HashMap<Scope, Limit>);

impl Default for Limits {
    fn default() -> Self {
        Self(Scope::ALL.iter().map(|s| (*s, s.default_limit())).collect())
    }
}

impl Limits {
    /// Sets a limit. Values are clamped to safe ranges: at least 1,
    /// at most ten times the default (a limit can be tightened
    /// but not turned off).
    pub fn set(&mut self, scope: Scope, limit: Limit) {
        let max = scope.default_limit();
        let clamp = |v: u32, m: u32| v.clamp(1, m.saturating_mul(10));
        let limit = Limit::new(
            clamp(limit.burst, max.burst),
            clamp(limit.per_minute, max.per_minute),
        );
        self.0.insert(scope, limit);
    }

    /// Limit of a scope (always set).
    pub fn get(&self, scope: Scope) -> Limit {
        self.0
            .get(&scope)
            .copied()
            .unwrap_or_else(|| scope.default_limit())
    }
}

impl Scope {
    /// All scopes.
    pub const ALL: [Scope; 9] = [
        Scope::Me,
        Scope::Redeem,
        Scope::Orders,
        Scope::Reports,
        Scope::Events,
        Scope::Webhook,
        Scope::Passphrase,
        Scope::Feedback,
        Scope::FeedbackRead,
    ];

    /// Safe default of the scope.
    pub const fn default_limit(self) -> Limit {
        match self {
            Scope::Me => Limit::new(120, 600),
            Scope::Redeem => Limit::new(5, 5),
            Scope::Orders => Limit::new(10, 20),
            Scope::Reports => Limit::new(5, 10),
            Scope::Events => Limit::new(10, 30),
            Scope::Webhook => Limit::new(60, 600),
            Scope::Passphrase => Limit::new(5, 1),
            Scope::Feedback => Limit::new(5, 1),
            Scope::FeedbackRead => Limit::new(60, 120),
        }
    }

    /// Stable name (key in shared storage).
    pub const fn as_str(self) -> &'static str {
        match self {
            Scope::Me => "me",
            Scope::Redeem => "redeem",
            Scope::Orders => "orders",
            Scope::Reports => "reports",
            Scope::Events => "events",
            Scope::Webhook => "webhook",
            Scope::Passphrase => "passphrase",
            Scope::Feedback => "feedback",
            Scope::FeedbackRead => "feedback_read",
        }
    }
}

/// State of a token bucket.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bucket {
    /// Available requests.
    pub tokens: f64,
    /// Last update (Unix milliseconds).
    pub updated: i64,
}

impl Bucket {
    /// Takes a request; `Ok` on success, otherwise seconds until the next attempt.
    pub fn take(&mut self, limit: Limit, now_ms: i64) -> Result<(), u64> {
        let rate = f64::from(limit.per_minute) / 60_000.0;
        let burst = f64::from(limit.burst);
        self.tokens = (self.tokens + (now_ms - self.updated).max(0) as f64 * rate).min(burst);
        self.updated = now_ms;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            Ok(())
        } else {
            let wait = if rate > 0.0 {
                ((1.0 - self.tokens) / rate / 1000.0).ceil() as u64
            } else {
                60
            };
            Err(wait.max(1))
        }
    }

    /// Full bucket.
    pub fn full(limit: Limit, now_ms: i64) -> Self {
        Self {
            tokens: f64::from(limit.burst),
            updated: now_ms,
        }
    }
}

/// Storage of the token buckets (state, server guide §2.6). For multiple instances use a
/// shared implementation (e.g. [`crate::store::sqlite::SqliteStore`]).
///
/// Storage errors lead to rejection (fail closed).
pub trait RateLimitStore: Send + Sync {
    /// Consumes a request in bucket `key`. `Ok(Ok(()))` allowed,
    /// `Ok(Err(s))` limited (seconds until the next attempt).
    fn take(
        &self,
        key: &str,
        limit: Limit,
        now_ms: i64,
    ) -> crate::store::StoreResult<Result<(), u64>>;
}

/// In-memory token buckets (one instance).
#[derive(Debug, Default)]
pub struct MemoryRateLimits {
    buckets: Mutex<HashMap<String, Bucket>>,
}

const MAX_BUCKETS: usize = 200_000;

impl RateLimitStore for MemoryRateLimits {
    fn take(
        &self,
        key: &str,
        limit: Limit,
        now_ms: i64,
    ) -> crate::store::StoreResult<Result<(), u64>> {
        let mut map = self
            .buckets
            .lock()
            .map_err(|_| crate::store::StoreError::Backend("lock poisoned".into()))?;
        if map.len() > MAX_BUCKETS {
            // Full buckets carry no information anymore.
            let rate = f64::from(limit.per_minute) / 60_000.0;
            let burst = f64::from(limit.burst);
            map.retain(|_, b| b.tokens + (now_ms - b.updated) as f64 * rate < burst);
        }
        let b = map
            .entry(key.to_owned())
            .or_insert_with(|| Bucket::full(limit, now_ms));
        Ok(b.take(limit, now_ms))
    }
}

/// Limiter: fixed limits per scope over a replaceable storage.
pub struct RateLimiter {
    limits: Limits,
    store: Arc<dyn RateLimitStore>,
}

impl std::fmt::Debug for RateLimiter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RateLimiter")
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

impl RateLimiter {
    /// New in-memory limiter.
    pub fn new(limits: Limits) -> Self {
        Self::with_store(limits, Arc::new(MemoryRateLimits::default()))
    }

    /// New limiter over a storage.
    pub fn with_store(limits: Limits, store: Arc<dyn RateLimitStore>) -> Self {
        Self { limits, store }
    }

    /// Consumes a request for `key` in scope `scope`.
    pub fn check(&self, scope: Scope, key: &str, now_ms: i64) -> Result<(), ApiError> {
        let limit = self.limits.get(scope);
        let k = format!("{}:{key}", scope.as_str());
        match self.store.take(&k, limit, now_ms) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(wait)) => Err(ApiError::RateLimited { retry_after: wait }),
            Err(e) => Err(ApiError::internal(e)),
        }
    }

    /// Checks per account **and** per address.
    pub fn check_account_and_ip(
        &self,
        scope: Scope,
        sub: &str,
        ip: &str,
        now_ms: i64,
    ) -> Result<(), ApiError> {
        self.check(scope, &format!("sub:{sub}"), now_ms)?;
        self.check(scope, &format!("ip:{ip}"), now_ms)
    }
}

/// Address of the caller. `X-Forwarded-For` only counts if the connection comes from
/// a configured proxy ([`crate::proxy::TrustedProxies`]).
pub fn client_ip(parts: &Parts, trusted: &crate::proxy::TrustedProxies) -> String {
    let Some(peer) = parts
        .extensions
        .get::<axum::extract::ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip())
    else {
        return "unknown".into();
    };
    if trusted.is_empty() {
        return peer.to_string();
    }
    let xff: Vec<&str> = parts
        .headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect();
    let joined = (!xff.is_empty()).then(|| xff.join(","));
    trusted.client_ip(peer, joined.as_deref()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_and_refills() {
        let mut l = Limits::default();
        l.set(Scope::Redeem, Limit::new(2, 50));
        let r = RateLimiter::new(l);
        assert!(r.check(Scope::Redeem, "a", 0).is_ok());
        assert!(r.check(Scope::Redeem, "a", 0).is_ok());
        assert!(matches!(
            r.check(Scope::Redeem, "a", 0),
            Err(ApiError::RateLimited { .. })
        ));
        assert!(r.check(Scope::Redeem, "b", 0).is_ok());
        assert!(r.check(Scope::Redeem, "a", 1200).is_ok());
    }

    #[test]
    fn limits_cannot_be_disabled() {
        let mut l = Limits::default();
        l.set(Scope::Redeem, Limit::new(0, u32::MAX));
        assert_eq!(l.get(Scope::Redeem), Limit::new(1, 50));
    }
}
