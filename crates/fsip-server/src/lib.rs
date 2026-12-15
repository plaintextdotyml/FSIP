//! # fsip-server
//!
//! Reference server for FSIP (server guide): axum building blocks per profile, "secure by default".
//!
//! * `{me}` routes can only be registered via [`me::MeRouter`], which puts every
//!   route behind the full check: JWT against the issuer's JWKS
//!   (`iss`, `aud` = this server, `exp`), DPoP proof (RFC 9449: `htm`, `htu`,
//!   `iat` window, `jti` replay, `ath`, `cnf.jkt`) or mTLS binding.
//! * Keys are only available via [`keys::release_keys`] (checks `download`,
//!   `release_at`). Key material is wrapped in [`store::Sealed`].
//! * Errors are problem details (RFC 9457) with `fsip_code` ([`error::ApiError`]).
//! * All `POST`s with effects are idempotent ([`idempotency`]); redeeming,
//!   ordering, reports and SSE are rate-limited ([`ratelimit`]).
//! * Data behind traits ([`store`]) with SQLite and in-memory implementations,
//!   payment providers behind [`commerce::payment::PaymentProvider`].
//!
//! ```no_run
//! # async fn demo(server: fsip_server::FsipServer) -> std::io::Result<()> {
//! let listener = tokio::net::TcpListener::bind("127.0.0.1:8080").await?;
//! axum::serve(
//!     listener,
//!     server.router().into_make_service_with_connect_info::<std::net::SocketAddr>(),
//! )
//! .await
//! # }
//! ```
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod admin;
pub mod app;
pub mod auth;
pub mod blob;
pub mod builder;
pub mod clock;
pub mod commerce;
pub mod community;
#[cfg(feature = "conformance")]
pub mod conformance;
pub mod context;
pub mod daemon;
pub mod device;
pub mod entitlements;
pub mod error;
pub mod events;
pub mod feedback;
pub mod health;
pub mod idempotency;
pub mod ids;
pub mod jose;
pub mod keys;
pub mod markets;
pub mod me;
pub mod proxy;
pub mod ratelimit;
pub mod realms;
pub mod reports;
pub mod sdk;
pub mod session;
pub mod spaces;
pub mod startup;
pub mod statics;
pub mod store;
pub mod transport;
pub mod version;

pub use app::{FsipServer, Paths, Profiles};
pub use builder::{AuthSetup, ServerBuilder};
pub use context::Settings;
pub use error::{ApiError, ApiResult};
