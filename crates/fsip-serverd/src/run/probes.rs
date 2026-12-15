//! `/livez` (process is alive) and `/readyz` (instance should receive requests).
//!
//! Both live outside the protocol prefix and reveal nothing except
//! "ok"/"not ready"; reasons are only in the log. `/readyz` reports 503
//! as soon as shutdown begins (drain) or a storage service (database,
//! Redis) does not answer.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::Router;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use fsip_server::store::Stores;

use super::metrics::Metrics;

/// State for the probes.
#[derive(Debug)]
pub struct Readiness {
    draining: AtomicBool,
    stores: Stores,
    metrics: Arc<Metrics>,
}

impl Readiness {
    /// New.
    pub fn new(stores: Stores, metrics: Arc<Metrics>) -> Arc<Self> {
        Arc::new(Self {
            draining: AtomicBool::new(false),
            stores,
            metrics,
        })
    }

    /// "Not ready" from now on (shutting down).
    pub fn drain(&self) {
        self.draining.store(true, Ordering::SeqCst);
        self.metrics.set_ready(false);
    }

    /// Ready? Checks the storage services (blocking, hence in its own thread).
    pub async fn check(self: &Arc<Self>) -> Result<(), String> {
        if self.draining.load(Ordering::SeqCst) {
            return Err("shutting down".into());
        }
        let me = self.clone();
        let r = tokio::task::spawn_blocking(move || me.stores.ready())
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
        self.metrics.set_ready(r.is_ok());
        r
    }
}

fn text(status: StatusCode, body: &'static str) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

async fn livez() -> Response {
    text(StatusCode::OK, "ok\n")
}

async fn readyz(State(r): State<Arc<Readiness>>) -> Response {
    match r.check().await {
        Ok(()) => text(StatusCode::OK, "ready\n"),
        Err(why) => {
            tracing::warn!(reason = %why, "/readyz: not ready");
            text(StatusCode::SERVICE_UNAVAILABLE, "not ready\n")
        }
    }
}

async fn metrics(State(r): State<Arc<Readiness>>) -> Response {
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                "text/plain; version=0.0.4; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        r.metrics.render(),
    )
        .into_response()
}

/// `/livez` and `/readyz`.
pub fn probe_routes(r: Arc<Readiness>) -> Router {
    Router::new()
        .route("/livez", get(livez))
        .route("/readyz", get(readyz))
        .with_state(r)
}

/// Ops port: probes and (optionally) `/metrics`.
pub fn ops_router(r: Arc<Readiness>, with_metrics: bool) -> Router {
    let mut router = Router::new()
        .route("/livez", get(livez))
        .route("/readyz", get(readyz));
    if with_metrics {
        router = router.route("/metrics", get(metrics));
    }
    router
        .fallback(|| async { text(StatusCode::NOT_FOUND, "not found\n") })
        .with_state(r)
}
