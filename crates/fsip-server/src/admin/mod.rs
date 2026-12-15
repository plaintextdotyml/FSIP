//! Module `admin@1` (spec §14): administration via signed requests.
//!
//! Principle: **signing happens at the operator.** The server only gets fully
//! signed files, checks them like a client ([`publish`]) and makes them visible
//! atomically. It holds at most online keys (`timestamp`, optionally `snapshot`,
//! [`renew`]), never `root`, `targets` or publisher keys.
//!
//! | Module | Contents |
//! | --- | --- |
//! | [`auth`] | signed requests, time window, replay via the shared state, roles, IP list, rate limiting, audit log |
//! | [`blobs`] | writing to a directory, object storage or memory; `blobs/missing`, `PUT blobs/…` |
//! | [`publish`] | checking (inspector), rollback protection, scope of the `publisher` role, atomic publishing |
//! | [`manage`] | pairing, keys, audit log, statistics, entitlements, redeem codes, reports, offers |
//! | [`renew`] | automatic renewal of the timestamp (and snapshot) with online keys |
//!
//! The base URL `{admin}` never appears in the server manifest; `fsip-serverd` offers it
//! on its own port or under a freely chosen path.

pub mod auth;
pub mod blobs;
pub mod manage;
pub mod moderation;
pub mod publish;
pub mod renew;

use std::sync::Arc;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderValue, header};
use axum::routing::{get, post, put};
use fsip_trust::KeyPair;

use crate::blob::BlobStore;
use crate::context::Ctx;
use crate::proxy::TrustedProxies;
pub use blobs::{BlobWriter, DirBlobs};

/// Largest file under `{chunks}` and `assets` (default 64 MiB).
pub const DEFAULT_MAX_BLOB: u64 = 64 * 1024 * 1024;
/// Largest metadata file (default 8 MiB).
pub const DEFAULT_MAX_META: u64 = 8 * 1024 * 1024;
/// Maximum number of paths per `blobs/missing`.
pub const MAX_BATCH: usize = 10_000;
/// Body of all requests except uploads.
pub const MAX_JSON_BODY: usize = 64 * 1024;
/// Body of `publish` (root versions, manifest, timestamp).
pub const MAX_PUBLISH_BODY: usize = 4 * 1024 * 1024;

/// Settings.
pub struct AdminConfig {
    /// `{pub}` relative, without slashes (`fsip/pub`).
    pub pub_dir: String,
    /// `{chunks}` relative (`fsip/chunks`).
    pub chunks_dir: String,
    /// `{realms}` relative, if `realms@1` is on (the `members` tree can be uploaded).
    pub realms_dir: Option<String>,
    /// Largest file under `{chunks}`/`assets`.
    pub max_blob: u64,
    /// Largest metadata file.
    pub max_meta: u64,
    /// Allowed address ranges (empty = all).
    pub allow: TrustedProxies,
    /// Online key `timestamp` (signs only if it is in the root).
    pub timestamp_key: Option<KeyPair>,
    /// Online key `snapshot` (renewal only).
    pub snapshot_key: Option<KeyPair>,
    /// The server renews the timestamp and area pointers itself (`admin.renew`,
    /// background task running); `GET {admin}/info` reports it as `renews_areas`.
    pub renew: bool,
    /// Validity of a timestamp signed by the server in seconds (default 1 day).
    pub timestamp_secs: i64,
    /// Validity of a snapshot root renewed by the server (default 7 days).
    pub snapshot_secs: i64,
    /// Runtime details of the program for `GET {admin}/status` (otherwise only the version).
    pub runtime: Option<Arc<dyn RuntimeProbe>>,
    /// Store folder (`static_dir`), if the files are in a folder.
    pub store_dir: Option<std::path::PathBuf>,
    /// Data folder (database).
    pub data_dir: Option<std::path::PathBuf>,
}

/// Provides runtime details of the server program (version, uptime, memory, recent
/// errors) for `GET {admin}/status`. The program (e.g. `fsip-serverd`) provides them;
/// the library only knows its own version.
pub trait RuntimeProbe: Send + Sync {
    /// Current state.
    fn status(&self) -> fsip_admin::proto::RuntimeStatus;
}

impl std::fmt::Debug for AdminConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdminConfig")
            .field("pub_dir", &self.pub_dir)
            .field("chunks_dir", &self.chunks_dir)
            .field(
                "timestamp_key",
                &self.timestamp_key.as_ref().map(KeyPair::key_id),
            )
            .field(
                "snapshot_key",
                &self.snapshot_key.as_ref().map(KeyPair::key_id),
            )
            .finish_non_exhaustive()
    }
}

impl AdminConfig {
    /// Defaults for the server's base URLs.
    pub fn new(pub_base: &str, chunks_base: &str) -> Self {
        Self {
            pub_dir: pub_base.trim_matches('/').to_owned(),
            chunks_dir: chunks_base.trim_matches('/').to_owned(),
            realms_dir: None,
            max_blob: DEFAULT_MAX_BLOB,
            max_meta: DEFAULT_MAX_META,
            allow: TrustedProxies::none(),
            timestamp_key: None,
            snapshot_key: None,
            renew: false,
            timestamp_secs: 86_400,
            snapshot_secs: 7 * 86_400,
            runtime: None,
            store_dir: None,
            data_dir: None,
        }
    }
}

/// State of the administration.
pub struct AdminState {
    /// Server context (storage, clock, live notices, settings).
    pub ctx: Ctx,
    /// Settings.
    pub cfg: AdminConfig,
    /// Reading the served files.
    pub read: Arc<dyn BlobStore>,
    /// Writing.
    pub write: Arc<dyn BlobWriter>,
    /// ID of this instance for locks.
    pub holder: String,
}

impl std::fmt::Debug for AdminState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdminState")
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

/// Shared state.
pub type Admin = Arc<AdminState>;

impl AdminState {
    /// New state.
    pub fn new(
        ctx: Ctx,
        cfg: AdminConfig,
        read: Arc<dyn BlobStore>,
        write: Arc<dyn BlobWriter>,
    ) -> Admin {
        Arc::new(Self {
            ctx,
            cfg,
            read,
            write,
            holder: crate::store::admin::random_instance(),
        })
    }
}

/// Router for `{admin}` (relative paths: `/hello`, `/info`, …). Serve with
/// `into_make_service_with_connect_info::<SocketAddr>()`.
pub fn router(state: Admin) -> Router {
    let small = DefaultBodyLimit::max(MAX_JSON_BODY);
    let blob_limit = usize::try_from(state.cfg.max_blob.max(state.cfg.max_meta))
        .unwrap_or(usize::MAX)
        .saturating_add(1);
    Router::new()
        .route("/hello", get(manage::hello))
        .route("/pair", post(manage::pair).layer(small))
        .route("/info", get(manage::info))
        .route(
            "/blobs/missing",
            post(blobs::missing).layer(DefaultBodyLimit::max(4 * 1024 * 1024)),
        )
        .route(
            "/blobs/{*path}",
            put(blobs::put_blob).layer(DefaultBodyLimit::max(blob_limit)),
        )
        .route(
            "/publish",
            post(publish::post_publish).layer(DefaultBodyLimit::max(MAX_PUBLISH_BODY)),
        )
        .route(
            "/keys",
            get(manage::list_keys).post(manage::add_key).layer(small),
        )
        .route("/keys/{id}", axum::routing::delete(manage::remove_key))
        .route("/pairing-codes", post(manage::pairing_code).layer(small))
        .route("/audit", get(manage::audit_log))
        .route("/stats", get(manage::stats))
        .route("/status", get(manage::status))
        .route("/entitlements/{sub}", get(manage::entitlements))
        .route(
            "/entitlements/{sub}/{item}",
            put(manage::grant).delete(manage::revoke).layer(small),
        )
        .route(
            "/redeem-codes",
            get(manage::redeem_batches)
                .post(manage::redeem_codes)
                .layer(small),
        )
        .route(
            "/redeem-codes/{id}/revoke",
            post(manage::redeem_revoke).layer(small),
        )
        .route("/reports", get(manage::reports))
        .route("/reports/{id}", post(manage::update_report).layer(small))
        .route("/offers/{id}", put(manage::put_offer).layer(small))
        .route("/feedback", get(moderation::queue))
        .route("/feedback/stats", get(moderation::stats))
        .route("/feedback/appeals", get(moderation::appeals))
        .route("/feedback/duties", post(moderation::duties).layer(small))
        .route(
            "/feedback/appeals/{id}",
            post(moderation::resolve).layer(small),
        )
        .route(
            "/feedback/{id}/decision",
            post(moderation::decision).layer(small),
        )
        .route("/feedback/{id}/keep", post(moderation::keep).layer(small))
        .route(
            "/feedback/{id}/reply",
            post(moderation::publisher_reply).layer(small),
        )
        .route("/spaces/{id}", get(moderation::space_info))
        .route(
            "/spaces/{id}/keys",
            put(moderation::put_space_keys).layer(small),
        )
        .route(
            "/markets/acknowledge",
            post(manage::acknowledge_market).layer(small),
        )
        .fallback(|| async { crate::error::ApiError::NotFound })
        .layer(axum::middleware::map_response(no_store))
        .with_state(state)
}

async fn no_store(mut r: axum::response::Response) -> axum::response::Response {
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r.headers_mut().insert(
        header::HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    r
}

/// Time as RFC 3339.
pub(crate) fn rfc3339(unix: i64) -> String {
    fsip_protocol::UtcTime::from_unix(unix)
        .map(|t| t.to_string())
        .unwrap_or_default()
}

/// Errors of the module.
pub(crate) fn err(
    code: &'static str,
    status: u16,
    detail: impl Into<String>,
) -> crate::error::ApiError {
    crate::error::ApiError::Admin {
        code,
        status,
        detail: detail.into(),
    }
}
