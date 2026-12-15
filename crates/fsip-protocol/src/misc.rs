//! Smaller messages: session, health, reports, chunk access,
//! offline bundle, attestations (spec §5, §7, §9, §10, §11).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::common::ItemId;
use crate::enums::{HealthState, ReportReason, ReportStatus};
use crate::hash::{ServerId, Sha256Hash};
use crate::text::LocalizedText;
use crate::time::UtcTime;

/// `GET {me}/session` (A5).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// Pseudonymous user ID.
    pub sub: String,
    /// Display name.
    pub display_name: Option<String>,
    /// Groups.
    pub groups: Option<Vec<String>>,
    /// Sign-in time.
    pub auth_time: Option<UtcTime>,
    /// Strength of the sign-in.
    pub acr: Option<String>,
    /// End of the session.
    pub session_expires: UtcTime,
}

/// `GET {pub}/health` (A9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    /// Worst value of all services.
    pub status: HealthState,
    /// Time of the check.
    pub checked_at: UtcTime,
    /// Service → health.
    pub services: BTreeMap<String, HealthState>,
}

impl Health {
    /// Worst health of the services (`down` > `degraded` > `ok`).
    pub fn worst_service_state(&self) -> HealthState {
        let rank = |s: &HealthState| match s {
            HealthState::Ok => 0,
            HealthState::Degraded => 1,
            _ => 2,
        };
        self.services
            .values()
            .max_by_key(|s| rank(s))
            .cloned()
            .unwrap_or(HealthState::Ok)
    }
}

/// `POST {pub}/reports` (A10).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportRequest {
    /// Item (required without `target`).
    #[serde(default)]
    pub item: Option<ItemId>,
    /// Target of a report about posts (spec §10, change 2027-01-J); replaces `item` and
    /// `location`.
    pub target: Option<ReportTarget>,
    /// Reason.
    pub reason: ReportReason,
    /// Explanation.
    pub explanation: String,
    /// Location.
    pub location: Option<String>,
    /// Reporting person.
    pub reporter: Option<Reporter>,
    /// In good faith.
    pub good_faith: Option<bool>,
}

/// Target of a report (spec §10 `target`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportTarget {
    /// `item`, `entry` or `post`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Item.
    pub item: Option<String>,
    /// Post (feedback).
    pub entry: Option<String>,
    /// Feed.
    pub feed: Option<String>,
    /// News post.
    pub post: Option<String>,
}

impl ReportRequest {
    /// Structural rules: `item` or `target`; `target.type` matches its fields;
    /// IDs at most 200 characters.
    pub fn validate(&self) -> Result<(), crate::error::ProtocolError> {
        let bad = |m: &str| Err(crate::error::ProtocolError::Invalid(format!("report: {m}")));
        match (&self.item, &self.target) {
            (None, None) => return bad("item or target"),
            (_, Some(t)) => {
                let ok = match t.kind.as_str() {
                    "item" => t.item.is_some(),
                    "entry" => t.entry.is_some(),
                    "post" => t.feed.is_some() && t.post.is_some(),
                    _ => false,
                };
                let long = [&t.item, &t.entry, &t.feed, &t.post]
                    .into_iter()
                    .flatten()
                    .any(|v| v.is_empty() || v.len() > 200);
                if !ok || long {
                    return bad("target");
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// Decision on a report (state for the reporting person).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportOutcome {
    /// Measure (`removed`, `visibility_restricted`, …, `no_action`).
    pub action: String,
    /// `illegal` or `terms`.
    pub ground: Option<String>,
    /// Legal basis or clause.
    pub reference: Option<String>,
    /// Decided automatically.
    pub automated_decision: Option<bool>,
}

/// Reporting person.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Reporter {
    /// Name.
    pub name: Option<String>,
    /// E-Mail.
    pub email: Option<String>,
}

/// Response of `POST {pub}/reports` or `GET {pub}/reports/{id}`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportResponse {
    /// ID.
    pub report_id: String,
    /// Received.
    pub received_at: UtcTime,
    /// Stand.
    pub status: Option<ReportStatus>,
    /// Decision (the store's text, old form).
    pub decision: Option<LocalizedText>,
    /// Changed.
    pub updated_at: Option<UtcTime>,
    /// Time of the decision (spec §10, change 2027-01-J).
    pub decided_at: Option<UtcTime>,
    /// Structured decision.
    pub outcome: Option<ReportOutcome>,
    /// Remedies.
    pub redress: Option<crate::feedback::Redress>,
    /// Appeal by the reporting person.
    pub appeal: Option<crate::feedback::AppealInfo>,
}

/// `POST {me}/chunk-grant` (A7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkGrantRequest {
    /// Item.
    pub item: ItemId,
    /// Release.
    pub seq: u64,
}

/// Response `{grant, expires_at}`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkGrantResponse {
    /// Access grant (never log it).
    pub grant: String,
    /// Expiry.
    pub expires_at: UtcTime,
}

impl std::fmt::Debug for ChunkGrantResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChunkGrantResponse")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// `index.json` of an `.fsipbundle` (spec §7; field names are schema assumptions).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleIndex {
    /// Always `fsipbundle`.
    pub format: String,
    /// Spec version.
    pub fsip: String,
    /// Server-ID.
    pub server_id: ServerId,
    /// Creation time (for `bundle_max_age_days`).
    pub created: UtcTime,
    /// Root versions from `root/1.json`.
    pub roots: Vec<String>,
    /// Server-Manifest.
    pub server_manifest: String,
    /// Timestamp.
    pub timestamp: String,
    /// Snapshot root.
    pub snapshot: String,
    /// Snapshot nodes.
    pub snapshot_nodes: Option<Vec<Sha256Hash>>,
    /// Item → release list.
    pub releases: BTreeMap<String, String>,
    /// Release manifests.
    pub manifests: Vec<Sha256Hash>,
    /// Manifest parts.
    pub manifest_parts: Option<Vec<Sha256Hash>>,
    /// Chunks.
    pub chunks: Option<Vec<Sha256Hash>>,
    /// Offline entitlement.
    pub offline_entitlement: Option<OfflineEntitlement>,
}

/// Offline entitlement in the bundle.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineEntitlement {
    /// Entitlements head.
    pub entitlements: String,
    /// List.
    pub items: String,
    /// Keys per item.
    pub keys: Option<BTreeMap<String, String>>,
    /// Device certificate.
    #[serde(rename = "x5t#S256")]
    pub x5t_s256: String,
}

/// Attestation type (`predicateType`, spec §11).
pub mod attestation_type {
    /// The server belongs to the domain.
    pub const DOMAIN: &str = "urn:fsip:attestation:domain";
    /// Organization confirmed.
    pub const PUBLISHER: &str = "urn:fsip:attestation:publisher";
    /// Checked automatically.
    pub const CONTENT_SCAN: &str = "urn:fsip:attestation:content-scan";
    /// Checked by humans.
    pub const MANUAL_REVIEW: &str = "urn:fsip:attestation:manual-review";
}

/// in-toto Statement v1 (`_type`).
pub const IN_TOTO_STATEMENT_V1: &str = "https://in-toto.io/Statement/v1";

/// Attestation (in-toto Statement v1 with an FSIP predicate, spec §11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attestation {
    /// Always `https://in-toto.io/Statement/v1`.
    #[serde(rename = "_type")]
    pub statement_type: String,
    /// Subjects.
    pub subject: Vec<AttestationSubject>,
    /// Type.
    #[serde(rename = "predicateType")]
    pub predicate_type: String,
    /// Predicate.
    pub predicate: AttestationPredicate,
}

/// Subject of an attestation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttestationSubject {
    /// Name, z. B. `de.indie.game@42`.
    pub name: String,
    /// Digest (`sha256` as plain hex).
    pub digest: BTreeMap<String, String>,
}

/// FSIP predicate.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttestationPredicate {
    /// Server-ID.
    pub server: ServerId,
    /// Issuer.
    pub issuer: String,
    /// Result (`pass`, `fail`, `x-…`).
    pub result: String,
    /// Procedure.
    pub method: Option<String>,
    /// Criteria.
    pub criteria_url: Option<String>,
    /// Issued.
    pub issued_at: UtcTime,
    /// Expiry.
    pub expires: UtcTime,
    /// Revocation list.
    pub revocation_url: Option<String>,
}
