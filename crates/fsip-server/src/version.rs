//! Header `FSIP-Version` at dynamic endpoints (spec §4).

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use fsip_protocol::version::{HEADER_FSIP_VERSION, SUPPORTED_SPEC_VERSIONS};

use crate::error::ApiError;

/// Rejects unknown versions with `400 version_unsupported`. If the header is missing,
/// the current version applies (tolerant toward simple tools).
pub async fn check_version(req: Request, next: Next) -> Response {
    if let Some(v) = req.headers().get(HEADER_FSIP_VERSION) {
        let ok = v
            .to_str()
            .is_ok_and(|v| SUPPORTED_SPEC_VERSIONS.contains(&v.trim()));
        if !ok {
            return ApiError::VersionUnsupported.into_response();
        }
    }
    next.run(req).await
}
