//! Assembly: router from profile building blocks.

use std::sync::Arc;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::middleware::from_fn;
use axum::routing::{get, post};

use crate::auth::Authenticator;
use crate::commerce::{self, fakepay, orders, subscriptions, webhook};
use crate::context::Ctx;
use crate::me::MeRouter;
use crate::statics::StaticSource;
use crate::{entitlements, events, feedback, health, keys, reports, session, version};

/// Which profiles are offered dynamically (spec §2). `core` comes from the directory,
/// `auth` (`{me}/session`) is always included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profiles {
    /// `entitlements` incl. `keys` and `chunk-grant`.
    pub entitlements: bool,
    /// `commerce`.
    pub commerce: bool,
    /// `redeem`.
    pub redeem: bool,
    /// `live`.
    pub live: bool,
    /// `health`.
    pub health: bool,
    /// `reports`.
    pub reports: bool,
    /// `feedback` (active as soon as the published manifest declares `feedback.rating`).
    pub feedback: bool,
    /// `device` (per-device entitlements without an account, `{device}`).
    pub device: bool,
    /// `spaces` (area keys from entitlements, level "server").
    pub spaces: bool,
    /// `realms` (`{me}/realm-pointer`, `{me}/realm-grant`). The protection of `{realms}` always
    /// applies, even without this profile.
    pub realms: bool,
    /// `notices` (personal notices).
    pub notices: bool,
}

impl Default for Profiles {
    fn default() -> Self {
        Self {
            entitlements: true,
            commerce: true,
            redeem: true,
            live: true,
            health: true,
            reports: true,
            feedback: true,
            device: true,
            spaces: true,
            realms: true,
            notices: true,
        }
    }
}

/// Base URLs (must match `endpoints` in the server manifest).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// `{pub}`.
    pub public: String,
    /// `{me}`.
    pub me: String,
    /// Webhook of the payment provider.
    pub webhook: String,
    /// `{realms}` (members area).
    pub realms: String,
    /// `{device}` (per-device entitlements).
    pub device: String,
}

impl Default for Paths {
    fn default() -> Self {
        Self {
            public: "/fsip/pub".into(),
            me: "/fsip/me".into(),
            webhook: "/webhooks/payment".into(),
            realms: fsip_protocol::server_manifest::DEFAULT_REALMS.into(),
            device: fsip_protocol::server_manifest::DEFAULT_DEVICE.into(),
        }
    }
}

/// Maximum size of a request body at dynamic endpoints.
pub const MAX_BODY: usize = 64 * 1024;

/// A fully configured FSIP server.
#[derive(Debug, Clone)]
pub struct FsipServer {
    /// Shared state.
    pub ctx: Ctx,
    /// Verification for `{me}`.
    pub auth: Arc<Authenticator>,
    /// Profile.
    pub profiles: Profiles,
    /// Base URLs.
    pub paths: Paths,
    /// Static delivery (optional): a directory or custom storage.
    pub statics: Option<StaticSource>,
    /// Mount the fake payment page.
    pub fake_payments: Option<Arc<commerce::payment::FakePayments>>,
}

impl FsipServer {
    fn me_router(&self) -> Router {
        let p = self.profiles;
        let mut me =
            MeRouter::<Ctx>::new(self.auth.clone()).route("/session", get(session::get_session));
        if p.entitlements {
            me = me
                .route("/entitlements", get(entitlements::get_head))
                .route("/entitlements/items/{hash}", get(entitlements::get_items))
                .route("/keys/{item}", get(keys::get_keys))
                .route("/chunk-grant", post(keys::post_chunk_grant));
        }
        if p.redeem {
            me = me.route("/redeem", post(entitlements::post_redeem));
        }
        if p.device {
            me = me.route("/device-transfer", post(crate::device::post_transfer));
        }
        if p.spaces {
            me = me.route("/space-keys/{space}", get(crate::spaces::get_space_keys_me));
        }
        if p.realms {
            me = me
                .route("/realm-pointer", get(crate::realms::get_realm_pointer))
                .route("/realm-grant", post(crate::realms::post_realm_grant));
        }
        if p.commerce {
            me = me
                .route("/orders", get(orders::list).post(orders::create))
                .route("/orders/{id}", get(orders::get_one))
                .route("/orders/{id}/confirm", post(orders::confirm))
                .route("/orders/{id}/withdraw", post(orders::withdraw))
                .route("/subscriptions", get(subscriptions::list))
                .route("/subscriptions/{id}/cancel", post(subscriptions::cancel));
        }
        if p.live {
            me = me.route("/events", get(events::me_events));
        }
        if p.feedback {
            me = me
                .route(
                    "/feedback/items/{item}/mine",
                    get(feedback::get_mine)
                        .put(feedback::put_mine)
                        .delete(feedback::delete_mine),
                )
                .route("/feedback/erase", post(feedback::erase))
                .route("/feedback/profile", get(crate::community::get_profile))
                .route("/feedback/mine", get(crate::community::get_all_mine))
                .route(
                    "/feedback/items/{item}/entries",
                    get(crate::community::me_item_entries),
                )
                .route(
                    "/feedback/posts/{feed}/{post}/entries",
                    post(crate::community::post_comment),
                )
                .route(
                    "/feedback/entries/{id}",
                    axum::routing::put(crate::community::put_entry)
                        .delete(crate::community::delete_entry),
                )
                .route(
                    "/feedback/entries/{id}/replies",
                    post(crate::community::post_reply),
                )
                .route(
                    "/feedback/entries/{id}/helpful",
                    axum::routing::put(crate::community::put_helpful)
                        .delete(crate::community::delete_helpful),
                )
                .route("/feedback/decisions", get(crate::community::get_decisions))
                .route(
                    "/feedback/decisions/{id}/appeal",
                    post(crate::community::post_appeal),
                );
        }
        if p.notices {
            me = me.route("/notices", get(crate::community::get_notices));
        }
        me.into_router()
            .layer(axum::Extension(self.realm_files()))
            .with_state(self.ctx.clone())
    }

    /// Read access to `{realms}` for `realm-pointer`.
    fn realm_files(&self) -> crate::realms::RealmFiles {
        let store: Option<Arc<dyn crate::blob::BlobStore>> = match &self.statics {
            Some(StaticSource::Dir(c)) => {
                Some(Arc::new(crate::admin::blobs::DirBlobs::new(&c.root)))
            }
            Some(StaticSource::Blobs(c)) => Some(c.store.clone()),
            None => None,
        };
        crate::realms::RealmFiles {
            store,
            base: self.paths.realms.trim_matches('/').to_owned(),
        }
    }

    fn pub_router(&self) -> Router {
        let p = self.profiles;
        let base = self.paths.public.trim_end_matches('/');
        let mut r: Router<Ctx> = Router::new();
        if p.commerce {
            r = r
                .route(&format!("{base}/offers/{{id}}"), get(commerce::get_offer))
                .route(&self.paths.webhook, post(webhook::post_webhook));
        }
        if p.live {
            r = r.route(&format!("{base}/events"), get(events::pub_events));
        }
        if p.health {
            r = r.route(&format!("{base}/health"), get(health::get_health));
        }
        if p.reports {
            r = r
                .route(&format!("{base}/reports"), post(reports::post_report))
                .route(&format!("{base}/reports/{{id}}"), get(reports::get_report))
                .route(
                    &format!("{base}/reports/{{id}}/appeal"),
                    post(reports::post_report_appeal),
                );
        }
        if p.feedback {
            r = r
                .route(
                    &format!("{base}/feedback/summary"),
                    get(feedback::get_summary),
                )
                .route(
                    &format!("{base}/feedback/items/{{item}}/entries"),
                    get(crate::community::pub_item_entries),
                )
                .route(
                    &format!("{base}/feedback/posts/{{feed}}/{{post}}/entries"),
                    get(crate::community::pub_post_entries),
                )
                .route(
                    &format!("{base}/feedback/entries/{{id}}/replies"),
                    get(crate::community::pub_replies),
                );
        }
        r.with_state(self.ctx.clone())
    }

    /// The complete router. Serve with `into_make_service_with_connect_info::<SocketAddr>()`
    /// so that per-address limits apply.
    pub fn router(&self) -> Router {
        let mut dynamic = Router::new().nest(self.paths.me.trim_end_matches('/'), self.me_router());
        if self.profiles.device {
            dynamic = dynamic.nest(
                self.paths.device.trim_end_matches('/'),
                crate::device::router(self.ctx.clone()),
            );
        }
        let dynamic = dynamic
            .merge(self.pub_router())
            .layer(from_fn(version::check_version))
            .layer(DefaultBodyLimit::max(MAX_BODY));
        let mut app = dynamic;
        if let Some(f) = &self.fake_payments {
            app = app.merge(fakepay::router(self.ctx.clone(), f.clone()));
        }
        match &self.statics {
            Some(cfg) => {
                // Fetch counter per release manifest (statistics for `admin@1`, without
                // personal data).
                let ctx = self.ctx.clone();
                let prefix = format!("{}/manifests/", self.paths.public.trim_end_matches('/'));
                let counted = crate::statics::source_router(
                    cfg,
                    self.ctx.secrets.chunk_grant_key.public_jwk(),
                    self.ctx.clock.clone(),
                    self.ctx.storage.clone(),
                )
                .layer(axum::middleware::from_fn(
                    move |req: axum::extract::Request, next: axum::middleware::Next| {
                        let ctx = ctx.clone();
                        let hex = req
                            .uri()
                            .path()
                            .strip_prefix(&prefix)
                            .and_then(|r| r.strip_suffix(".json"))
                            .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                            .map(str::to_owned)
                            .filter(|_| req.method() == axum::http::Method::GET);
                        async move {
                            let resp = next.run(req).await;
                            if let Some(h) = hex {
                                if resp.status() == axum::http::StatusCode::OK {
                                    crate::admin::manage::count_manifest(
                                        &ctx.stores,
                                        ctx.now(),
                                        &h,
                                    );
                                }
                            }
                            resp
                        }
                    },
                ));
                // Never `{realms}` without verification (applies even without the `realms` profile).
                let guard = Arc::new(crate::realms::RealmGuard {
                    prefix: format!("{}/", self.paths.realms.trim_end_matches('/')),
                    auth: self.auth.clone(),
                    grant_key: self.ctx.secrets.chunk_grant_key.public_jwk().clone(),
                    clock: self.ctx.clock.clone(),
                });
                let counted = counted.layer(axum::middleware::from_fn_with_state(
                    guard,
                    crate::realms::guard_mw,
                ));
                app.fallback_service(counted)
            }
            None => app.fallback(|| async { crate::error::ApiError::NotFound }),
        }
    }
}
