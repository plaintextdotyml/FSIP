//! Profile `reports` (spec §10): reports with or without sign-in, rate-limited per address.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use fsip_protocol::ReportStatus;
use fsip_protocol::misc::{ReportRequest, ReportResponse};

use crate::context::Ctx;
use crate::error::{ApiError, ApiResult};
use crate::idempotency::{self, IDEMPOTENCY_KEY, Reply};
use crate::ratelimit::{Scope, client_ip};

const MAX_EXPLANATION: usize = 20_000;

fn create(ctx: &Ctx, body: &[u8]) -> ApiResult<Reply> {
    let req: ReportRequest =
        serde_json::from_slice(body).map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
    if req.explanation.trim().is_empty() || req.explanation.len() > MAX_EXPLANATION {
        return Err(ApiError::InvalidRequest("explanation".into()));
    }
    req.validate()
        .map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
    // Reports about posts count for moderation. The response is always the same, whether
    // the target exists or not (spec §10, no oracle).
    if let Some(t) = req.target.as_ref().filter(|t| t.kind == "entry") {
        if let Some(e) = &t.entry {
            crate::community::count_report(ctx, e)?;
        }
    }
    let id = crate::ids::random_id("rep_");
    let resp = ReportResponse {
        report_id: id.clone(),
        received_at: ctx.now_utc(),
        status: Some(ReportStatus::Received),
        decision: None,
        updated_at: None,
        decided_at: None,
        outcome: None,
        redress: None,
        appeal: None,
    };
    ctx.stores.reports.insert(&id, &req, &resp)?;
    Reply::json(StatusCode::CREATED, &resp)
}

/// `POST {pub}/reports`. `Idempotency-Key` is optional here (anonymous reporters).
pub async fn post_report(State(ctx): State<Ctx>, parts: Parts, body: Bytes) -> Response {
    let ip = client_ip(&parts, &ctx.settings.trusted_proxies);
    if let Err(e) = ctx
        .limiter
        .check(Scope::Reports, &format!("ip:{ip}"), ctx.now_ms())
    {
        return e.into_response();
    }
    if parts.headers.contains_key(IDEMPOTENCY_KEY) {
        let scope = format!("reports:{ip}");
        let ctx2 = ctx.clone();
        let b = body.clone();
        return idempotency::run(
            ctx.stores.idempotency.as_ref(),
            &scope,
            &parts.headers,
            &body,
            ctx.now(),
            || async move { create(&ctx2, &b) },
        )
        .await;
    }
    match create(&ctx, &body) {
        Ok(r) => (r.status, [("content-type", r.content_type)], r.body).into_response(),
        Err(e) => e.into_response(),
    }
}

/// Namespace: structured decision on a report.
pub const NS_OUTCOME: &str = "rep.outcome";
/// Namespace: appeal by the reporting person.
pub const NS_APPEAL: &str = "rep.appeal";

/// `GET {pub}/reports/{id}`: the ID is random and unguessable.
pub async fn get_report(
    State(ctx): State<Ctx>,
    Path(id): Path<String>,
) -> ApiResult<Json<ReportResponse>> {
    let mut r = ctx.stores.reports.get(&id)?.ok_or(ApiError::NotFound)?;
    let d = ctx.stores.docs.as_ref();
    if let Some(o) =
        crate::store::docs::get_json::<fsip_protocol::misc::ReportOutcome>(d, NS_OUTCOME, &id)?
    {
        r.decided_at = r.updated_at;
        r.outcome = Some(o);
        r.redress = Some(fsip_protocol::feedback::Redress {
            appeal_until: r
                .updated_at
                .map(|t| t.plus_seconds(crate::community::APPEAL_DAYS * 86_400)),
            out_of_court_url: None,
            court: Some(true),
        });
    }
    r.appeal = crate::store::docs::get_json(d, NS_APPEAL, &id)?;
    Ok(Json(r))
}

/// `POST {pub}/reports/{id}/appeal` with `{"text"}`: appeal by the reporting person.
pub async fn post_report_appeal(
    State(ctx): State<Ctx>,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let ip = client_ip(&parts, &ctx.settings.trusted_proxies);
    let r = (|| {
        ctx.limiter
            .check(Scope::Reports, &format!("ip:{ip}"), ctx.now_ms())?;
        crate::community::check_body(&parts, &body)?;
        let b: fsip_protocol::feedback::TextBody =
            serde_json::from_slice(&body).map_err(|e| ApiError::InvalidRequest(e.to_string()))?;
        crate::community::clean_text(&b.text, fsip_protocol::feedback::MAX_COMMENT_CHARS, true)?;
        ctx.stores.reports.get(&id)?.ok_or(ApiError::NotFound)?;
        let d = ctx.stores.docs.as_ref();
        if crate::store::docs::get_json::<fsip_protocol::misc::ReportOutcome>(d, NS_OUTCOME, &id)?
            .is_none()
        {
            return Err(ApiError::InvalidRequest("no decision yet".into()));
        }
        let a = fsip_protocol::feedback::AppealInfo {
            state: "received".into(),
            reason: None,
        };
        if !d.doc_put_new(
            NS_APPEAL,
            &id,
            &serde_json::to_vec(&a).map_err(ApiError::internal)?,
        )? {
            return Err(ApiError::InvalidRequest("appeal exists".into()));
        }
        Ok(a)
    })();
    match r {
        Ok(a) => (StatusCode::OK, Json(a)).into_response(),
        Err(e) => e.into_response(),
    }
}
