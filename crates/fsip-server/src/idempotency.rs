//! `Idempotency-Key` for all `POST` endpoints with effects (spec §3): same request,
//! same response, also for errors that do not resolve themselves.

use std::future::Future;

use axum::body::Bytes;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

use crate::error::{ApiError, ApiResult};
use crate::store::{IdemBegin, IdempotencyStore, StoredResponse};

/// Name of the header.
pub const IDEMPOTENCY_KEY: &str = "idempotency-key";
/// Header that marks a repeated response.
pub const REPLAYED: &str = "idempotent-replayed";

/// Finished response of an idempotent handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// Status.
    pub status: StatusCode,
    /// Content-Type.
    pub content_type: &'static str,
    /// Body.
    pub body: Vec<u8>,
}

impl Reply {
    /// JSON response.
    pub fn json<T: serde::Serialize>(status: StatusCode, v: &T) -> ApiResult<Self> {
        Ok(Self {
            status,
            content_type: "application/json",
            body: serde_json::to_vec(v).map_err(ApiError::internal)?,
        })
    }

    /// Raw bytes (e.g. a DSSE envelope).
    pub fn bytes(status: StatusCode, content_type: &'static str, body: Vec<u8>) -> Self {
        Self {
            status,
            content_type,
            body,
        }
    }
}

fn to_response(r: &StoredResponse, replayed: bool) -> Response {
    let status = StatusCode::from_u16(r.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut resp = (status, r.body.clone()).into_response();
    if let Ok(ct) = HeaderValue::from_str(&r.content_type) {
        resp.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if replayed {
        resp.headers_mut()
            .insert(REPLAYED, HeaderValue::from_static("true"));
    }
    resp
}

fn stored_from_error(e: &ApiError) -> StoredResponse {
    let p = e.to_problem();
    StoredResponse {
        status: p.status,
        content_type: fsip_protocol::problem::PROBLEM_CONTENT_TYPE.into(),
        body: serde_json::to_vec(&p).unwrap_or_default(),
    }
}

/// Reads and checks the key (1–255 visible ASCII characters).
pub fn key_from_headers(h: &HeaderMap) -> ApiResult<String> {
    let v = h
        .get(IDEMPOTENCY_KEY)
        .ok_or_else(|| ApiError::InvalidRequest("Idempotency-Key missing".into()))?
        .to_str()
        .map_err(|_| ApiError::InvalidRequest("Idempotency-Key".into()))?;
    if v.is_empty() || v.len() > 255 || !v.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(ApiError::InvalidRequest("Idempotency-Key".into()));
    }
    Ok(v.to_owned())
}

/// Runs `action` at most once per (`scope`, key).
///
/// `scope` MUST contain the account and the endpoint so that keys of different
/// users do not collide. Successes and permanent errors (4xx
/// except 429) are stored; on 5xx/429 the reservation is released.
pub async fn run<F, Fut>(
    store: &dyn IdempotencyStore,
    scope: &str,
    headers: &HeaderMap,
    body: &Bytes,
    now: i64,
    action: F,
) -> Response
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = ApiResult<Reply>>,
{
    let key = match key_from_headers(headers) {
        Ok(k) => k,
        Err(e) => return e.into_response(),
    };
    let full = format!("{scope}|{key}");
    let mut h = Sha256::new();
    h.update(scope.as_bytes());
    h.update([0]);
    h.update(body);
    let req_hash = hex::encode(h.finalize());
    match store.begin(&full, &req_hash, now) {
        Err(e) => return ApiError::from(e).into_response(),
        Ok(IdemBegin::Replay(r)) => return to_response(&r, true),
        Ok(IdemBegin::Mismatch) => {
            return ApiError::InvalidRequest(
                "Idempotency-Key already used with different content".into(),
            )
            .into_response();
        }
        Ok(IdemBegin::InProgress) => {
            return ApiError::RateLimited { retry_after: 1 }.into_response();
        }
        Ok(IdemBegin::Fresh) => {}
    }
    let stored = match action().await {
        Ok(r) => StoredResponse {
            status: r.status.as_u16(),
            content_type: r.content_type.into(),
            body: r.body,
        },
        Err(e) => {
            let s = stored_from_error(&e);
            if s.status >= 500 || s.status == 429 {
                let _ = store.abort(&full);
                return e.into_response();
            }
            s
        }
    };
    if let Err(e) = store.finish(&full, &stored) {
        return ApiError::from(e).into_response();
    }
    to_response(&stored, false)
}
