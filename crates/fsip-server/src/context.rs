//! Shared state of all handlers.

use std::sync::Arc;

use fsip_protocol::ServerId;
use fsip_trust::KeyPair;

use crate::clock::SharedClock;
use crate::commerce::payment::PaymentProvider;
use crate::events::EventHub;
use crate::health::HealthProbe;
use crate::jose::JwsSigner;
use crate::ratelimit::RateLimiter;
use crate::store::Stores;

/// Durations and switches.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Public base URL, e.g. `https://store.example` (for `htu`, links).
    pub public_url: String,
    /// Validity of an entitlements head (spec §4: recommended 1 day).
    pub entitlements_ttl: i64,
    /// Offline validity (`offline_until`).
    pub offline_ttl: i64,
    /// Validity of a key file.
    pub keys_ttl: i64,
    /// Validity of a chunk access grant (spec §7: 10–60 minutes).
    pub chunk_grant_ttl: i64,
    /// Time to confirm an order.
    pub order_ttl: i64,
    /// Withdrawal period in days.
    pub withdrawal_days: i64,
    /// Interval of SSE keep-alives in seconds (spec §9: at most 30).
    pub sse_heartbeat_secs: u64,
    /// Proxies whose `X-Forwarded-For` counts (empty = the header is ignored).
    pub trusted_proxies: crate::proxy::TrustedProxies,
}

impl Settings {
    /// Safe defaults for a base URL.
    pub fn new(public_url: impl Into<String>) -> Self {
        Self {
            public_url: public_url.into().trim_end_matches('/').to_owned(),
            entitlements_ttl: 86_400,
            offline_ttl: 14 * 86_400,
            keys_ttl: 86_400,
            chunk_grant_ttl: 1_800,
            order_ttl: 1_800,
            withdrawal_days: 14,
            sse_heartbeat_secs: 15,
            trusted_proxies: crate::proxy::TrustedProxies::none(),
        }
    }

    /// Clamps values to the ranges of the spec.
    pub fn sanitized(mut self) -> Self {
        self.chunk_grant_ttl = self.chunk_grant_ttl.clamp(600, 3_600);
        self.sse_heartbeat_secs = self.sse_heartbeat_secs.clamp(1, 30);
        self.entitlements_ttl = self.entitlements_ttl.clamp(60, 7 * 86_400);
        self.offline_ttl = self.offline_ttl.max(self.entitlements_ttl);
        self
    }
}

/// Secrets of the server (never in logs).
pub struct Secrets {
    /// Role `entitlements` (online key, server guide §2.4).
    pub entitlements_key: KeyPair,
    /// Signs chunk access grants (Ed25519; the CDN verifies with the public key).
    pub chunk_grant_key: JwsSigner,
    /// Secret for `rollout_seed` (HMAC per account).
    pub rollout_secret: zeroize::Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets(…)")
    }
}

/// Everything handlers need.
pub struct FsipContext {
    /// Server ID (`aud` of the signed heads).
    pub server_id: ServerId,
    /// Secrets.
    pub secrets: Secrets,
    /// Storage.
    pub stores: Stores,
    /// Clock.
    pub clock: SharedClock,
    /// Live notices.
    pub events: EventHub,
    /// Rate limiting.
    pub limiter: RateLimiter,
    /// Payment provider.
    pub payments: Arc<dyn PaymentProvider>,
    /// Health of the services.
    pub health: Arc<dyn HealthProbe>,
    /// Settings.
    pub settings: Settings,
    /// Recent errors and publication of the storage (for `GET {admin}/status`).
    pub storage: Arc<crate::statics::StorageLog>,
    /// Market rules from the published manifest (change 2027-01-I).
    pub markets: crate::markets::MarketGate,
    /// Ratings from the published manifest (`feedback@1`, change 2027-01-J).
    pub feedback: crate::feedback::FeedbackGate,
}

impl std::fmt::Debug for FsipContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FsipContext")
            .field("server_id", &self.server_id)
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl FsipContext {
    /// Now in Unix seconds.
    pub fn now(&self) -> i64 {
        self.clock.now_unix()
    }

    /// Now as [`fsip_protocol::UtcTime`].
    pub fn now_utc(&self) -> fsip_protocol::UtcTime {
        crate::clock::now(&self.clock)
    }

    /// Now in milliseconds (limiters).
    pub fn now_ms(&self) -> i64 {
        self.now().saturating_mul(1000)
    }
}

/// Shared state.
pub type Ctx = Arc<FsipContext>;
