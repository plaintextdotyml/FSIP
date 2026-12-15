//! Local fake payment page for development and tests. It stands for the page of a
//! payment provider in the system browser (not for an FSIP response to the
//! client) and notifies the server via the same signed webhook path.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};

use super::payment::{FAKE_SIGNATURE_HEADER, FakePayments, sign_webhook};
use super::webhook;
use crate::context::Ctx;
use crate::error::ApiError;

#[derive(Clone)]
struct FakeState {
    ctx: Ctx,
    fake: Arc<FakePayments>,
}

fn valid_ref(r: &str) -> bool {
    r.starts_with("pay_")
        && r.len() <= 64
        && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

async fn page(Path(r): Path<String>) -> Response {
    if !valid_ref(&r) {
        return ApiError::NotFound.into_response();
    }
    let html = format!(
        "<!doctype html><meta charset=utf-8><title>Fake payment</title>\
         <h1>Fake payment service</h1><p>Test payment {r}. No money is moved.</p>\
         <form method=post action=\"/fake-pay/{r}/pay\"><button>Pay</button></form>\
         <form method=post action=\"/fake-pay/{r}/fail\"><button>Cancel</button></form>"
    );
    let mut resp = Html(html).into_response();
    resp.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; form-action 'self'"),
    );
    resp
}

async fn settle(st: &FakeState, r: &str, kind: &str) -> Response {
    if !valid_ref(r) {
        return ApiError::NotFound.into_response();
    }
    let body = serde_json::json!({
        "id": crate::ids::random_id("evt_"), "type": kind, "payment_ref": r,
    })
    .to_string();
    let mut h = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(&sign_webhook(
        st.fake.secret(),
        st.ctx.now(),
        body.as_bytes(),
    )) {
        h.insert(FAKE_SIGNATURE_HEADER, v);
    }
    if let Err(e) = webhook::process(&st.ctx, &h, body.as_bytes()) {
        return e.into_response();
    }
    match st.fake.return_to(r) {
        Some(to) => Redirect::to(&to).into_response(),
        None => (StatusCode::OK, "Done. You can close this window.").into_response(),
    }
}

async fn pay(State(st): State<FakeState>, Path(r): Path<String>) -> Response {
    settle(&st, &r, "payment.succeeded").await
}

async fn fail(State(st): State<FakeState>, Path(r): Path<String>) -> Response {
    settle(&st, &r, "payment.failed").await
}

/// Routes `/fake-pay/{ref}` (GET page, POST `pay`/`fail`).
pub fn router(ctx: Ctx, fake: Arc<FakePayments>) -> Router {
    Router::new()
        .route("/fake-pay/{r}", get(page))
        .route("/fake-pay/{r}/pay", post(pay))
        .route("/fake-pay/{r}/fail", post(fail))
        .with_state(FakeState { ctx, fake })
}
