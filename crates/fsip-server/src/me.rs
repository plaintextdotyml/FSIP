//! `{me}` routes: can only be registered via [`MeRouter`], which puts every route behind the
//! token check (server guide §2 "secure by default").

use std::sync::Arc;

use axum::Router;
use axum::http::{HeaderValue, header};
use axum::middleware::from_fn_with_state;
use axum::routing::MethodRouter;
use tower_http::set_header::SetResponseHeaderLayer;

use crate::auth::Authenticator;
use crate::auth::middleware::require_auth;

/// Router for personal endpoints.
///
/// There is no way to hand out the inner router without the check:
/// [`MeRouter::into_router`] puts the check over **all** routes. Handlers
/// use [`crate::auth::Authenticated`], which always fails with `401` without a prior check,
/// even if the handler is accidentally mounted elsewhere.
#[must_use = "MeRouter must be mounted with into_router()"]
pub struct MeRouter<S = ()> {
    inner: Router<S>,
    auth: Arc<Authenticator>,
}

impl<S> std::fmt::Debug for MeRouter<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MeRouter").finish_non_exhaustive()
    }
}

impl<S: Clone + Send + Sync + 'static> MeRouter<S> {
    /// New, empty router with mandatory check.
    pub fn new(auth: Arc<Authenticator>) -> Self {
        Self {
            inner: Router::new(),
            auth,
        }
    }

    /// Adds a route relative to `{me}`.
    pub fn route(mut self, path: &str, method_router: MethodRouter<S>) -> Self {
        self.inner = self.inner.route(path, method_router);
        self
    }

    /// Finished router; every route is checked. Non-matching paths under `{me}`
    /// also return `404` only after the check.
    pub fn into_router(self) -> Router<S> {
        self.inner
            .fallback(|| async { crate::error::ApiError::NotFound })
            .layer(from_fn_with_state(self.auth, require_auth))
            // Never put personal responses in shared caches (CDN, proxy).
            .layer(SetResponseHeaderLayer::if_not_present(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-store"),
            ))
    }
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::routing::get;
    use tower::ServiceExt;

    use crate::auth::Authenticated;

    async fn handler(who: Authenticated) -> String {
        who.sub.clone()
    }

    #[tokio::test]
    async fn authenticated_without_me_router_is_always_401() {
        let app: Router = Router::new().route("/x", get(handler));
        let resp = app
            .oneshot(Request::get("/x").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }
}
