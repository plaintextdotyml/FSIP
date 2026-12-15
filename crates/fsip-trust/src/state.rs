//! Persisted verification state of a server (monotonicity, secured time).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{Result, TrustError};
use crate::secure_time::TimeState;

/// Highest values seen from a server. Storable as JSON (appendix B2: local
/// database, writable only by admins in managed mode).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerTrustState {
    /// Version of the server manifest.
    pub server_manifest_version: Option<u64>,
    /// Version of the timestamp.
    pub timestamp_version: Option<u64>,
    /// Version of the snapshot root.
    pub snapshot_version: Option<u64>,
    /// Version per logical name (`targets` files).
    #[serde(default)]
    pub file_versions: BTreeMap<String, u64>,
    /// Highest `seq` per item and channel (spec §7).
    #[serde(default)]
    pub max_seq: BTreeMap<String, BTreeMap<String, u64>>,
    /// Highest `revision` of the entitlements head (spec §8).
    pub entitlements_revision: Option<u64>,
    /// Secured time (spec §4).
    #[serde(default)]
    pub time: TimeState,
}

/// Checks "not lower than stored".
pub fn check_not_lower(what: &str, stored: Option<u64>, found: u64) -> Result<()> {
    match stored {
        Some(s) if found < s => Err(TrustError::Rollback {
            what: what.to_owned(),
            stored: s,
            found,
        }),
        _ => Ok(()),
    }
}

impl ServerTrustState {
    /// Checks a `seq` against the highest in the same channel (spec §7) without storing it.
    pub fn check_seq(&self, item: &str, channel: &str, seq: u64) -> Result<()> {
        let stored = self.max_seq.get(item).and_then(|m| m.get(channel)).copied();
        check_not_lower(&format!("seq {item}/{channel}"), stored, seq)
    }

    /// Checks and records a `seq`.
    pub fn record_seq(&mut self, item: &str, channel: &str, seq: u64) -> Result<()> {
        self.check_seq(item, channel, seq)?;
        let entry = self
            .max_seq
            .entry(item.to_owned())
            .or_default()
            .entry(channel.to_owned())
            .or_insert(seq);
        *entry = (*entry).max(seq);
        Ok(())
    }

    /// Checks the version of a `targets` file without storing it.
    pub fn check_file_version(&self, name: &str, version: u64) -> Result<()> {
        check_not_lower(name, self.file_versions.get(name).copied(), version)
    }

    /// Records the version of a `targets` file.
    pub fn record_file_version(&mut self, name: &str, version: u64) -> Result<()> {
        self.check_file_version(name, version)?;
        self.file_versions.insert(name.to_owned(), version);
        Ok(())
    }
}
