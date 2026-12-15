//! Middleware that checks every request under `{me}` and stores the identity.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use super::Authenticator;
use super::principal::Verified;
use crate::error::ApiError;

/// Checks the request; on success the identity is available for [`super::Authenticated`].
pub async fn require_auth(
    State(auth): State<Arc<Authenticator>>,
    req: Request,
    next: Next,
) -> Response {
    let (mut parts, body) = req.into_parts();
    // An identity injected from outside does not exist, but clear it anyway to be safe.
    parts.extensions.remove::<Verified>();
    match auth.authenticate(&parts).await {
        Ok(p) => {
            parts.extensions.insert(Verified(p));
            next.run(Request::from_parts(parts, body)).await
        }
        Err(e) => ApiError::Unauthorized(e.to_string()).into_response(),
    }
}
