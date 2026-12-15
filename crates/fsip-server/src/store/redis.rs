//! Short-lived shared state in Redis (or Valkey): replay protection (DPoP `jti`),
//! rate limiting (token buckets) and idempotency, plus live notices between instances
//! ([`RedisEvents`]). Feature `redis`.
//!
//! Everything runs atomically in the Redis server (`SET NX`, Lua scripts), never as
//! "read, compute in the process, write". Entries expire by themselves (TTL).
//! Persistent data (entitlements, orders, keys) belongs in Postgres.

use std::sync::Arc;
use std::time::Duration;

use zeroize::Zeroizing;

use super::pool::{BlockingPool, Connector, PoolConfig};
use super::{
    IDEMPOTENCY_PENDING_SECS, IDEMPOTENCY_TTL_SECS, IdemBegin, IdempotencyStore, StoreError,
    StoreResult, StoredResponse,
};

fn be(e: redis::RedisError) -> StoreError {
    StoreError::Backend(e.to_string())
}

/// Connection details (the URL may contain a password).
pub struct RedisConnector {
    client: redis::Client,
    timeout: Duration,
}

impl std::fmt::Debug for RedisConnector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RedisConnector(…)")
    }
}

impl RedisConnector {
    fn open(url: &str, timeout: Duration) -> StoreResult<Self> {
        let url = Zeroizing::new(url.to_owned());
        let client = redis::Client::open(url.as_str())
            .map_err(|_| StoreError::Backend("Redis URL invalid".into()))?;
        Ok(Self { client, timeout })
    }
}

impl Connector for RedisConnector {
    type Conn = redis::Connection;

    fn connect(&self) -> StoreResult<redis::Connection> {
        let c = self
            .client
            .get_connection_with_timeout(self.timeout)
            .map_err(be)?;
        c.set_read_timeout(Some(self.timeout)).map_err(be)?;
        c.set_write_timeout(Some(self.timeout)).map_err(be)?;
        Ok(c)
    }
}

/// Atomic token bucket: KEYS[1], ARGV = burst, rate (per ms), now (ms), TTL (ms).
/// Response `{1, 0}` allowed, `{0, wait_s}` limited.
const BUCKET_LUA: &str = r"
local b = redis.call('HMGET', KEYS[1], 't', 'u')
local burst = tonumber(ARGV[1])
local rate = tonumber(ARGV[2])
local now = tonumber(ARGV[3])
local tokens = tonumber(b[1]) or burst
local updated = tonumber(b[2]) or now
local el = now - updated
if el < 0 then el = 0 end
tokens = math.min(burst, tokens + el * rate)
local ok = 0
local wait = 0
if tokens >= 1 then
  tokens = tokens - 1
  ok = 1
else
  wait = math.ceil((1 - tokens) / rate / 1000)
  if wait < 1 then wait = 1 end
end
redis.call('HSET', KEYS[1], 't', tostring(tokens))
redis.call('HSET', KEYS[1], 'u', tostring(now))
redis.call('PEXPIRE', KEYS[1], ARGV[4])
return {ok, wait}
";

/// Idempotency begin: KEYS[1], ARGV = hash, TTL for "running" (s).
/// Response `{0}` new, `{1, response}` replay, `{2}` different body, `{3}` running.
const IDEM_BEGIN_LUA: &str = r"
if redis.call('HSETNX', KEYS[1], 'h', ARGV[1]) == 1 then
  redis.call('EXPIRE', KEYS[1], ARGV[2])
  return {0}
end
if redis.call('HGET', KEYS[1], 'h') ~= ARGV[1] then return {2} end
local r = redis.call('HGET', KEYS[1], 'r')
if not r then return {3} end
return {1, r}
";

/// Replay protection, rate limiting and idempotency in Redis.
#[derive(Debug)]
pub struct RedisState {
    pool: BlockingPool<RedisConnector>,
    prefix: String,
}

impl RedisState {
    /// Connects (`redis://:pass@host:6379/0`). `prefix` separates several stores in
    /// one database (default `fsip:`).
    pub fn connect(url: &str, prefix: &str, pool: PoolConfig) -> StoreResult<Self> {
        let s = Self {
            pool: BlockingPool::new(RedisConnector::open(url, pool.timeout)?, pool)?,
            prefix: prefix.to_owned(),
        };
        s.ping()?;
        Ok(s)
    }

    /// Checks the connection (readiness).
    pub fn ping(&self) -> StoreResult<()> {
        self.pool.run(|c| {
            redis::cmd("PING")
                .query::<String>(c)
                .map(|_| ())
                .map_err(be)
        })
    }

    fn key(&self, kind: &str, k: &str) -> String {
        format!("{}{kind}:{k}", self.prefix)
    }
}

impl super::Probe for RedisState {
    fn ping(&self) -> StoreResult<()> {
        RedisState::ping(self)
    }
}

impl crate::auth::ReplayCache for RedisState {
    fn insert_new(&self, key: &str, expires_unix: i64, now_unix: i64) -> bool {
        let k = self.key("replay", key);
        let ttl = u64::try_from(expires_unix.saturating_sub(now_unix))
            .unwrap_or(0)
            .max(1);
        let res = self.pool.run(move |c| {
            let set: Option<String> = redis::cmd("SET")
                .arg(&k)
                .arg(1)
                .arg("NX")
                .arg("EX")
                .arg(ttl)
                .query(c)
                .map_err(be)?;
            Ok(set.is_some())
        });
        // Storage error: reject (fail closed).
        res.unwrap_or(false)
    }
}

impl crate::ratelimit::RateLimitStore for RedisState {
    fn take(
        &self,
        key: &str,
        limit: crate::ratelimit::Limit,
        now_ms: i64,
    ) -> StoreResult<Result<(), u64>> {
        let k = self.key("rate", key);
        let rate = f64::from(limit.per_minute.max(1)) / 60_000.0;
        let ttl_ms = (f64::from(limit.burst) / rate).ceil() as u64 + 1_000;
        self.pool.run(move |c| {
            let (ok, wait): (i64, i64) = redis::Script::new(BUCKET_LUA)
                .key(&k)
                .arg(limit.burst)
                .arg(rate)
                .arg(now_ms)
                .arg(ttl_ms)
                .invoke(c)
                .map_err(be)?;
            Ok(if ok == 1 {
                Ok(())
            } else {
                Err(u64::try_from(wait).unwrap_or(1).max(1))
            })
        })
    }
}

impl IdempotencyStore for RedisState {
    fn begin(&self, key: &str, request_hash: &str, _now: i64) -> StoreResult<IdemBegin> {
        let k = self.key("idem", key);
        let h = request_hash.to_owned();
        self.pool.run(move |c| {
            let out: Vec<redis::Value> = redis::Script::new(IDEM_BEGIN_LUA)
                .key(&k)
                .arg(&h)
                .arg(IDEMPOTENCY_PENDING_SECS)
                .invoke(c)
                .map_err(be)?;
            let code: i64 = match out.first() {
                Some(v) => redis::from_redis_value(v).map_err(be)?,
                None => return Err(StoreError::Corrupt("idempotency response".into())),
            };
            match code {
                0 => Ok(IdemBegin::Fresh),
                2 => Ok(IdemBegin::Mismatch),
                3 => Ok(IdemBegin::InProgress),
                1 => {
                    let raw: String = match out.get(1) {
                        Some(v) => redis::from_redis_value(v).map_err(be)?,
                        None => return Err(StoreError::Corrupt("idempotency response".into())),
                    };
                    serde_json::from_str(&raw)
                        .map(IdemBegin::Replay)
                        .map_err(|e| StoreError::Corrupt(e.to_string()))
                }
                _ => Err(StoreError::Corrupt("idempotency response".into())),
            }
        })
    }

    fn finish(&self, key: &str, resp: &StoredResponse) -> StoreResult<()> {
        let k = self.key("idem", key);
        let data = serde_json::to_string(resp).map_err(|e| StoreError::Corrupt(e.to_string()))?;
        self.pool.run(move |c| {
            redis::pipe()
                .atomic()
                .cmd("HSET")
                .arg(&k)
                .arg("r")
                .arg(&data)
                .ignore()
                .cmd("EXPIRE")
                .arg(&k)
                .arg(IDEMPOTENCY_TTL_SECS)
                .ignore()
                .query::<()>(c)
                .map_err(be)
        })
    }

    fn abort(&self, key: &str) -> StoreResult<()> {
        let k = self.key("idem", key);
        self.pool
            .run(move |c| redis::cmd("DEL").arg(&k).query::<()>(c).map_err(be))
    }
}

/// Live notices between instances via Redis pub/sub.
///
/// Every instance sends its notices into a channel and delivers those of the others
/// to its own SSE connections. Notices never carry data, only what to
/// reload; if one gets lost, the client catches up on the next sync.
pub struct RedisEvents {
    pool: BlockingPool<RedisConnector>,
    channel: String,
    origin: String,
    url: Zeroizing<String>,
}

impl std::fmt::Debug for RedisEvents {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedisEvents")
            .field("channel", &self.channel)
            .finish_non_exhaustive()
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Wire {
    origin: String,
    sub: Option<String>,
    name: fsip_protocol::EventName,
    data: fsip_protocol::EventData,
}

impl RedisEvents {
    /// New bridge for `channel` (e.g. `fsip:events`).
    pub fn new(url: &str, channel: &str) -> StoreResult<Arc<Self>> {
        let mut origin = [0u8; 8];
        rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut origin);
        Ok(Arc::new(Self {
            pool: BlockingPool::new(
                RedisConnector::open(url, Duration::from_secs(5))?,
                PoolConfig {
                    size: 1,
                    timeout: Duration::from_secs(5),
                },
            )?,
            channel: channel.to_owned(),
            origin: hex::encode(origin),
            url: Zeroizing::new(url.to_owned()),
        }))
    }

    /// Starts receiving (own thread, reconnects after errors) and delivers
    /// foreign notices via `hub`.
    pub fn subscribe(self: &Arc<Self>, hub: std::sync::Weak<crate::context::FsipContext>) {
        let me = self.clone();
        let spawned = std::thread::Builder::new()
            .name("fsip-events".into())
            .spawn(move || {
                loop {
                    if hub.strong_count() == 0 {
                        return;
                    }
                    if let Err(e) = me.receive(&hub) {
                        tracing::warn!(error = %e, "Redis notices: connection lost, retrying in 2 s");
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
            });
        if let Err(e) = spawned {
            tracing::error!(error = %e, "Redis notices: thread not started");
        }
    }

    fn receive(&self, hub: &std::sync::Weak<crate::context::FsipContext>) -> StoreResult<()> {
        let client = redis::Client::open(self.url.as_str()).map_err(be)?;
        let mut conn = client.get_connection().map_err(be)?;
        let mut ps = conn.as_pubsub();
        ps.subscribe(&self.channel).map_err(be)?;
        ps.set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(be)?;
        loop {
            let Some(ctx) = hub.upgrade() else {
                return Ok(());
            };
            drop(ctx);
            let msg = match ps.get_message() {
                Ok(m) => m,
                Err(e) if e.is_timeout() => continue,
                Err(e) => return Err(be(e)),
            };
            let Ok(text) = msg.get_payload::<String>() else {
                continue;
            };
            let Ok(w) = serde_json::from_str::<Wire>(&text) else {
                continue;
            };
            if w.origin == self.origin {
                continue;
            }
            if let Some(ctx) = hub.upgrade() {
                ctx.events.publish_local(w.sub.as_deref(), w.name, w.data);
            }
        }
    }
}

impl crate::events::EventBridge for RedisEvents {
    fn forward(
        &self,
        sub: Option<&str>,
        name: &fsip_protocol::EventName,
        data: &fsip_protocol::EventData,
    ) {
        let w = Wire {
            origin: self.origin.clone(),
            sub: sub.map(str::to_owned),
            name: name.clone(),
            data: data.clone(),
        };
        let Ok(text) = serde_json::to_string(&w) else {
            return;
        };
        let ch = self.channel.clone();
        let r = self.pool.run(move |c| {
            redis::cmd("PUBLISH")
                .arg(&ch)
                .arg(&text)
                .query::<i64>(c)
                .map(|_| ())
                .map_err(be)
        });
        if let Err(e) = r {
            tracing::warn!(error = %e, "Redis notice not sent");
        }
    }
}

/// Tests against a real Redis server; run only if `FSIP_TEST_REDIS_URL`
/// is set (e.g. `redis://127.0.0.1:6390/0`).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::contract;

    fn url() -> Option<String> {
        let u = std::env::var("FSIP_TEST_REDIS_URL").ok();
        if u.is_none() {
            eprintln!("FSIP_TEST_REDIS_URL not set; Redis tests skipped");
        }
        u
    }

    #[test]
    fn redis_keeps_the_guarantees() {
        let Some(url) = url() else { return };
        let a = RedisState::connect(&url, "fsiptest:", PoolConfig::default()).unwrap();
        let b = RedisState::connect(&url, "fsiptest:", PoolConfig::default()).unwrap();
        contract::idempotency(&a);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        // Redis counts time itself: only the rejection, no expiry in the test.
        let jti = format!("{}-jti", contract::prefix());
        assert!(crate::auth::ReplayCache::insert_new(
            &a,
            &jti,
            now + 60,
            now
        ));
        assert!(!crate::auth::ReplayCache::insert_new(
            &a,
            &jti,
            now + 60,
            now
        ));
        contract::rate_limits(&a, now * 1000);
        contract::shared_between_instances((&a, &a), (&b, &b), now);
    }

    #[test]
    fn wrong_address_is_an_error_without_secret() {
        let e = RedisState::connect(
            "redis://:secret@127.0.0.1:1/0",
            "x:",
            PoolConfig {
                size: 1,
                timeout: Duration::from_millis(300),
            },
        )
        .unwrap_err()
        .to_string();
        assert!(!e.contains("secret"), "{e}");
        assert!(RedisState::connect("no-url", "x:", PoolConfig::default()).is_err());
    }
}
