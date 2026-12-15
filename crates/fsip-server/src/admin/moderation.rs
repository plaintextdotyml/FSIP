//! Moderation and access areas via `admin@1` (spec §14, change 2027-01-J2/J3):
//! queue, decisions with required fields, store replies, appeals,
//! numbers for a transparency report; area keys of level "server".
//! Everything goes into the audit log.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use fsip_admin::proto::{AppealResolution, FeedbackDuties, FeedbackReply, SpaceKeysPut};
use fsip_protocol::feedback::DecisionRequest;
use serde::Deserialize;

use super::auth::{Need, audit_fail, audit_ok, authenticate};
use super::{Admin, AdminState};
use crate::error::ApiError;

type R<T> = Result<T, ApiError>;

fn parse<T: serde::de::DeserializeOwned>(body: &[u8]) -> R<T> {
    serde_json::from_slice(body).map_err(|e| ApiError::InvalidRequest(e.to_string()))
}

fn reply<T: serde::Serialize>(
    st: &AdminState,
    c: &super::auth::Caller,
    action: &str,
    target: &str,
    r: R<(T, String)>,
) -> Response {
    match r {
        Ok((v, detail)) => {
            audit_ok(st, c, action, target, &detail);
            Json(v).into_response()
        }
        Err(e) => {
            audit_fail(st, c, action, target, &e);
            e.into_response()
        }
    }
}

macro_rules! caller {
    ($st:expr, $parts:expr, $body:expr, $need:expr, $action:expr) => {
        match authenticate(&$st, &$parts, &$body[..], $need, $action) {
            Ok(c) => c,
            Err(e) => return e.into_response(),
        }
    };
}

/// Queue filter.
#[derive(Debug, Default, Deserialize)]
pub struct QueueQuery {
    state: Option<String>,
}

/// `GET {admin}/feedback?state=pending|reported|published|removed|restricted`.
pub async fn queue(State(st): State<Admin>, parts: Parts, Query(q): Query<QueueQuery>) -> Response {
    let c = caller!(st, parts, b"", Need::Support, "feedback.list");
    let r = (|| -> R<_> {
        let list = crate::community::queue(&st.ctx, q.state.as_deref())?;
        let out: Vec<serde_json::Value> = list
            .iter()
            .map(|e| {
                let mut v =
                    serde_json::to_value(crate::community::to_entry(&st.ctx, e, true, false))
                        .unwrap_or_default();
                if let Some(o) = v.as_object_mut() {
                    o.insert("reports".into(), e.reports.into());
                }
                v
            })
            .collect();
        Ok((serde_json::json!({"entries": out}), String::new()))
    })();
    match r {
        Ok((v, _)) => Json(v).into_response(),
        Err(e) => {
            audit_fail(&st, &c, "feedback.list", "", &e);
            e.into_response()
        }
    }
}

/// `POST {admin}/feedback/{id}/decision`.
pub async fn decision(
    State(st): State<Admin>,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let c = caller!(st, parts, body, Need::Support, "feedback.decision");
    let r = (|| -> R<_> {
        let req: DecisionRequest = parse(&body)?;
        let d = crate::community::decide(&st.ctx, &id, &req)?;
        let detail = format!("{} ({}: {})", d.action, d.ground, d.reference);
        Ok((d, detail))
    })();
    reply(&st, &c, "feedback.decision", &id, r)
}

/// `POST {admin}/feedback/{id}/keep`: approve, or close reports without action.
pub async fn keep(
    State(st): State<Admin>,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let c = caller!(st, parts, body, Need::Support, "feedback.keep");
    let r = (|| -> R<_> {
        let e = crate::community::keep(&st.ctx, &id)?;
        Ok((
            crate::community::to_entry(&st.ctx, &e, true, false),
            e.state.clone(),
        ))
    })();
    reply(&st, &c, "feedback.keep", &id, r)
}

/// `POST {admin}/feedback/{id}/reply` (role `publisher`).
pub async fn publisher_reply(
    State(st): State<Admin>,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let c = caller!(st, parts, body, Need::Support, "feedback.reply");
    let r = (|| -> R<_> {
        let req: FeedbackReply = parse(&body)?;
        let name = req.name.clone().unwrap_or_else(|| "Store".into());
        let e = crate::community::publisher_reply(&st.ctx, &id, &req.text, &name)?;
        Ok((
            crate::community::to_entry(&st.ctx, &e, true, false),
            String::new(),
        ))
    })();
    reply(&st, &c, "feedback.reply", &id, r)
}

/// `GET {admin}/feedback/appeals`.
pub async fn appeals(State(st): State<Admin>, parts: Parts) -> Response {
    let c = caller!(st, parts, b"", Need::Support, "feedback.appeals");
    let r = (|| -> R<_> {
        let list = crate::community::appeals(&st.ctx)?;
        let out: Vec<serde_json::Value> = list
            .into_iter()
            .map(|(d, e)| {
                serde_json::json!({
                    "decision": d.decision, "appeal_text": d.appeal_text,
                    "entry": e.map(|e| crate::community::to_entry(&st.ctx, &e, true, false)),
                })
            })
            .collect();
        Ok(serde_json::json!({"appeals": out}))
    })();
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => {
            audit_fail(&st, &c, "feedback.appeals", "", &e);
            e.into_response()
        }
    }
}

/// `POST {admin}/feedback/appeals/{id}` with `{"outcome": "upheld"|"reversed", "reason"}`.
pub async fn resolve(
    State(st): State<Admin>,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let c = caller!(st, parts, body, Need::Support, "feedback.appeal");
    let r = (|| -> R<_> {
        let req: AppealResolution = parse(&body)?;
        let d = crate::community::resolve_appeal(&st.ctx, &id, &req.outcome, &req.reason)?;
        Ok((d, req.outcome))
    })();
    reply(&st, &c, "feedback.appeal", &id, r)
}

/// `GET {admin}/feedback/stats`.
pub async fn stats(State(st): State<Admin>, parts: Parts) -> Response {
    let c = caller!(st, parts, b"", Need::Support, "feedback.stats");
    match crate::community::stats(&st.ctx) {
        Ok(v) => Json(v).into_response(),
        Err(e) => {
            audit_fail(&st, &c, "feedback.stats", "", &e);
            e.into_response()
        }
    }
}

/// `POST {admin}/feedback/duties`: confirmation of the duties checklist (`owner` only).
/// The server stores nothing except the audit log entry.
pub async fn duties(State(st): State<Admin>, parts: Parts, body: Bytes) -> Response {
    let c = caller!(st, parts, body, Need::Owner, "feedback.duties");
    let r = (|| -> R<_> {
        let req: FeedbackDuties = parse(&body)?;
        if !req.complete() {
            return Err(ApiError::InvalidRequest(
                "checklist incomplete or unknown version".into(),
            ));
        }
        Ok((
            serde_json::json!({"recorded": true}),
            format!(
                "checklist {}; kinds {}; confirmed {}",
                req.version,
                req.kinds.join(","),
                req.confirmed.join(",")
            ),
        ))
    })();
    reply(&st, &c, "feedback.duties", "", r)
}

/// `PUT {admin}/spaces/{id}/keys`: store area keys of level "server".
pub async fn put_space_keys(
    State(st): State<Admin>,
    Path(id): Path<String>,
    parts: Parts,
    body: Bytes,
) -> Response {
    let c = caller!(st, parts, body, Need::Publish, "spaces.keys");
    let r = (|| -> R<_> {
        let req: SpaceKeysPut = parse(&body)?;
        let n = crate::spaces::put_keys(&st.ctx, &id, &req.keys)?;
        // Never keys in the log, only the epochs.
        let epochs: Vec<String> = req.keys.iter().map(|k| k.epoch.to_string()).collect();
        Ok((
            serde_json::json!({"stored": n}),
            format!("epochs {}", epochs.join(",")),
        ))
    })();
    reply(&st, &c, "spaces.keys", &id, r)
}

/// `GET {admin}/spaces/{id}`: holders with active and ended entitlements.
pub async fn space_info(State(st): State<Admin>, Path(id): Path<String>, parts: Parts) -> Response {
    let c = caller!(st, parts, b"", Need::Support, "spaces.info");
    let r = (|| -> R<_> {
        if !fsip_protocol::spaces::is_space_id(&id) {
            return Err(ApiError::NotFound);
        }
        let keys = st
            .ctx
            .stores
            .keys
            .keys_for(&fsip_protocol::ItemId::new(&id))?;
        let epochs: Vec<String> = keys.iter().map(|k| k.key_id.clone()).collect();
        Ok(serde_json::json!({"space": id, "epochs": epochs}))
    })();
    match r {
        Ok(v) => {
            audit_ok(&st, &c, "spaces.info", "", "");
            Json(v).into_response()
        }
        Err(e) => e.into_response(),
    }
}
