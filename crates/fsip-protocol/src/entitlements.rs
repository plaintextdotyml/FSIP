//! Entitlements and content keys (spec §8).

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::common::{Cnf, ItemId};
use crate::enums::{EndedReason, EntitlementSource, EntitlementState, Grant, OnRevoke};
use crate::error::ProtocolError;
use crate::hash::{ServerId, Sha256Hash};
use crate::time::UtcTime;

/// Signed head of `GET {me}/entitlements` (role `entitlements`); also the response of `redeem`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitlementsHead {
    /// Server-ID.
    pub aud: ServerId,
    /// User.
    pub sub: String,
    /// Device binding (absent with `api_key`).
    pub cnf: Option<Cnf>,
    /// Increases with every change.
    pub revision: u64,
    /// Issued.
    pub issued_at: Option<UtcTime>,
    /// Expiry.
    pub expires: UtcTime,
    /// Offline validity (missing = `expires`).
    pub offline_until: Option<UtcTime>,
    /// Hash of the list.
    pub items_hash: Sha256Hash,
    /// Seed for rollouts.
    pub rollout_seed: Option<String>,
    /// State of the notices (`notices@1`), increasing.
    pub notices_seq: Option<u64>,
}

impl EntitlementsHead {
    /// Effective offline end.
    pub fn effective_offline_until(&self) -> UtcTime {
        self.offline_until.unwrap_or(self.expires)
    }
}

/// List `{me}/entitlements/items/{hash}` (hash-bound only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitlementsItems {
    /// Entitlements.
    pub items: Vec<Entitlement>,
    /// Access areas (`spaces@1`); sits next to `items` so older clients skip it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spaces: Vec<crate::spaces::SpaceEntitlement>,
}

impl EntitlementsItems {
    /// Entitlement for an item.
    pub fn for_item(&self, item: &ItemId) -> Option<&Entitlement> {
        self.items.iter().find(|e| &e.item == item)
    }

    /// Checks the rules from spec §8: an entry with `state: "ended"` MUST carry `ended_reason`
    /// and `ended_at` and has an empty `grant`.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        for e in &self.items {
            e.validate()?;
        }
        Ok(())
    }
}

/// An entitlement.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entitlement {
    /// Item.
    pub item: ItemId,
    /// Rights.
    pub grant: Vec<Grant>,
    /// Origin.
    pub source: EntitlementSource,
    /// Channels.
    pub channels: Option<Vec<String>>,
    /// Valid until (`null` = unlimited).
    pub valid_until: Option<UtcTime>,
    /// Behavior on revocation (`keep` default, `remove`; `lock` and unknown values like `keep`).
    pub on_revoke: Option<OnRevoke>,
    /// External license server.
    pub seat: Option<Seat>,
    /// State (`active` default, `ended`).
    pub state: Option<EntitlementState>,
    /// Reason for the end (REQUIRED with `ended`).
    pub ended_reason: Option<EndedReason>,
    /// Time of the end (REQUIRED with `ended`).
    pub ended_at: Option<UtcTime>,
}

impl Entitlement {
    /// Does the entitlement include the right?
    pub fn has(&self, g: &Grant) -> bool {
        self.is_active() && self.grant.contains(g)
    }

    /// Valid at the given time (use secured time)?
    pub fn is_valid_at(&self, now: UtcTime) -> bool {
        self.valid_until.is_none_or(|v| now < v)
    }

    /// Does the right exist according to the list (`state` missing or `active`)? An unknown
    /// state is conservatively not treated as active.
    pub fn is_active(&self) -> bool {
        matches!(self.state, None | Some(EntitlementState::Active))
    }

    /// Effective behavior on revocation (spec §8).
    pub fn on_revoke_effective(&self) -> OnRevoke {
        OnRevoke::effective(self.on_revoke.as_ref())
    }

    /// Rules from spec §8 for one entry.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if matches!(self.state, Some(EntitlementState::Ended)) {
            if self.ended_reason.is_none() || self.ended_at.is_none() {
                return Err(ProtocolError::Invalid(format!(
                    "entitlement {}: `ended` without `ended_reason`/`ended_at`",
                    self.item
                )));
            }
            if self.grant.iter().any(Grant::is_known) {
                return Err(ProtocolError::Invalid(format!(
                    "entitlement {}: `ended` with rights",
                    self.item
                )));
            }
        }
        Ok(())
    }
}

/// External license server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    /// URL.
    pub license_url: String,
}

/// `GET {me}/keys/{item}` (role `entitlements`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeysFile {
    /// Server-ID.
    pub aud: ServerId,
    /// User.
    pub sub: String,
    /// Device binding.
    pub cnf: Option<Cnf>,
    /// Item.
    pub item: ItemId,
    /// Keys.
    pub keys: Vec<ContentKeyEntry>,
    /// Expiry (schema assumption).
    pub expires: Option<UtcTime>,
}

/// A content key.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentKeyEntry {
    /// Key ID.
    pub key_id: String,
    /// 32 Bytes in Base64.
    pub key: String,
}

impl std::fmt::Debug for ContentKeyEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never write keys to logs (client guide §2).
        f.debug_struct("ContentKeyEntry")
            .field("key_id", &self.key_id)
            .finish_non_exhaustive()
    }
}
