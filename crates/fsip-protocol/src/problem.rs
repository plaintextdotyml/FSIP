//! Error format (spec §9, RFC 9457) and live notices (spec §9).

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::cloud_saves::SlotManifest;
use crate::enums::{EndedReason, EventName, FsipCode, ServerStatus, UserAction};
use crate::time::UtcTime;

/// Media type for errors.
pub const PROBLEM_CONTENT_TYPE: &str = "application/problem+json";

/// Problem details with `fsip_code`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    /// URI of the error type, e.g. `urn:fsip:error:entitlement-expired`.
    #[serde(rename = "type")]
    pub problem_type: String,
    /// Title.
    pub title: String,
    /// HTTP-Status.
    pub status: u16,
    /// Details.
    pub detail: Option<String>,
    /// Instance.
    pub instance: Option<String>,
    /// FSIP-Code.
    pub fsip_code: FsipCode,
    /// Retryable?
    pub retryable: Option<bool>,
    /// Suggested action.
    pub user_action: Option<UserAction>,
    /// W3C-Trace-ID.
    pub trace_id: Option<String>,
    /// With `save_conflict`: state on the server.
    pub current: Option<SaveConflictCurrent>,
    /// With `save_conflict`: the sent manifest.
    pub rejected: Option<SlotManifest>,
    /// With `entitlement_revoked`: reason for the end (MAY).
    pub ended_reason: Option<EndedReason>,
    /// With `entitlement_revoked`: time of the end (MAY).
    pub ended_at: Option<UtcTime>,
}

impl Problem {
    /// New problem with the matching status from the table in spec §9.
    ///
    /// `type` is derived from the code (`urn:fsip:error:` + code with `-`).
    pub fn new(code: FsipCode, title: impl Into<String>) -> Self {
        let status = code.http_status().unwrap_or(500);
        Self {
            problem_type: format!("urn:fsip:error:{}", code.as_str().replace('_', "-")),
            title: title.into(),
            status,
            detail: None,
            instance: None,
            fsip_code: code,
            retryable: None,
            user_action: None,
            trace_id: None,
            current: None,
            rejected: None,
            ended_reason: None,
            ended_at: None,
        }
    }

    /// Does the status match the code (spec §9)?
    pub fn status_matches_code(&self) -> bool {
        self.fsip_code
            .http_status()
            .is_none_or(|s| s == self.status)
    }
}

/// State on the server with `save_conflict`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveConflictCurrent {
    /// ETag.
    pub etag: String,
    /// Slot-Manifest.
    pub manifest: SlotManifest,
}

/// `data` line of a server-sent event. Notices never contain data, only what
/// to reload.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EventData {
    /// New version (snapshot; the schema also uses `version` for entitlements).
    pub version: Option<u64>,
    /// New revision of the entitlements head (spec §9 shows `revision`).
    pub revision: Option<u64>,
    /// Order with `order.changed`.
    pub order_id: Option<String>,
    /// Status with `status.changed`.
    pub status: Option<ServerStatus>,
    /// State with `notices.changed` (`notices@1`).
    pub seq: Option<u64>,
}

/// A live notice from `event:` and `data:`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// `id:` line.
    pub id: Option<String>,
    /// Name.
    pub name: EventName,
    /// Data.
    pub data: EventData,
}

/// Keep-alive at least every 30 s (server, spec §9).
pub const SSE_HEARTBEAT_SECONDS: u64 = 30;
/// After 45 s without a keep-alive, fall back to polling (client, spec §9).
pub const SSE_TIMEOUT_SECONDS: u64 = 45;
