//! Convenient construction of an [`FsipServer`] with secure defaults.

use std::sync::Arc;

use fsip_protocol::ServerId;
use fsip_trust::KeyPair;

use crate::app::{FsipServer, Paths, Profiles};
use crate::auth::jwks::JwksSource;
use crate::auth::{
    Authenticator, ClientCertBinding, DpopVerifier, DpopWindow, NoMtls, ReplayCache,
    TokenIntrospector, TokenSource, TokenValidator,
};
use crate::blob::BlobConfig;
use crate::clock::SharedClock;
use crate::commerce::payment::{FakePayments, NoPayments, PaymentProvider};
use crate::context::{FsipContext, Secrets, Settings};
use crate::events::EventHub;
use crate::health::{DefaultHealth, HealthProbe};
use crate::jose::JwsSigner;
use crate::ratelimit::{Limits, RateLimiter};
use crate::statics::{StaticConfig, StaticSource};
use crate::store::Stores;
use crate::transport::{TransportError, TransportMode};

/// Construction errors.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    /// Sign-in misconfigured.
    #[error("sign-in: {0}")]
    Auth(#[from] crate::auth::AuthError),
    /// Keys.
    #[error("keys: {0}")]
    Key(#[from] crate::jose::JoseError),
    /// Transport (TLS requirement).
    #[error("Transport: {0}")]
    Transport(#[from] TransportError),
    /// Published directory does not match the configuration.
    #[error("startup check: {0}")]
    Startup(#[from] crate::startup::StartupError),
}

/// Required sign-in details.
pub struct AuthSetup {
    /// `iss` of the authorization server.
    pub issuer: String,
    /// Allowed `aud` values (at least the server's base URL, RFC 8707).
    pub audiences: Vec<String>,
    /// Source of token authenticity: JWKS or introspection.
    pub source: TokenSource,
}

impl AuthSetup {
    /// JWT tokens, verified against the issuer's JWKS.
    pub fn jwks(
        issuer: impl Into<String>,
        audiences: Vec<String>,
        jwks: Arc<dyn JwksSource>,
    ) -> Self {
        Self {
            issuer: issuer.into(),
            audiences,
            source: TokenSource::Jwks(jwks),
        }
    }

    /// Opaque tokens, verified via introspection (RFC 7662).
    pub fn introspection(
        issuer: impl Into<String>,
        audiences: Vec<String>,
        introspector: Arc<dyn TokenIntrospector>,
    ) -> Self {
        Self {
            issuer: issuer.into(),
            audiences,
            source: TokenSource::Introspection(introspector),
        }
    }
}

impl std::fmt::Debug for AuthSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthSetup")
            .field("issuer", &self.issuer)
            .field("audiences", &self.audiences)
            .finish_non_exhaustive()
    }
}

/// Builder for a server.
pub struct ServerBuilder {
    settings: Settings,
    server_id: ServerId,
    entitlements_key: KeyPair,
    auth: AuthSetup,
    stores: Stores,
    clock: SharedClock,
    payments: Arc<dyn PaymentProvider>,
    fake: Option<Arc<FakePayments>>,
    mtls: Arc<dyn ClientCertBinding>,
    replay: Option<Arc<dyn ReplayCache>>,
    dpop_window: DpopWindow,
    limits: Limits,
    profiles: Profiles,
    paths: Paths,
    statics: Option<StaticSource>,
    transport: TransportMode,
    chunk_grant_seed: [u8; 32],
    rollout_secret: Vec<u8>,
    health: Option<Arc<dyn HealthProbe>>,
    bridge: Option<Arc<dyn crate::events::EventBridge>>,
}

impl std::fmt::Debug for ServerBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerBuilder")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

fn random32() -> [u8; 32] {
    let mut b = [0u8; 32];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    b
}

impl ServerBuilder {
    /// Like [`Self::build`], but also checks server ID and `entitlements` key against the
    /// published root files for a custom storage ([`crate::blob::BlobStore`]).
    /// The recommended way for custom storage.
    pub async fn build_checked(self) -> Result<FsipServer, BuildError> {
        if let Some(StaticSource::Blobs(cfg)) = &self.statics {
            crate::startup::check_blob_roots(
                cfg.store.as_ref(),
                &self.paths.public,
                &self.server_id,
                &self.entitlements_key,
                self.profiles.entitlements,
            )
            .await?;
        }
        self.build()
    }

    /// Required parts: settings, server ID, `entitlements` role key, sign-in.
    pub fn new(
        settings: Settings,
        server_id: ServerId,
        entitlements_key: KeyPair,
        auth: AuthSetup,
    ) -> Self {
        Self {
            settings,
            server_id,
            entitlements_key,
            auth,
            stores: Stores::in_memory(),
            clock: crate::clock::system(),
            payments: Arc::new(NoPayments),
            fake: None,
            mtls: Arc::new(NoMtls),
            replay: None,
            dpop_window: DpopWindow::default(),
            limits: Limits::default(),
            profiles: Profiles::default(),
            paths: Paths::default(),
            statics: None,
            transport: TransportMode::Tls,
            chunk_grant_seed: random32(),
            rollout_secret: random32().to_vec(),
            health: None,
            bridge: None,
        }
    }

    /// Storage.
    pub fn stores(mut self, s: Stores) -> Self {
        self.stores = s;
        self
    }

    /// Clock.
    pub fn clock(mut self, c: SharedClock) -> Self {
        self.clock = c;
        self
    }

    /// Payment provider.
    pub fn payments(mut self, p: Arc<dyn PaymentProvider>) -> Self {
        self.payments = p;
        self
    }

    /// Fake provider incl. payment page.
    pub fn fake_payments(mut self, secret: Vec<u8>) -> Self {
        let f = Arc::new(FakePayments::new(&self.settings.public_url, secret));
        self.payments = f.clone();
        self.fake = Some(f);
        self
    }

    /// mTLS binding.
    pub fn mtls(mut self, m: Arc<dyn ClientCertBinding>) -> Self {
        self.mtls = m;
        self
    }

    /// Custom replay cache (default: the one from [`Stores::replay`]).
    pub fn replay_cache(mut self, r: Arc<dyn ReplayCache>) -> Self {
        self.replay = Some(r);
        self
    }

    /// Time window for DPoP. Limited to at most 300 s age and 60 s lead.
    pub fn dpop_window(mut self, w: DpopWindow) -> Self {
        self.dpop_window = w.clamped();
        self
    }

    /// Development mode: allows `http://` for `localhost`/`127.0.0.1`/`[::1]`
    /// and warns loudly at startup. Other addresses still require HTTPS.
    pub fn development_mode(mut self) -> Self {
        self.transport = TransportMode::Development;
        self
    }

    /// Sets the transport mode explicitly.
    pub fn transport(mut self, mode: TransportMode) -> Self {
        self.transport = mode;
        self
    }

    /// Limits.
    pub fn limits(mut self, l: Limits) -> Self {
        self.limits = l;
        self
    }

    /// Profile.
    pub fn profiles(mut self, p: Profiles) -> Self {
        self.profiles = p;
        self
    }

    /// Base URLs.
    pub fn paths(mut self, p: Paths) -> Self {
        self.paths = p;
        self
    }

    /// Static directory.
    pub fn statics(mut self, s: StaticConfig) -> Self {
        self.statics = Some(StaticSource::Dir(s));
        self
    }

    /// Static delivery from a custom storage.
    pub fn blob_store(mut self, b: BlobConfig) -> Self {
        self.statics = Some(StaticSource::Blobs(b));
        self
    }

    /// Fixed key for chunk access grants (otherwise random per start).
    pub fn chunk_grant_seed(mut self, seed: [u8; 32]) -> Self {
        self.chunk_grant_seed = seed;
        self
    }

    /// Fixed secret for `rollout_seed` (otherwise random per start).
    pub fn rollout_secret(mut self, s: Vec<u8>) -> Self {
        self.rollout_secret = s;
        self
    }

    /// Forward live notices to other instances (multiple instances).
    pub fn event_bridge(mut self, b: Arc<dyn crate::events::EventBridge>) -> Self {
        self.bridge = Some(b);
        self
    }

    /// Custom health check.
    pub fn health(mut self, h: Arc<dyn HealthProbe>) -> Self {
        self.health = Some(h);
        self
    }

    /// Builds the server.
    ///
    /// Aborts with [`BuildError`] if a requirement is violated: `public_url` without
    /// HTTPS (except development mode for localhost), sign-in without issuer/audience,
    /// server ID or `entitlements` key do not match the published directory.
    ///
    /// With a [`crate::blob::BlobStore`] as the source, only
    /// [`Self::build_checked`] checks the root files (the storage is asynchronous).
    pub fn build(self) -> Result<FsipServer, BuildError> {
        let settings = self.settings.sanitized();
        if crate::transport::check_public_url(&settings.public_url, self.transport)? {
            crate::transport::warn_development(&settings.public_url);
        }
        if let Some(StaticSource::Dir(cfg)) = &self.statics {
            crate::startup::check_published_root(
                &cfg.root.join(self.paths.public.trim_start_matches('/')),
                &self.server_id,
                &self.entitlements_key,
                self.profiles.entitlements,
            )?;
        }
        let tokens =
            TokenValidator::with_source(self.auth.issuer, self.auth.audiences, self.auth.source)?;
        let replay = self.replay.unwrap_or_else(|| self.stores.replay.clone());
        let auth = Authenticator::new(
            tokens,
            DpopVerifier::new(replay, self.dpop_window.clamped()),
            self.mtls,
            &settings.public_url,
            self.clock.clone(),
        )?;
        let grant_key = JwsSigner::ed25519_from_seed(&self.chunk_grant_seed)?;
        let health = self.health.unwrap_or_else(|| {
            Arc::new(DefaultHealth {
                commerce: self.profiles.commerce,
            })
        });
        let limiter = RateLimiter::with_store(self.limits, self.stores.rate_limits.clone());
        let ctx = Arc::new(FsipContext {
            server_id: self.server_id,
            secrets: Secrets {
                entitlements_key: self.entitlements_key,
                chunk_grant_key: grant_key,
                rollout_secret: zeroize::Zeroizing::new(self.rollout_secret),
            },
            stores: self.stores,
            clock: self.clock,
            events: EventHub::with_bridge(self.bridge),
            limiter,
            payments: self.payments,
            health,
            settings,
            storage: Arc::default(),
            markets: crate::markets::MarketGate::default(),
            feedback: crate::feedback::FeedbackGate::default(),
        });
        Ok(FsipServer {
            ctx,
            auth: Arc::new(auth),
            profiles: self.profiles,
            paths: self.paths,
            statics: self.statics,
            fake_payments: self.fake,
        })
    }
}
