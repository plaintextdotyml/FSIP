//! Profile `commerce` (spec §8): offers, orders, withdrawal, subscriptions, payment integration.

pub mod fakepay;
pub mod orders;
pub mod payment;
pub mod pricing;
pub mod subscriptions;
pub mod webhook;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};

use crate::context::Ctx;
use crate::error::{ApiError, ApiResult};

/// `GET {pub}/offers/{id}`: public and cacheable for a short time.
pub async fn get_offer(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult<Response> {
    let rec = ctx.stores.offers.get(&id)?.ok_or(ApiError::NotFound)?;
    let mut r = Json(rec.offer).into_response();
    r.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=60"),
    );
    Ok(r)
}
