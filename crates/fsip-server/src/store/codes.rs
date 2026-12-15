//! Redeem codes with properties (spec §8 "Redeeming", spec §14 `redeem-codes`, change 2027-01-J).
//!
//! Codes are stored at the server only as hashes; passphrases only as Argon2id hashes (PHC). A
//! batch (`batch`) carries the properties; every code counts its own redemptions.

use fsip_protocol::{Grant, ItemId, OnRevoke, UtcTime};
use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;
use sha2::{Digest, Sha256};

use super::StoreResult;

/// An entitlement granted by a code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeGrant {
    /// Item.
    pub item: ItemId,
    /// Rights (default `download`).
    #[serde(default = "default_grant")]
    pub grant: Vec<Grant>,
}

fn default_grant() -> Vec<Grant> {
    vec![Grant::Download]
}

/// Properties of a batch.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeBatch {
    /// ID (`rb_` + 128 random bits).
    pub id: String,
    /// The operator's label.
    pub label: String,
    /// Created.
    pub created_at: UtcTime,
    /// What the code grants.
    pub items: Vec<CodeGrant>,
    /// Access areas the code opens (`spaces@1`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spaces: Vec<String>,
    /// Number of codes.
    pub count: u32,
    /// Redemptions per code (different holders).
    pub max_redemptions: u32,
    /// Allowed holders: `account`, `device`.
    pub holders: Vec<String>,
    /// Redeemable from.
    pub redeem_from: Option<UtcTime>,
    /// Redeemable until.
    pub redeem_until: Option<UtcTime>,
    /// Entitlement valid until.
    pub valid_until: Option<UtcTime>,
    /// Entitlement valid for this many days from redemption.
    pub valid_for_days: Option<u32>,
    /// Argon2id hash of the passphrase (PHC string), never in plaintext.
    pub passphrase_hash: Option<String>,
    /// Transferable (device → account, `device@1`).
    #[serde(default = "yes")]
    pub transferable: bool,
    /// Behavior on revocation.
    pub on_revoke: Option<OnRevoke>,
    /// Whole batch withdrawn.
    pub revoked_at: Option<UtcTime>,
}

fn yes() -> bool {
    true
}

impl CodeBatch {
    /// May the holder (`account`/`device`) redeem?
    pub fn allows(&self, holder_kind: &str) -> bool {
        self.holders.iter().any(|h| h == holder_kind)
    }

    /// Is `now` inside the redemption window?
    pub fn in_window(&self, now: UtcTime) -> bool {
        self.redeem_from.is_none_or(|f| now >= f) && self.redeem_until.is_none_or(|u| now < u)
    }

    /// End of the entitlement on redemption at `now`: the earlier of `valid_until` and
    /// `now + valid_for_days`.
    pub fn right_until(&self, now: UtcTime) -> Option<UtcTime> {
        let by_days = self
            .valid_for_days
            .map(|d| now.plus_seconds(i64::from(d) * 86_400));
        match (self.valid_until, by_days) {
            (Some(a), Some(b)) => Some(if a < b { a } else { b }),
            (a, b) => a.or(b),
        }
    }
}

/// A code when looked up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeRecord {
    /// Batch.
    pub batch: CodeBatch,
    /// Withdrawn individually.
    pub revoked: bool,
    /// Paused after too many failed attempts.
    pub paused: bool,
}

/// Outcome of [`RedeemStore::claim`] (atomic).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claim {
    /// Newly redeemed.
    Claimed,
    /// The same holder already redeemed the code.
    Again,
    /// All redemptions used up.
    Exhausted,
    /// Code unknown.
    Unknown,
}

/// Batch with counters (for `GET {admin}/redeem-codes`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchStats {
    /// Properties.
    pub batch: CodeBatch,
    /// Total redemptions.
    pub redemptions: u32,
    /// Individually withdrawn codes.
    pub revoked_codes: u32,
    /// Paused codes.
    pub paused_codes: u32,
}

/// Hash of a normalized code (storage form).
pub fn code_hash(normalized: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"fsip redeem v1|");
    h.update(normalized.as_bytes());
    hex::encode(h.finalize())
}

/// From this many failed attempts per day a code is paused for everyone (plan 1.4).
pub const PAUSE_AFTER_FAILURES: u32 = 1000;

/// Redeem codes. `claim` is atomic: with `max_redemptions` exactly the
/// allowed number of different holders wins.
pub trait RedeemStore: Send + Sync {
    /// Creates a batch with the hashes of its codes.
    fn add_batch(&self, batch: &CodeBatch, hashes: &[String]) -> StoreResult<()>;
    /// Looks up a code.
    fn lookup(&self, hash: &str) -> StoreResult<Option<CodeRecord>>;
    /// Records a redemption for `holder` (Unix seconds `at`).
    fn claim(&self, hash: &str, holder: &str, at: i64) -> StoreResult<Claim>;
    /// Counts a failed attempt (day = Unix days); `true` if the code is now paused.
    fn fail(&self, hash: &str, day: i64) -> StoreResult<bool>;
    /// All batches with counters, newest first.
    fn batches(&self) -> StoreResult<Vec<BatchStats>>;
    /// Withdraws a batch or a single code (`hash`). `None` if unknown;
    /// otherwise the holders of the affected redemptions.
    fn revoke_codes(
        &self,
        batch: &str,
        hash: Option<&str>,
        at: UtcTime,
    ) -> StoreResult<Option<Vec<String>>>;
}

/// Batch from an old entry (`redeem_codes` before 2027-01-J: plaintext code with a
/// ready entitlement). Taken over on opening; the plaintext disappears.
pub(crate) fn legacy_batch(id: &str, e: &fsip_protocol::Entitlement, count: u32) -> CodeBatch {
    CodeBatch {
        id: id.to_owned(),
        label: "Imported codes".into(),
        created_at: UtcTime::from_unix(0).unwrap_or_else(UtcTime::now_system),
        items: vec![CodeGrant {
            item: e.item.clone(),
            grant: e.grant.clone(),
        }],
        spaces: Vec::new(),
        count,
        max_redemptions: 1,
        holders: vec!["account".into()],
        redeem_from: None,
        redeem_until: None,
        valid_until: e.valid_until,
        valid_for_days: None,
        passphrase_hash: None,
        transferable: true,
        on_revoke: e.on_revoke.clone(),
        revoked_at: None,
    }
}

/// ID of a migrated batch: stable per entitlement.
pub(crate) fn legacy_id(entitlement_json: &str) -> String {
    let mut h = Sha256::new();
    h.update(entitlement_json.as_bytes());
    format!("rb_legacy_{}", &hex::encode(h.finalize())[..24])
}
