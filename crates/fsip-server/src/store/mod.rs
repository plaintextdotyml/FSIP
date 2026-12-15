//! Data storage behind traits: entitlements, keys, orders, offers,
//! redeem codes, idempotency and reports. Implementations: [`memory`] (tests),
//! `sqlite` (single server), `postgres` (multiple instances, everything) and `redis`
//! (multiple instances, short-lived state). Shared behavior tests in `contract`.
//!
//! The traits are synchronous: calls are short, and this keeps them object-safe.

pub mod admin;
pub mod codes;
#[cfg(test)]
pub(crate) mod contract;
pub mod docs;
pub mod memory;
#[cfg(any(feature = "postgres", feature = "redis"))]
pub mod pool;
#[cfg(feature = "postgres")]
pub mod postgres;
pub mod ratings;
#[cfg(feature = "redis")]
pub mod redis;
#[cfg(feature = "sqlite")]
pub mod sqlite;

use std::sync::Arc;

use fsip_protocol::misc::{ReportRequest, ReportResponse};
use fsip_protocol::{Entitlement, ItemId, Offer, OrderStatus, UtcTime};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub use records::{OrderRecord, StoredResponse};

mod records;

/// Data storage errors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// Backend error.
    #[error("storage: {0}")]
    Backend(String),
    /// Corrupted data in the storage.
    #[error("corrupted data: {0}")]
    Corrupt(String),
}

impl From<StoreError> for crate::error::ApiError {
    fn from(e: StoreError) -> Self {
        Self::internal(e)
    }
}

/// Result of a storage access.
pub type StoreResult<T> = Result<T, StoreError>;

/// Entitlements of an account with a revision.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntitlementSet {
    /// Revision (increases with every change, never decreases).
    pub revision: u64,
    /// Entitlements.
    pub items: Vec<Entitlement>,
}

/// Entitlements per account.
pub trait EntitlementStore: Send + Sync {
    /// Current entitlements.
    fn get(&self, sub: &str) -> StoreResult<EntitlementSet>;
    /// Sets an entitlement (replaces an entry for the same item); increments the revision.
    fn upsert(&self, sub: &str, e: Entitlement) -> StoreResult<u64>;
    /// Ends an entitlement (spec §8): the entry stays with `state: "ended"`, reason and time
    /// (for at least [`ENDED_RETENTION_SECS`]); increments the revision if
    /// something changes.
    fn revoke(
        &self,
        sub: &str,
        item: &ItemId,
        reason: fsip_protocol::EndedReason,
        at: fsip_protocol::UtcTime,
    ) -> StoreResult<u64>;
    /// Deletes all entitlements of a holder (`DELETE {device}`); `true` if there were any.
    fn delete_holder(&self, sub: &str) -> StoreResult<bool>;
}

/// Secret key material. Anyone can create it (storage implementations),
/// only this crate can open it, via the checked hand-out in [`crate::keys`].
pub struct Sealed(Zeroizing<[u8; 32]>);

impl Sealed {
    /// Wraps 32 key bytes.
    pub fn new(key: [u8; 32]) -> Self {
        Self(Zeroizing::new(key))
    }

    pub(crate) fn open(&self) -> &[u8; 32] {
        &self.0
    }

    /// Only for storage implementations when storing: hands out the bytes.
    /// The name is intentional: handlers get keys exclusively via
    /// [`crate::keys::release_keys`].
    pub fn expose_for_storage(self) -> Zeroizing<[u8; 32]> {
        self.0
    }
}

impl std::fmt::Debug for Sealed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sealed(…)")
    }
}

/// A content key.
#[derive(Debug)]
pub struct StoredKey {
    /// Key ID (`key_id` in the manifest).
    pub key_id: String,
    /// Hand out only from this time on (`release_at`, spec §7).
    pub release_at: Option<UtcTime>,
    /// Key.
    pub key: Sealed,
}

/// Content keys per item.
pub trait KeyStore: Send + Sync {
    /// All keys of an item.
    fn keys_for(&self, item: &ItemId) -> StoreResult<Vec<StoredKey>>;
    /// Adds or replaces a key.
    fn put(&self, item: &ItemId, key: StoredKey) -> StoreResult<()>;
}

/// Offer with server-side price details.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OfferRecord {
    /// Public offer.
    pub offer: Offer,
    /// Tax rate in percent as a decimal string.
    pub tax_rate: String,
    /// Rights granted by a paid purchase.
    pub grants: Vec<fsip_protocol::Grant>,
    /// Kind of item (for market rules; if missing, a kind rule blocks).
    #[serde(default)]
    pub item_kind: Option<String>,
    /// Edition (`demo`).
    #[serde(default)]
    pub edition: Option<String>,
    /// Bundle (`collection`): contained items. A purchase grants a separate entitlement per item;
    /// a refund ends all of them (plan round 6, relations).
    #[serde(default)]
    pub bundle: Vec<ItemId>,
}

/// Offers.
pub trait OfferStore: Send + Sync {
    /// Offer by ID.
    fn get(&self, id: &str) -> StoreResult<Option<OfferRecord>>;
    /// Creates or changes an offer.
    fn put(&self, rec: OfferRecord) -> StoreResult<()>;
}

/// Orders.
pub trait OrderStore: Send + Sync {
    /// Create.
    fn insert(&self, o: &OrderRecord) -> StoreResult<()>;
    /// Read.
    fn get(&self, order_id: &str) -> StoreResult<Option<OrderRecord>>;
    /// Change; `expected` protects against concurrent transitions.
    fn update(&self, o: &OrderRecord, expected: &OrderStatus) -> StoreResult<bool>;
    /// All orders of an account (newest first).
    fn list(&self, sub: &str) -> StoreResult<Vec<OrderRecord>>;
    /// Order for a payment session.
    fn by_payment_ref(&self, payment_ref: &str) -> StoreResult<Option<OrderRecord>>;
}

pub use codes::{
    BatchStats, Claim, CodeBatch, CodeGrant, CodeRecord, PAUSE_AFTER_FAILURES, RedeemStore,
    code_hash,
};

/// How long a stored response is replayed (Postgres, Redis).
pub const IDEMPOTENCY_TTL_SECS: i64 = 86_400;
/// After this time an unfinished reservation counts as orphaned
/// (process crashed) and may be started again (Postgres, Redis).
pub const IDEMPOTENCY_PENDING_SECS: i64 = 120;

/// Outcome of [`IdempotencyStore::begin`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdemBegin {
    /// New: the caller performs the action and stores the result.
    Fresh,
    /// Already done: replay the stored response.
    Replay(StoredResponse),
    /// Same key with a different body.
    Mismatch,
    /// Currently running.
    InProgress,
}

/// Storage for `Idempotency-Key` (spec §3).
pub trait IdempotencyStore: Send + Sync {
    /// Reserves `key` for the request with `request_hash`.
    fn begin(&self, key: &str, request_hash: &str, now: i64) -> StoreResult<IdemBegin>;
    /// Stores the response.
    fn finish(&self, key: &str, resp: &StoredResponse) -> StoreResult<()>;
    /// Releases a reservation (action failed, may be retried).
    fn abort(&self, key: &str) -> StoreResult<()>;
}

/// Reports (spec §10).
pub trait ReportStore: Send + Sync {
    /// New report.
    fn insert(&self, id: &str, req: &ReportRequest, resp: &ReportResponse) -> StoreResult<()>;
    /// Stand.
    fn get(&self, id: &str) -> StoreResult<Option<ReportResponse>>;
    /// Newest reports first (for `admin@1`), at most `limit`.
    fn list(&self, limit: usize) -> StoreResult<Vec<(ReportRequest, ReportResponse)>> {
        let _ = limit;
        Err(StoreError::Backend("listing reports not supported".into()))
    }
    /// Changes the state of a report; `None` if unknown.
    fn update(
        &self,
        id: &str,
        status: fsip_protocol::ReportStatus,
        decision: Option<fsip_protocol::LocalizedText>,
        at: UtcTime,
    ) -> StoreResult<Option<ReportResponse>> {
        let _ = (id, status, decision, at);
        Err(StoreError::Backend("editing reports not supported".into()))
    }
}

/// Reachability of a storage service (readiness check `/readyz`).
pub trait Probe: Send + Sync {
    /// Short test (e.g. `SELECT 1`, `PING`).
    fn ping(&self) -> StoreResult<()>;
}

/// All storages together.
#[derive(Clone)]
pub struct Stores {
    /// Entitlements.
    pub entitlements: Arc<dyn EntitlementStore>,
    /// Keys.
    pub keys: Arc<dyn KeyStore>,
    /// Offers.
    pub offers: Arc<dyn OfferStore>,
    /// Orders.
    pub orders: Arc<dyn OrderStore>,
    /// Codes.
    pub redeem: Arc<dyn RedeemStore>,
    /// Ratings (`feedback@1`).
    pub ratings: Arc<dyn ratings::RatingStore>,
    /// Documents (posts, decisions, notices, devices, areas).
    pub docs: Arc<dyn docs::DocStore>,
    /// Idempotency.
    pub idempotency: Arc<dyn IdempotencyStore>,
    /// Reports.
    pub reports: Arc<dyn ReportStore>,
    /// Seen DPoP `jti` values (replay protection).
    pub replay: Arc<dyn crate::auth::ReplayCache>,
    /// Token buckets of the rate limiting.
    pub rate_limits: Arc<dyn crate::ratelimit::RateLimitStore>,
    /// State of the `admin@1` module (keys, audit log, locks, counters).
    pub admin: Arc<dyn admin::AdminStore>,
    /// Services that must be reachable for readiness (name, check).
    pub probes: Vec<(&'static str, Arc<dyn Probe>)>,
}

impl std::fmt::Debug for Stores {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Stores")
    }
}

impl Stores {
    /// Everything in memory (tests).
    pub fn in_memory() -> Self {
        let m = Arc::new(memory::MemoryStore::default());
        Self {
            entitlements: m.clone(),
            keys: m.clone(),
            offers: m.clone(),
            orders: m.clone(),
            redeem: m.clone(),
            ratings: m.clone(),
            docs: m.clone(),
            idempotency: m.clone(),
            reports: m,
            replay: Arc::new(crate::auth::MemoryReplayCache::default()),
            rate_limits: Arc::new(crate::ratelimit::MemoryRateLimits::default()),
            admin: Arc::new(admin::MemoryAdminStore::default()),
            probes: Vec::new(),
        }
    }

    /// Checks all services; the first error names the service.
    pub fn ready(&self) -> StoreResult<()> {
        for (name, p) in &self.probes {
            p.ping()
                .map_err(|e| StoreError::Backend(format!("{name}: {e}")))?;
        }
        Ok(())
    }

    /// Everything in one SQLite file, including replay protection and rate limiting, so that they
    /// survive a restart and several processes can share them.
    #[cfg(feature = "sqlite")]
    pub fn sqlite(path: &std::path::Path) -> StoreResult<Self> {
        let s = Arc::new(sqlite::SqliteStore::open(path)?);
        let probe: Arc<dyn Probe> = s.clone();
        Ok(Self {
            entitlements: s.clone(),
            keys: s.clone(),
            offers: s.clone(),
            orders: s.clone(),
            redeem: s.clone(),
            ratings: s.clone(),
            docs: s.clone(),
            idempotency: s.clone(),
            reports: s.clone(),
            replay: s.clone(),
            rate_limits: s.clone(),
            admin: s,
            probes: vec![("database", probe)],
        })
    }

    /// Everything in PostgreSQL (multiple instances share the state).
    #[cfg(feature = "postgres")]
    pub fn postgres(url: &str, pool: pool::PoolConfig) -> StoreResult<Self> {
        let s = Arc::new(postgres::PostgresStore::connect(url, pool)?);
        let probe: Arc<dyn Probe> = s.clone();
        Ok(Self {
            entitlements: s.clone(),
            keys: s.clone(),
            offers: s.clone(),
            orders: s.clone(),
            redeem: s.clone(),
            ratings: s.clone(),
            docs: s.clone(),
            idempotency: s.clone(),
            reports: s.clone(),
            replay: s.clone(),
            rate_limits: s.clone(),
            admin: s,
            probes: vec![("database", probe)],
        })
    }

    /// Replaces the short-lived state (replay protection, rate limiting, idempotency)
    /// with Redis; entitlements, orders and keys stay where they are.
    #[cfg(feature = "redis")]
    pub fn with_redis(mut self, state: Arc<redis::RedisState>) -> Self {
        self.replay = state.clone();
        self.rate_limits = state.clone();
        self.idempotency = state.clone();
        self.probes.push(("redis", state));
        self
    }
}

/// How long ended entitlements stay in the list as entries (spec §8: at least 90 days).
pub const ENDED_RETENTION_SECS: i64 = 90 * 86_400;

/// Ends an entitlement in the list and cleans up entries that have been ended for longer than
/// [`ENDED_RETENTION_SECS`]. `true` if something changed.
pub(crate) fn end_entitlement(
    items: &mut Vec<Entitlement>,
    item: &ItemId,
    reason: fsip_protocol::EndedReason,
    at: fsip_protocol::UtcTime,
) -> bool {
    let before = items.len();
    items.retain(|e| {
        e.is_active()
            || e.ended_at
                .is_none_or(|t| at.unix() - t.unix() <= ENDED_RETENTION_SECS)
    });
    let mut changed = items.len() != before;
    if let Some(e) = items.iter_mut().find(|e| &e.item == item && e.is_active()) {
        e.state = Some(fsip_protocol::EntitlementState::Ended);
        e.grant.clear();
        e.ended_reason = Some(reason);
        e.ended_at = Some(at);
        changed = true;
    }
    changed
}

/// Inserts an entitlement into a list (replacing the same item), sorted by item.
pub(crate) fn merge_entitlement(items: &mut Vec<Entitlement>, e: Entitlement) -> bool {
    match items.iter_mut().find(|x| x.item == e.item) {
        Some(existing) if *existing == e => false,
        Some(existing) => {
            *existing = e;
            true
        }
        None => {
            items.push(e);
            items.sort_by(|a, b| a.item.as_str().cmp(b.item.as_str()));
            true
        }
    }
}
