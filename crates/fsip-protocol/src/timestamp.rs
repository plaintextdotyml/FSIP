//! Timestamp `{pub}/timestamp.json` (A4).

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::common::FileRef;
use crate::enums::ServerStatus;
use crate::text::LocalizedText;
use crate::time::UtcTime;

/// Content of the timestamp (role `timestamp`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timestamp {
    /// Version, MUST NOT decrease.
    pub version: u64,
    /// Expiry.
    pub expires: UtcTime,
    /// Signed server time (secured time, spec §4).
    pub server_time: Option<UtcTime>,
    /// Current snapshot root.
    pub snapshot: FileRef,
    /// Status.
    pub status: Option<ServerStatus>,
    /// Message of the day.
    pub motd: Option<LocalizedText>,
    /// Maintenance window.
    pub maintenance: Option<Maintenance>,
    /// Polling interval.
    pub poll: Option<Poll>,
    /// Version of the current root (B.4, MAY).
    pub root_version: Option<u64>,
    /// Version of the server manifest (B.4, MAY).
    pub manifest_version: Option<u64>,
    /// Pointers to area snapshots (`realms@1`: only `members`).
    pub realms: Option<std::collections::BTreeMap<String, FileRef>>,
    /// Security notice without names (B.4, MAY).
    pub advisory: Option<Advisory>,
}

/// Voluntary notice: there are security-relevant releases that only signed-in
/// accounts see (spec §4 `advisory`). Reveals nothing about individual items.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Advisory {
    /// Level; in this version only `security`.
    pub level: String,
    /// Since when.
    pub since: Option<UtcTime>,
}

/// The only area ID of this version (spec §6 "Members area").
pub const MEMBERS_REALM: &str = "members";

impl Timestamp {
    /// Pointer to the `members` area; other area IDs are reserved and
    /// ignored.
    pub fn members_pointer(&self) -> Option<&FileRef> {
        self.realms.as_ref().and_then(|r| r.get(MEMBERS_REALM))
    }

    /// Does the server report security updates for signed-in accounts?
    pub fn security_advisory(&self) -> bool {
        self.advisory
            .as_ref()
            .is_some_and(|a| a.level == "security")
    }
}

/// Maintenance window.
#[skip_serializing_none]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Maintenance {
    /// Start.
    pub from: UtcTime,
    /// End.
    pub to: Option<UtcTime>,
}

/// Polling interval (spec §9).
#[skip_serializing_none]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Poll {
    /// Minimum interval in seconds.
    pub min_seconds: Option<u64>,
    /// Maximum interval in seconds.
    pub max_seconds: Option<u64>,
    /// Minimum interval for clients that do not show the server in the foreground (B.3).
    pub background_seconds: Option<u64>,
}

/// Lower limit for `poll.background_seconds` (B.3).
pub const BACKGROUND_SECONDS_MIN: u64 = 3600;
/// Upper limit for `poll.background_seconds` (B.3).
pub const BACKGROUND_SECONDS_MAX: u64 = 604_800;
/// Interval of the reference client for background polls (6 hours).
pub const REFERENCE_BACKGROUND_SECONDS: u64 = 21_600;

/// Lower limit for polls independent of the server (spec §9).
pub const MIN_POLL_SECONDS: u64 = 60;
/// Upper limit for background polls (spec §9: at most hourly).
pub const BACKGROUND_POLL_SECONDS: u64 = 3600;

impl Poll {
    /// Interval for background polls: the larger of the own interval and
    /// `background_seconds` (clamped to 3,600 to 604,800, B.3).
    pub fn background_interval(this: Option<&Self>, own_seconds: u64) -> u64 {
        let server = this
            .and_then(|p| p.background_seconds)
            .map(|s| s.clamp(BACKGROUND_SECONDS_MIN, BACKGROUND_SECONDS_MAX))
            .unwrap_or(0);
        own_seconds.max(server).max(BACKGROUND_SECONDS_MIN)
    }

    /// Effective interval `(min, max)` in seconds per the rules from spec §9.
    pub fn effective_bounds(&self, background: bool) -> (u64, u64) {
        let min = self.min_seconds.unwrap_or(300).max(MIN_POLL_SECONDS);
        let max = self.max_seconds.unwrap_or(900).max(min);
        if background {
            let b = min.max(BACKGROUND_POLL_SECONDS);
            (b, max.max(b))
        } else {
            (min, max)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_interval() {
        let p = Poll {
            min_seconds: None,
            max_seconds: None,
            background_seconds: Some(86_400),
        };
        assert_eq!(Poll::background_interval(Some(&p), 21_600), 86_400);
        assert_eq!(Poll::background_interval(None, 21_600), 21_600);
        let tiny = Poll {
            background_seconds: Some(10),
            ..p
        };
        // Below 3,600, 3,600 applies; the own interval stays if larger.
        assert_eq!(Poll::background_interval(Some(&tiny), 600), 3_600);
        let huge = Poll {
            background_seconds: Some(10_000_000),
            ..p
        };
        assert_eq!(Poll::background_interval(Some(&huge), 21_600), 604_800);
    }
}
