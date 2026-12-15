//! `[state]`: where the state lives: SQLite (one machine), Postgres and/or Redis
//! (multiple instances).

use std::path::PathBuf;
use std::sync::Arc;

use serde::Deserialize;

use super::{ConfigError, invalid};
use crate::events::EventBridge;
use crate::store::Stores;

/// Persistent storage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// SQLite file from `database` (default, single server).
    #[default]
    Sqlite,
    /// In memory only (tests, demos).
    Memory,
    /// PostgreSQL (multiple instances).
    Postgres,
}

/// `[state]`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateConfig {
    /// Persistent storage.
    #[serde(default)]
    pub backend: Backend,
    /// Postgres URL (usually contains a password; prefer `postgres_url_file`).
    pub postgres_url: Option<String>,
    /// File with the Postgres URL (Docker/Kubernetes secret).
    pub postgres_url_file: Option<PathBuf>,
    /// Redis URL for short-lived state (replay protection, rate limiting,
    /// idempotency) and live notices between instances.
    pub redis_url: Option<String>,
    /// File with the Redis URL.
    pub redis_url_file: Option<PathBuf>,
    /// Prefix of the Redis keys (several stores in one Redis database).
    pub redis_prefix: Option<String>,
    /// Connections per instance (Postgres and Redis each with their own pool).
    pub pool_size: Option<usize>,
}

/// Finished state plus an optional bridge for live notices.
pub struct BuiltState {
    /// Storage.
    pub stores: Stores,
    /// Live notices to other instances.
    pub bridge: Option<Arc<dyn EventBridge>>,
    /// Start receiving notices as soon as the server is up.
    #[cfg(feature = "redis")]
    pub events: Option<Arc<crate::store::redis::RedisEvents>>,
}

impl std::fmt::Debug for BuiltState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuiltState")
            .field("bridge", &self.bridge.is_some())
            .finish_non_exhaustive()
    }
}

impl StateConfig {
    /// Is there shared state for multiple instances?
    pub fn is_shared(&self) -> bool {
        self.backend == Backend::Postgres
    }

    /// Is Redis configured?
    pub fn has_redis(&self) -> bool {
        self.redis_url.is_some() || self.redis_url_file.is_some()
    }

    #[cfg(any(feature = "postgres", feature = "redis"))]
    fn pool(&self) -> crate::store::pool::PoolConfig {
        let mut p = crate::store::pool::PoolConfig::default();
        if let Some(n) = self.pool_size {
            p.size = n.clamp(1, 256);
        }
        p
    }

    /// Builds the storage. `database` is the SQLite path (or `:memory:`).
    pub fn build(&self, database: &str) -> Result<BuiltState, ConfigError> {
        let stores = match self.backend {
            Backend::Memory => Stores::in_memory(),
            Backend::Sqlite if database == ":memory:" => Stores::in_memory(),
            Backend::Sqlite => sqlite(database)?,
            Backend::Postgres => self.postgres()?,
        };
        self.with_redis(stores)
    }

    #[cfg(feature = "postgres")]
    fn postgres(&self) -> Result<Stores, ConfigError> {
        let url = super::secret::secret(
            self.postgres_url.as_deref(),
            self.postgres_url_file.as_deref(),
        )?
        .ok_or_else(|| invalid("state.backend = \"postgres\" needs postgres_url_file"))?;
        Ok(Stores::postgres(&url, self.pool())?)
    }

    #[cfg(not(feature = "postgres"))]
    fn postgres(&self) -> Result<Stores, ConfigError> {
        Err(invalid(
            "state.backend = \"postgres\": this program was built without feature postgres",
        ))
    }

    #[cfg(feature = "redis")]
    fn with_redis(&self, stores: Stores) -> Result<BuiltState, ConfigError> {
        let Some(url) =
            super::secret::secret(self.redis_url.as_deref(), self.redis_url_file.as_deref())?
        else {
            return Ok(BuiltState {
                stores,
                bridge: None,
                events: None,
            });
        };
        let prefix = self.redis_prefix.as_deref().unwrap_or("fsip:");
        let state = crate::store::redis::RedisState::connect(&url, prefix, self.pool())?;
        let events = crate::store::redis::RedisEvents::new(&url, &format!("{prefix}events"))?;
        let bridge: Arc<dyn EventBridge> = events.clone();
        Ok(BuiltState {
            stores: stores.with_redis(Arc::new(state)),
            bridge: Some(bridge),
            events: Some(events),
        })
    }

    #[cfg(not(feature = "redis"))]
    fn with_redis(&self, stores: Stores) -> Result<BuiltState, ConfigError> {
        if self.has_redis() {
            return Err(invalid(
                "state.redis_url: this program was built without feature redis",
            ));
        }
        Ok(BuiltState {
            stores,
            bridge: None,
        })
    }
}

#[cfg(feature = "sqlite")]
fn sqlite(path: &str) -> Result<Stores, ConfigError> {
    Ok(Stores::sqlite(std::path::Path::new(path))?)
}

#[cfg(not(feature = "sqlite"))]
fn sqlite(_: &str) -> Result<Stores, ConfigError> {
    Err(invalid("SQLite needs feature sqlite"))
}
