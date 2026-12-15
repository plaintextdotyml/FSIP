//! Release list `{pub}/releases/{hash}.json` (spec §7).

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;
use sha2::{Digest, Sha256};

use crate::blocks::Blocks;
use crate::common::ItemId;
use crate::enums::{Arch, Os, UpdatePolicyType};
use crate::error::ProtocolError;
use crate::hash::Sha256Hash;
use crate::time::UtcTime;

/// Release list of an item (role `targets`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseList {
    /// Item.
    pub item: ItemId,
    /// Version of the file.
    pub version: u64,
    /// Channel for releases without `channel`.
    pub default_channel: Option<String>,
    /// Releases.
    pub releases: Vec<Release>,
    /// Blocked `seq` values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked: Vec<u64>,
}

impl ReleaseList {
    /// Channel of a release (missing = `default_channel`, spec §7).
    pub fn channel_of<'a>(&'a self, release: &'a Release) -> Option<&'a str> {
        release
            .channel
            .as_deref()
            .or(self.default_channel.as_deref())
    }

    /// Is the release blocked?
    pub fn is_revoked(&self, seq: u64) -> bool {
        self.revoked.contains(&seq)
    }

    /// Release with this `seq`.
    pub fn by_seq(&self, seq: u64) -> Option<&Release> {
        self.releases.iter().find(|r| r.seq == seq)
    }

    /// `seq` unique; without `default_channel` every release must name a channel.
    pub fn validate_structure(&self) -> Result<(), ProtocolError> {
        let mut seqs: Vec<u64> = self.releases.iter().map(|r| r.seq).collect();
        seqs.sort_unstable();
        if seqs.windows(2).any(|w| w.first() == w.get(1)) {
            return Err(ProtocolError::Invalid(
                "seq in the release list is not unique".into(),
            ));
        }
        if self.default_channel.is_none() && self.releases.iter().any(|r| r.channel.is_none()) {
            return Err(ProtocolError::Invalid(
                "release without a channel and without default_channel".into(),
            ));
        }
        Ok(())
    }

    /// Newest non-blocked release in the channel that applies to the rollout group.
    pub fn latest_for(&self, channel: &str, group: u8) -> Option<&Release> {
        self.releases
            .iter()
            .filter(|r| self.channel_of(r) == Some(channel))
            .filter(|r| !self.is_revoked(r.seq))
            .filter(|r| r.applies_to_group(group))
            .max_by_key(|r| r.seq)
    }
}

/// Ein Release.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Release {
    /// Sequential number, unique per item, increasing across all channels.
    pub seq: u64,
    /// Display version.
    pub version: String,
    /// Channel.
    pub channel: Option<String>,
    /// Published.
    pub released_at: Option<UtcTime>,
    /// Pre-download; keys only from this time on.
    pub release_at: Option<UtcTime>,
    /// Update rule.
    pub update_policy: Option<UpdatePolicy>,
    /// Rollout.
    pub rollout: Option<Rollout>,
    /// Targets.
    pub targets: Vec<ReleaseTarget>,
    /// Changelog.
    pub changelog: Option<Vec<ChangelogEntry>>,
}

impl Release {
    /// Does the release apply to this rollout group (0–99)?
    ///
    /// `required` and `security` apply to all devices in the channel (spec §7).
    pub fn applies_to_group(&self, group: u8) -> bool {
        let mandatory = self.update_policy.as_ref().is_some_and(|p| {
            matches!(
                p.policy_type,
                UpdatePolicyType::Required | UpdatePolicyType::Security
            )
        });
        mandatory
            || self
                .rollout
                .as_ref()
                .is_none_or(|r| u32::from(group) < r.percent)
    }

    /// Target for the platform: exact, then `any`.
    pub fn target_for(&self, os: &Os, arch: &Arch) -> Option<&ReleaseTarget> {
        let fits = |t: &ReleaseTarget, exact: bool| {
            let os_ok = &t.os == os || (!exact && t.os == Os::Any);
            let arch_ok = &t.arch == arch || (!exact && t.arch == Arch::Any);
            os_ok && arch_ok
        };
        self.targets
            .iter()
            .find(|t| fits(t, true))
            .or_else(|| self.targets.iter().find(|t| fits(t, false)))
    }
}

/// Rollout group (spec §7): first two bytes of SHA-256(seed ‖ item ID ‖ seq) as
/// a number (big-endian) modulo 100.
///
/// `seq` goes in as a decimal string (assumption: the spec does not define the encoding of
/// `seq` in the hash), seed and item ID as UTF-8, without separators.
pub fn rollout_group(seed: &str, item: &ItemId, seq: u64) -> u8 {
    let mut h = Sha256::new();
    h.update(seed.as_bytes());
    h.update(item.as_str().as_bytes());
    h.update(seq.to_string().as_bytes());
    let d = h.finalize();
    let v = u16::from_be_bytes([d[0], d[1]]);
    // v % 100 < 100 always fits into u8.
    u8::try_from(v % 100).unwrap_or(0)
}

/// Update rule.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdatePolicy {
    /// Kind.
    #[serde(rename = "type")]
    pub policy_type: UpdatePolicyType,
    /// Deadline with `required_by`.
    pub deadline: Option<UtcTime>,
}

/// Rollout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rollout {
    /// Share 0–100.
    pub percent: u32,
}

/// Target of a release.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseTarget {
    /// Operating system.
    pub os: Os,
    /// Architecture.
    pub arch: Arch,
    /// Minimum operating system version.
    pub min_os: Option<String>,
    /// Maximum version.
    pub max_os: Option<String>,
    /// Linux libc (`glibc` with version or `musl`).
    pub libc: Option<serde_json::Value>,
    /// Required features (e.g. `hyper-v`).
    pub requires_features: Option<Vec<String>>,
    /// Emulation allowed (Rosetta).
    pub emulation_ok: Option<bool>,
    /// System dependencies.
    pub system_dependencies: Option<Vec<serde_json::Value>>,
    /// Permissions.
    pub permissions: Option<Vec<String>>,
    /// Hash of the release manifest (head, DSSE file).
    pub manifest: Sha256Hash,
}

/// Changelog entry.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangelogEntry {
    /// Category, e.g. `security`.
    pub category: Option<String>,
    /// Content.
    pub blocks: Blocks,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollout_group_is_stable() {
        let g = rollout_group("seed", &ItemId::new("de.firma.tool"), 42);
        assert!(g < 100);
        assert_eq!(g, rollout_group("seed", &ItemId::new("de.firma.tool"), 42));
    }
}
