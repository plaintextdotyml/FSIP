//! # Server SDK
//!
//! Entry point for custom FSIP servers. Everything replaceable is a trait, everything
//! security-relevant is built in:
//!
//! | Interface | Trait | included |
//! | --- | --- | --- |
//! | Files from `fsip publish` | [`BlobStore`] | directory ([`StaticConfig`]), [`MemoryBlobStore`], S3 (feature `s3`) |
//! | State: replay protection | [`ReplayCache`] | memory, SQLite, Postgres, Redis |
//! | State: rate limiting | [`RateLimitStore`] | memory, SQLite, Postgres, Redis |
//! | State: idempotency | [`IdempotencyStore`] | memory, SQLite, Postgres, Redis |
//! | Live notices between instances | [`EventBridge`] | Redis |
//! | Authorization Server | [`JwksSource`], [`TokenIntrospector`] | [`StaticJwks`], `HttpJwks`, `HttpIntrospection` |
//! | Entitlements and keys | [`EntitlementStore`], [`KeyStore`], [`RedeemStore`] | memory, SQLite, Postgres |
//! | Payments | [`PaymentProvider`] | `NoPayments`, `FakePayments` |
//! | Reports | [`ReportStore`] | memory, SQLite |
//!
//! Sessions are held by the authorization server; the FSIP server derives `{me}/session`
//! statelessly from the verified token and stores no sessions of its own.
//!
//! **Cannot be turned off:** DPoP verification (RFC 9449 incl. `jti` replay), binding
//! `cnf.jkt`/`cnf.x5t#S256`, `iss`/`aud`/`exp` (also with introspection), HTTPS requirement
//! (except an explicit development mode for localhost), rate limits with safe
//! defaults (can only be tightened, loosened by at most a factor of 10), problem details,
//! signed entitlements heads and key files, path and file kind rules of the
//! static delivery.
//!
//! ## Type states
//!
//! [`SdkBuilder`] allows `build()` only once address, identity and sign-in
//! are set. If a required value is missing, the code does not compile:
//!
//! ```compile_fail
//! # fn demo(id: fsip_protocol::ServerId, key: fsip_trust::KeyPair) {
//! use fsip_server::sdk::SdkBuilder;
//! // Sign-in missing: `build` does not exist in this state.
//! let _ = SdkBuilder::new()
//!     .public_url("https://store.example")
//!     .identity(id, key)
//!     .build();
//! # }
//! ```
//!
//! Content errors (no HTTPS, key not in the root …) are reported by `build()`
//! as a [`BuildError`] with a clear message:
//!
//! ```
//! # use std::sync::Arc;
//! use fsip_server::sdk::*;
//! # let key = fsip_trust::KeyPair::generate();
//! # let id = fsip_protocol::ServerId(fsip_protocol::Sha256Hash::of(b"root"));
//! let jwks = Arc::new(StaticJwks(fsip_server::jose::JwkSet { keys: vec![] }));
//! let err = SdkBuilder::new()
//!     .public_url("http://store.example")
//!     .identity(id, key)
//!     .auth(AuthSetup::jwks("https://idp.example", vec!["https://store.example".into()], jwks))
//!     .build()
//!     .unwrap_err();
//! assert!(err.to_string().contains("HTTPS"));
//! ```

use std::sync::Arc;

use fsip_protocol::ServerId;
use fsip_trust::KeyPair;

pub use crate::app::{FsipServer, Paths, Profiles};
pub use crate::auth::jwks::{ChainedJwks, JwksSource, StaticJwks};
pub use crate::auth::{
    Authenticated, ClientCertBinding, DpopWindow, MemoryReplayCache, NoMtls, Principal,
    ReplayCache, TokenIntrospector, TokenSource,
};
#[cfg(feature = "jwks-http")]
pub use crate::auth::{introspect::HttpIntrospection, jwks::HttpJwks};
#[cfg(feature = "s3")]
pub use crate::blob::s3::{S3BlobStore, S3Config, S3Mode};
pub use crate::blob::{
    BlobConfig, BlobFuture, BlobPath, BlobReply, BlobRequest, BlobStore, ByteRange, FetchFuture,
    MemoryBlobStore,
};
pub use crate::builder::{AuthSetup, BuildError, ServerBuilder};
pub use crate::commerce::payment::{FakePayments, NoPayments, PaymentProvider};
pub use crate::context::Settings;
pub use crate::error::{ApiError, ApiResult};
pub use crate::events::EventBridge;
pub use crate::health::HealthProbe;
pub use crate::proxy::TrustedProxies;
pub use crate::ratelimit::{Limit, Limits, MemoryRateLimits, RateLimitStore, Scope};
pub use crate::statics::StaticConfig;
#[cfg(feature = "postgres")]
pub use crate::store::postgres::PostgresStore;
#[cfg(feature = "redis")]
pub use crate::store::redis::{RedisEvents, RedisState};
#[cfg(feature = "sqlite")]
pub use crate::store::sqlite::SqliteStore;
pub use crate::store::{
    EntitlementStore, IdempotencyStore, KeyStore, OfferStore, OrderStore, Probe, RedeemStore,
    ReportStore, StoreError, StoreResult, Stores,
};
pub use crate::transport::TransportMode;

/// State "not set yet".
#[derive(Debug, Default, Clone, Copy)]
pub struct Missing;

/// State "set".
#[derive(Debug)]
pub struct Have<T>(T);

type Step = Box<dyn FnOnce(ServerBuilder) -> ServerBuilder + Send>;

/// Builder with type states: `U` address, `I` identity, `A` sign-in.
pub struct SdkBuilder<U, I, A> {
    url: U,
    identity: I,
    auth: A,
    steps: Vec<Step>,
}

impl<U, I, A> std::fmt::Debug for SdkBuilder<U, I, A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SdkBuilder")
            .field("steps", &self.steps.len())
            .finish_non_exhaustive()
    }
}

impl Default for SdkBuilder<Missing, Missing, Missing> {
    fn default() -> Self {
        Self::new()
    }
}

impl SdkBuilder<Missing, Missing, Missing> {
    /// Empty builder.
    pub fn new() -> Self {
        Self {
            url: Missing,
            identity: Missing,
            auth: Missing,
            steps: Vec::new(),
        }
    }
}

impl<I, A> SdkBuilder<Missing, I, A> {
    /// Public base URL (`https://…`); settings with safe defaults.
    pub fn public_url(self, url: impl Into<String>) -> SdkBuilder<Have<Settings>, I, A> {
        self.settings(Settings::new(url))
    }

    /// Custom settings (clamped to the spec's ranges when building).
    pub fn settings(self, s: Settings) -> SdkBuilder<Have<Settings>, I, A> {
        SdkBuilder {
            url: Have(s),
            identity: self.identity,
            auth: self.auth,
            steps: self.steps,
        }
    }
}

impl<U, A> SdkBuilder<U, Missing, A> {
    /// Server ID and key of the `entitlements` role (signs heads and key files).
    pub fn identity(
        self,
        server_id: ServerId,
        entitlements_key: KeyPair,
    ) -> SdkBuilder<U, Have<(ServerId, KeyPair)>, A> {
        SdkBuilder {
            url: self.url,
            identity: Have((server_id, entitlements_key)),
            auth: self.auth,
            steps: self.steps,
        }
    }
}

impl<U, I> SdkBuilder<U, I, Missing> {
    /// Sign-in: issuer, audiences and the source of token authenticity.
    pub fn auth(self, auth: AuthSetup) -> SdkBuilder<U, I, Have<AuthSetup>> {
        SdkBuilder {
            url: self.url,
            identity: self.identity,
            auth: Have(auth),
            steps: self.steps,
        }
    }
}

impl<U, I, A> SdkBuilder<U, I, A> {
    /// Any further setting on the [`ServerBuilder`].
    pub fn configure(
        mut self,
        f: impl FnOnce(ServerBuilder) -> ServerBuilder + Send + 'static,
    ) -> Self {
        self.steps.push(Box::new(f));
        self
    }

    /// Storage for entitlements, keys, orders and state.
    pub fn stores(self, s: Stores) -> Self {
        self.configure(move |b| b.stores(s))
    }

    /// Static delivery from a custom storage.
    pub fn blob_store(
        self,
        store: Arc<dyn BlobStore>,
        chunks_path: impl Into<String>,
        require_chunk_grant: bool,
    ) -> Self {
        let cfg = BlobConfig {
            store,
            chunks_path: chunks_path.into(),
            require_chunk_grant,
        };
        self.configure(move |b| b.blob_store(cfg))
    }

    /// Static delivery from a directory.
    pub fn static_dir(self, cfg: StaticConfig) -> Self {
        self.configure(move |b| b.statics(cfg))
    }

    /// Payment provider.
    pub fn payments(self, p: Arc<dyn PaymentProvider>) -> Self {
        self.configure(move |b| b.payments(p))
    }

    /// Profile.
    pub fn profiles(self, p: Profiles) -> Self {
        self.configure(move |b| b.profiles(p))
    }

    /// Base URLs.
    pub fn paths(self, p: Paths) -> Self {
        self.configure(move |b| b.paths(p))
    }

    /// Rate limits (changeable only within safe ranges).
    pub fn limits(self, l: Limits) -> Self {
        self.configure(move |b| b.limits(l))
    }

    /// Development mode (http only for localhost, loud warning).
    pub fn development_mode(self) -> Self {
        self.configure(ServerBuilder::development_mode)
    }
}

impl SdkBuilder<Have<Settings>, Have<(ServerId, KeyPair)>, Have<AuthSetup>> {
    fn into_builder(self) -> ServerBuilder {
        let (id, key) = self.identity.0;
        let mut b = ServerBuilder::new(self.url.0, id, key, self.auth.0);
        for step in self.steps {
            b = step(b);
        }
        b
    }

    /// Builds the server. Only available when all required parts are set.
    pub fn build(self) -> Result<FsipServer, BuildError> {
        self.into_builder().build()
    }

    /// Builds the server and also checks the root files for a custom storage
    /// (server ID, `entitlements` key). Recommended with [`BlobStore`].
    pub async fn build_checked(self) -> Result<FsipServer, BuildError> {
        self.into_builder().build_checked().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth() -> AuthSetup {
        AuthSetup::jwks(
            "https://idp.example",
            vec!["https://store.example".into()],
            Arc::new(StaticJwks(crate::jose::JwkSet { keys: vec![] })),
        )
    }

    fn id() -> ServerId {
        ServerId(fsip_protocol::Sha256Hash::of(b"r"))
    }

    #[test]
    fn https_builds_http_only_in_development_mode() {
        let ok = SdkBuilder::new()
            .public_url("https://store.example")
            .identity(id(), KeyPair::generate())
            .auth(auth())
            .build();
        assert!(ok.is_ok());
        let err = SdkBuilder::new()
            .public_url("http://127.0.0.1:1")
            .identity(id(), KeyPair::generate())
            .auth(auth())
            .build();
        assert!(matches!(err, Err(BuildError::Transport(_))));
        let dev = SdkBuilder::new()
            .development_mode()
            .public_url("http://127.0.0.1:1")
            .identity(id(), KeyPair::generate())
            .auth(auth())
            .build();
        assert!(dev.is_ok());
    }

    #[test]
    fn empty_sign_in_aborts() {
        let err = SdkBuilder::new()
            .public_url("https://store.example")
            .identity(id(), KeyPair::generate())
            .auth(AuthSetup::jwks(
                "https://idp.example",
                vec![],
                Arc::new(StaticJwks(crate::jose::JwkSet { keys: vec![] })),
            ))
            .build();
        assert!(matches!(err, Err(BuildError::Auth(_))));
    }
}
