//! `GET {me}/session` (A5).

use axum::Json;
use axum::extract::State;
use fsip_protocol::{Session, UtcTime};

use crate::auth::Authenticated;
use crate::context::Ctx;
use crate::error::{ApiError, ApiResult};

/// Who am I. `session_expires` here is the end of the access token; whoever knows the
/// issuer's session duration replaces the handler.
pub async fn get_session(State(_ctx): State<Ctx>, who: Authenticated) -> ApiResult<Json<Session>> {
    Ok(Json(Session {
        sub: who.sub.clone(),
        display_name: who.display_name.clone(),
        groups: Some(who.groups.clone()),
        auth_time: who.auth_time.and_then(UtcTime::from_unix),
        acr: who.acr.clone(),
        session_expires: UtcTime::from_unix(who.token_exp)
            .ok_or_else(|| ApiError::internal("exp"))?,
    }))
}
