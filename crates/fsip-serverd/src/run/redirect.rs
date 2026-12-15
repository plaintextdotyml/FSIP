//! HTTP→HTTPS: every request on port 80 gets a `308` to `public_url` + path.
//! The path is kept, the host never (no open redirect).

use axum::Router;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

/// Router for the redirect port.
pub fn router(public_url: &str) -> Router {
    let base = public_url.trim_end_matches('/').to_owned();
    Router::new().fallback(move |req: Request| {
        let base = base.clone();
        async move { redirect(&base, &req) }
    })
}

fn redirect(base: &str, req: &Request) -> Response {
    let path = req.uri().path_and_query().map_or("/", |p| p.as_str());
    let target = format!("{base}{path}");
    match HeaderValue::from_str(&target) {
        Ok(v) => (StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, v)]).into_response(),
        Err(_) => StatusCode::BAD_REQUEST.into_response(),
    }
}
