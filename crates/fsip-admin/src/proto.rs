//! Requests and responses of `admin@1` (spec §14). Times as RFC 3339, hashes as
//! `sha256:<hex>`, keys as Base64 of the 32 raw bytes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Role of an admin key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Everything.
    Owner,
    /// Upload and publish, only for certain items.
    Publisher,
    /// Entitlements, redeem codes, reports, statistics.
    Support,
    /// Read only (`info`, `stats`).
    Readonly,
}

impl Role {
    /// Name as in the protocol.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Publisher => "publisher",
            Self::Support => "support",
            Self::Readonly => "readonly",
        }
    }

    /// Aus Text (`owner`, …).
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "owner" => Self::Owner,
            "publisher" => Self::Publisher,
            "support" => Self::Support,
            "readonly" => Self::Readonly,
            _ => return None,
        })
    }

    /// May upload and publish.
    pub const fn can_publish(self) -> bool {
        matches!(self, Self::Owner | Self::Publisher)
    }

    /// May manage entitlements, codes and reports.
    pub const fn can_support(self) -> bool {
        matches!(self, Self::Owner | Self::Support)
    }
}

/// `GET {admin}/hello`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// `admin@1`.
    pub module: String,
    /// Persistent server instance ID (binds signed requests).
    pub instance: String,
    /// Server ID, once a root is published.
    pub server_id: Option<String>,
    /// Server time.
    pub server_time: String,
}

/// `POST {admin}/pair`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairRequest {
    /// Pairing code.
    pub code: String,
    /// Display name of the device.
    pub name: String,
    /// Public key (Base64, 32 bytes).
    pub public: String,
}

/// Response to `pair`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairResponse {
    /// Key ID.
    pub key_id: String,
    /// Role.
    pub role: Role,
    /// Items (role `publisher`).
    #[serde(default)]
    pub items: Vec<String>,
    /// Server ID (if already fixed).
    pub server_id: Option<String>,
    /// Server instance ID.
    pub instance: String,
}

/// A registered admin key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminKeyInfo {
    /// Key ID (hex).
    pub key_id: String,
    /// Public key (Base64).
    pub public: String,
    /// Name.
    pub name: String,
    /// Role.
    pub role: Role,
    /// Items (role `publisher`).
    #[serde(default)]
    pub items: Vec<String>,
    /// Registered at.
    pub added: String,
    /// Registered by (key ID, `pairing` or `local`).
    pub added_by: String,
}

/// `POST {admin}/keys`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddKeyRequest {
    /// Public key (Base64).
    pub public: String,
    /// Name.
    pub name: String,
    /// Role.
    pub role: Role,
    /// Items (role `publisher`).
    #[serde(default)]
    pub items: Vec<String>,
}

/// `POST {admin}/pairing-codes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingCodeRequest {
    /// Role of the new key.
    pub role: Role,
    /// Items (role `publisher`).
    #[serde(default)]
    pub items: Vec<String>,
    /// Validity in minutes (1–15).
    pub minutes: u32,
}

/// Response with a new pairing code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingCodeResponse {
    /// Code (visible only this once).
    pub code: String,
    /// Valid until.
    pub expires: String,
}

/// Published versions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    /// Newest root version (0: none).
    pub root: u64,
    /// Timestamp.
    pub timestamp: u64,
    /// Snapshot root.
    pub snapshot: u64,
    /// Server-Manifest.
    pub manifest: u64,
    /// Timestamp expiry.
    pub timestamp_expires: Option<String>,
    /// Snapshot expiry.
    pub snapshot_expires: Option<String>,
    /// Hash of the snapshot root.
    pub snapshot_hash: Option<String>,
}

/// Online key of the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlineKey {
    /// Role (`timestamp`, `snapshot`).
    pub role: String,
    /// Key ID.
    pub key_id: String,
    /// Public key (Base64).
    pub public: String,
    /// Listed in the role of the newest root (only then does the server sign).
    pub in_root: bool,
}

/// Server limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Largest file under `{chunks}` or `assets` in bytes.
    pub max_blob: u64,
    /// Largest metadata file in bytes.
    pub max_meta: u64,
    /// Maximum number of paths per `blobs/missing`.
    pub max_batch: usize,
}

/// Head of the audit log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditHead {
    /// Sequence number.
    pub seq: u64,
    /// Hash of the entry.
    pub hash: String,
}

/// `GET {admin}/info`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    /// `admin@1`.
    pub module: String,
    /// Server instance ID.
    pub instance: String,
    /// Server-ID.
    pub server_id: Option<String>,
    /// Public URL.
    pub public_url: String,
    /// `{pub}` relative (e.g. `fsip/pub`).
    pub pub_dir: String,
    /// `{chunks}` relative.
    pub chunks_dir: String,
    /// `{realms}` relative, if the server serves `realms@1` (change 2027-01-J2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub realms_dir: Option<String>,
    /// Own key.
    pub key_id: String,
    /// Own role.
    pub role: Role,
    /// Own items (role `publisher`).
    #[serde(default)]
    pub items: Vec<String>,
    /// Versions.
    pub versions: Versions,
    /// Online keys of the server.
    #[serde(default)]
    pub online: Vec<OnlineKey>,
    /// The server renews the timestamp and area pointers (`realm-pointer`,
    /// `space-pointer`) itself (change 2027-01-J). Older servers: `false`.
    #[serde(default)]
    pub renews_areas: bool,
    /// Limits.
    pub limits: Limits,
    /// Head of the audit log.
    pub audit_head: Option<AuditHead>,
}

/// `GET {admin}/status`: runtime details of the server program (version, uptime,
/// memory, recent warnings and errors). Extension of `admin@1`;
/// older servers answer `404`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RuntimeStatus {
    /// Version of the server program.
    pub version: String,
    /// Seconds since start (if known).
    #[serde(default)]
    pub uptime_secs: Option<u64>,
    /// Memory in use in bytes (if known).
    #[serde(default)]
    pub memory_bytes: Option<u64>,
    /// Recent warnings and errors, newest last (without tokens, keys or request
    /// paths, like the logs).
    #[serde(default)]
    pub recent: Vec<LogLine>,
    /// Storage of the served files: effective paths, writable, last
    /// publication (older servers: missing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<StorageStatus>,
}

/// Storage in [`RuntimeStatus`]: where `admin@1` writes and where the server
/// serves from; both are the same place.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StorageStatus {
    /// `dir` (folder `static_dir`) or `object` (`[blobs]`).
    pub kind: String,
    /// Effective store folder (absolute, as the server sees it).
    #[serde(default)]
    pub store_dir: Option<String>,
    /// Data folder (database, online keys).
    #[serde(default)]
    pub data_dir: Option<String>,
    /// Can the server write to the store folder (probe file)?
    #[serde(default)]
    pub store_writable: Option<bool>,
    /// Can the server write to the data folder?
    #[serde(default)]
    pub data_writable: Option<bool>,
    /// Does the server serve `/.well-known/fsip.json` from its storage
    /// (present and readable)?
    #[serde(default)]
    pub manifest_served: Option<bool>,
    /// Last publication via `admin@1`.
    #[serde(default)]
    pub last_publish: Option<PublishEvent>,
    /// Recent errors while publishing or serving from storage
    /// (newest last, without secrets).
    #[serde(default)]
    pub errors: Vec<LogLine>,
}

/// A publication in [`StorageStatus`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PublishEvent {
    /// Time (RFC 3339).
    pub time: String,
    /// Successful and readable again afterwards.
    pub ok: bool,
    /// Snapshot-Version.
    #[serde(default)]
    pub snapshot: u64,
    /// Error message.
    #[serde(default)]
    pub error: Option<String>,
}

/// A log line in [`RuntimeStatus`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    /// Time (RFC 3339).
    pub time: String,
    /// `warn` or `error`.
    pub level: String,
    /// Message with fields.
    pub message: String,
}

/// `POST {admin}/blobs/missing`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingRequest {
    /// Relative paths.
    pub paths: Vec<String>,
}

/// Response of `blobs/missing`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingResponse {
    /// Missing paths.
    pub missing: Vec<String>,
}

/// `POST {admin}/publish`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishRequest {
    /// New root versions (Base64 of the envelopes), ascending; from 1 for a new server.
    #[serde(default)]
    pub roots: Vec<String>,
    /// Server manifest (Base64 of the envelope).
    pub manifest: String,
    /// Hash of the snapshot root (`sha256:…`, file already uploaded).
    pub snapshot: String,
    /// Timestamp (Base64), if the server does not sign it itself.
    #[serde(default)]
    pub timestamp: Option<String>,
    /// Check only.
    #[serde(default)]
    pub dry_run: bool,
    /// Mutable files of access areas (change 2027-01-J2): link files and
    /// pointers. Pointers are signed or, if the server signs the timestamp, only
    /// the payload, which the server signs with its online key.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ScopedUpload>,
    /// `true`: the server removes link files and area pointers that are not in `files`
    /// (withdrawn links, deleted areas). Older tools send `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scoped_complete: bool,
}

/// A mutable file in [`PublishRequest::files`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopedUpload {
    /// Path (see [`crate::paths::scoped_file`]).
    pub path: String,
    /// Content (Base64).
    pub data: String,
}

/// Result of a publication or check.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishReport {
    /// Passed (and published with `dry_run: false`).
    pub ok: bool,
    /// Checked only.
    pub dry_run: bool,
    /// Versions afterwards.
    pub versions: Versions,
    /// The server signed the timestamp.
    pub timestamp_by_server: bool,
    /// Items in the catalog.
    pub items: usize,
    /// Checked release manifests.
    pub manifests: usize,
    /// Checked chunks.
    pub chunks: usize,
    /// Changed logical names (compared to the published state).
    #[serde(default)]
    pub changed: Vec<String>,
    /// Notices.
    #[serde(default)]
    pub warnings: Vec<String>,
    /// Errors.
    #[serde(default)]
    pub errors: Vec<String>,
}

/// Result of a request in the audit log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuditResult {
    /// Executed.
    Ok,
    /// Rejected (authentication, role, rule).
    Denied,
    /// Failed.
    Failed,
}

/// Audit log entry (spec §14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    /// Sequence number from 1.
    pub seq: u64,
    /// Time.
    pub time: String,
    /// Key (`pairing`, `local`, `server` or hex).
    pub key_id: String,
    /// Role (empty if unknown).
    pub role: String,
    /// Action, e.g. `publish`.
    pub action: String,
    /// Target, e.g. a path.
    pub target: String,
    /// Result.
    pub result: AuditResult,
    /// Explanation.
    pub detail: String,
    /// Address of the tool.
    pub ip: String,
    /// Hash of the previous entry.
    pub prev: String,
    /// Hash of this entry.
    pub hash: String,
}

/// `GET {admin}/audit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditPage {
    /// Entries, ascending.
    pub entries: Vec<AuditEntry>,
    /// Head.
    pub head: Option<AuditHead>,
}

/// Fetches of an item.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemStats {
    /// Total.
    pub total: u64,
    /// Je Tag (`YYYY-MM-DD`).
    pub days: BTreeMap<String, u64>,
}

/// `GET {admin}/stats`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    /// Per item.
    pub items: BTreeMap<String, ItemStats>,
}

/// `PUT {admin}/entitlements/{sub}/{item}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantRequest {
    /// Rights (`download`, `view`, `stream`).
    pub grant: Vec<String>,
    /// Origin (`gift`, `purchase`, `org_role`, …).
    pub source: String,
    /// Channels.
    #[serde(default)]
    pub channels: Vec<String>,
    /// Valid until.
    #[serde(default)]
    pub valid_until: Option<String>,
}

/// `DELETE {admin}/entitlements/{sub}/{item}` (body).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevokeRequest {
    /// Reason (`revoked`, `refunded`, …).
    pub reason: String,
}

/// Entitlements of an account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntitlementsView {
    /// Account.
    pub sub: String,
    /// Revision.
    pub revision: u64,
    /// Entries as in `{me}/entitlements/items`.
    pub items: Vec<serde_json::Value>,
}

/// An entitlement granted by a code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeItemGrant {
    /// Item.
    pub item: String,
    /// Rights (default `download`).
    #[serde(default = "default_grant")]
    pub grant: Vec<String>,
}

/// What a code grants (spec §14, change 2027-01-J): items and access areas (`spaces@1`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CodeGrants {
    /// Items.
    #[serde(default)]
    pub items: Vec<CodeItemGrant>,
    /// Access areas (`spaces@1`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spaces: Vec<String>,
}

/// `POST {admin}/redeem-codes` (spec §14, change 2027-01-J). The old form
/// `{"item", "count", "grant"}` stays valid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedeemCodesRequest {
    /// Label (e.g. "Patreon March").
    #[serde(default)]
    pub label: String,
    /// Count (1–1000).
    pub count: u32,
    /// What the code grants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grants: Option<CodeGrants>,
    /// Old form: one item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// Old form: rights.
    #[serde(default = "default_grant")]
    pub grant: Vec<String>,
    /// Redemptions per code (default 1).
    #[serde(default = "one")]
    pub max_redemptions: u32,
    /// Allowed holders: `account`, `device` (default only `account`).
    #[serde(default = "account_only")]
    pub holders: Vec<String>,
    /// Redeemable from (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redeem_from: Option<String>,
    /// Redeemable until (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redeem_until: Option<String>,
    /// Entitlement valid until (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<String>,
    /// Entitlement valid for this many days from redemption.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_for_days: Option<u32>,
    /// Passphrase (the server stores only an Argon2id hash).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<String>,
    /// Transferable (device → account).
    #[serde(default = "yes")]
    pub transferable: bool,
    /// Behavior on revocation (`keep`, `remove`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_revoke: Option<String>,
}

impl RedeemCodesRequest {
    /// Simple batch: `count` codes for one item, each redeemable once.
    pub fn simple(item: &str, count: u32) -> Self {
        Self {
            label: String::new(),
            count,
            grants: Some(CodeGrants {
                items: vec![CodeItemGrant {
                    item: item.into(),
                    grant: default_grant(),
                }],
                spaces: Vec::new(),
            }),
            item: None,
            grant: default_grant(),
            max_redemptions: 1,
            holders: account_only(),
            redeem_from: None,
            redeem_until: None,
            valid_until: None,
            valid_for_days: None,
            passphrase: None,
            transferable: true,
            on_revoke: None,
        }
    }

    /// Items from the new or old form.
    pub fn items(&self) -> Vec<CodeItemGrant> {
        match (&self.grants, &self.item) {
            (Some(g), _) if !g.items.is_empty() => g.items.clone(),
            (_, Some(i)) => vec![CodeItemGrant {
                item: i.clone(),
                grant: self.grant.clone(),
            }],
            _ => Vec::new(),
        }
    }
}

fn default_grant() -> Vec<String> {
    vec!["download".into()]
}

fn one() -> u32 {
    1
}

fn yes() -> bool {
    true
}

fn account_only() -> Vec<String> {
    vec!["account".into()]
}

/// New redeem codes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedeemCodesResponse {
    /// Codes (visible only this once).
    pub codes: Vec<String>,
    /// Batch ID.
    #[serde(default)]
    pub batch: String,
}

/// A batch in `GET {admin}/redeem-codes` (never with codes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedeemBatchView {
    /// ID.
    pub id: String,
    /// Label.
    pub label: String,
    /// Created (RFC 3339).
    pub created_at: String,
    /// What the code grants.
    pub items: Vec<CodeItemGrant>,
    /// Access areas the code opens.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spaces: Vec<String>,
    /// Number of codes.
    pub count: u32,
    /// Redemptions per code.
    pub max_redemptions: u32,
    /// Allowed holders.
    pub holders: Vec<String>,
    /// Redeemable from.
    #[serde(default)]
    pub redeem_from: Option<String>,
    /// Redeemable until.
    #[serde(default)]
    pub redeem_until: Option<String>,
    /// Entitlement valid until.
    #[serde(default)]
    pub valid_until: Option<String>,
    /// Entitlement valid for days.
    #[serde(default)]
    pub valid_for_days: Option<u32>,
    /// Mit Passphrase.
    pub passphrase: bool,
    /// Transferable.
    pub transferable: bool,
    /// State: `active`, `scheduled`, `ended` (window over), `revoked`.
    pub state: String,
    /// Total redemptions.
    pub redemptions: u32,
    /// Individually withdrawn codes.
    pub revoked_codes: u32,
    /// Codes paused after failed attempts.
    pub paused_codes: u32,
}

/// `GET {admin}/redeem-codes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedeemBatchList {
    /// Batches, newest first.
    pub batches: Vec<RedeemBatchView>,
}

/// `POST {admin}/redeem-codes/{id}/revoke`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RedeemRevokeRequest {
    /// Also end the entitlements granted with it (`ended_reason: "revoked"`).
    #[serde(default)]
    pub end_rights: bool,
    /// Withdraw only this one code (otherwise the whole batch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// Response to the revocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedeemRevokeResponse {
    /// Holders who had redeemed with it.
    pub holders: u32,
    /// Ended entitlements.
    pub ended: u32,
}

/// A report (spec §10) for handling.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportView {
    /// Request as received.
    pub request: serde_json::Value,
    /// Stand.
    pub response: serde_json::Value,
}

/// `GET {admin}/reports`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportList {
    /// Reports, newest first.
    pub reports: Vec<ReportView>,
}

/// `POST {admin}/reports/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportUpdate {
    /// New state (`received`, `in_review`, `action_taken`, `rejected`, …).
    pub status: String,
    /// Decision (to the reporting person).
    #[serde(default)]
    pub decision: Option<String>,
    /// Structured decision (spec §10, change 2027-01-J): measure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// `illegal` or `terms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<String>,
    /// Legal basis or clause.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

/// Body of `POST {admin}/feedback/{id}/reply`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedbackReply {
    /// Text of the reply.
    pub text: String,
    /// Displayed name (default: name of the store).
    #[serde(default)]
    pub name: Option<String>,
}

/// Version of the duties checklist before enabling text feedback.
pub const DUTIES_VERSION: &str = "2027-01";

/// Checklist items (all must be confirmed). Not legal advice.
pub const DUTIES: &[&str] = &[
    "notice_action",
    "statements",
    "complaints",
    "transparency",
    "uk_osa",
    "moderation",
    "youth",
];

/// Body of `POST {admin}/feedback/duties`: the operator confirms the checklist
/// before Studio enables review texts, comments or replies (audit log).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedbackDuties {
    /// Version of the checklist ([`DUTIES_VERSION`]).
    pub version: String,
    /// Confirmed items ([`DUTIES`]).
    pub confirmed: Vec<String>,
    /// Enabled text kinds: `reviews`, `comments`, `replies_all`.
    pub kinds: Vec<String>,
}

impl FeedbackDuties {
    /// All items confirmed, only known values.
    pub fn complete(&self) -> bool {
        self.version == DUTIES_VERSION
            && DUTIES.iter().all(|d| self.confirmed.iter().any(|c| c == d))
            && self.confirmed.iter().all(|c| DUTIES.contains(&c.as_str()))
            && self
                .kinds
                .iter()
                .all(|k| ["reviews", "comments", "replies_all"].contains(&k.as_str()))
    }
}

/// Body of `POST {admin}/feedback/appeals/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppealResolution {
    /// `upheld` or `reversed`.
    pub outcome: String,
    /// Reasoning.
    pub reason: String,
}

/// Body of `PUT {admin}/spaces/{id}/keys` (level "server").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceKeysPut {
    /// Key per epoch (Base64, 32 bytes).
    pub keys: Vec<fsip_protocol::spaces::EpochKey>,
}

/// `PUT {admin}/offers/{id}`: offer for `commerce` (gross price required for consumers).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OfferPut {
    /// Offer as in `{pub}/offers/{id}`.
    pub offer: serde_json::Value,
    /// Tax rate in percent (decimal string).
    pub tax_rate: String,
    /// Rights on purchase.
    #[serde(default = "default_grant")]
    pub grants: Vec<String>,
    /// Kind of item (for market rules, change 2027-01-I).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_kind: Option<String>,
    /// Edition (`demo`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<String>,
    /// Bundle: included items (one entitlement each on purchase).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bundle: Vec<String>,
}

/// `POST {admin}/markets/acknowledge`: the operator's confirmation to unlock a high-risk
/// country (change 2027-01-I, 4.7 item 4). Role `owner` only; the entry
/// goes into the audit log. The unlock itself is in the server manifest
/// (`markets.unlocked`) and only takes effect with the next publication.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarketAcknowledge {
    /// Country (`RU`).
    pub code: String,
    /// Name of the confirming person.
    pub name: String,
    /// `unlock` or `lock`.
    pub action: String,
    /// Version of the profile whose warning was shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_version: Option<String>,
}

/// Response to [`MarketAcknowledge`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarketAcknowledged {
    /// Country.
    pub code: String,
    /// Time (RFC 3339).
    pub at: String,
}
