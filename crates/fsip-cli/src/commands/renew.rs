//! `fsip renew`: re-sign the timestamp (and the snapshot if needed) before it expires (server guide §1, appendix B3).

use std::path::Path;

use fsip_protocol::UtcTime;
use fsip_protocol::limits::EXPIRY_WARNING_DAYS;

use crate::error::{CliError, Result};
use crate::fsutil;
use crate::keystore::Passphrases;
use crate::project::Project;
use crate::publish::online::{SnapshotMode, record_history, snapshot_step, timestamp_step};
use crate::publish::output::Output;
use crate::publish::{load_state, retention};

/// Result.
#[derive(Debug, Clone)]
pub struct RenewReport {
    /// Neue Timestamp-Version.
    pub timestamp_version: u64,
    /// Expiry of the timestamp.
    pub timestamp_expires: UtcTime,
    /// Snapshot reissued?
    pub new_snapshot: bool,
    /// Expiry of the snapshot.
    pub snapshot_expires: UtcTime,
    /// Notices.
    pub warnings: Vec<String>,
}

/// Runs `fsip renew`.
pub fn run(
    p: &Project,
    out_dir: &Path,
    force_snapshot: bool,
    pw: &mut Passphrases,
) -> Result<RenewReport> {
    if p.config.online.timestamp == crate::config::OnlineSigner::Server {
        return Err(CliError::Usage(
            "the server renews the timestamp ([online] timestamp = \"server\"); `fsip renew` is not needed"
                .into(),
        ));
    }
    let now = UtcTime::now_system();
    let mut state = load_state(p)?;
    let files = state
        .snapshot
        .as_ref()
        .map(|s| s.files.clone())
        .ok_or_else(|| CliError::Usage("nothing published yet: run `fsip publish` first".into()))?;
    let snapshot_key = p.role_key("snapshot", pw)?;
    let timestamp_key = p.role_key("timestamp", pw)?;
    let mut out = Output::new(out_dir, &p.config.endpoints)?;
    let mode = if force_snapshot {
        SnapshotMode::Always
    } else {
        SnapshotMode::IfNeeded
    };
    let new_snapshot = snapshot_step(p, &mut state, files, &snapshot_key, &mut out, mode, now)?;
    let ts = timestamp_step(p, &mut state, &timestamp_key, &mut out, now)?;
    // Paths of the (possibly new) snapshot: previous files plus newly written ones.
    if let Some(prev) = state.history.last().cloned() {
        out.paths.extend(prev.paths);
    }
    record_history(&mut state, &out);
    retention::live_paths(&mut state, now);
    fsutil::write_json_pretty(&p.state_path(), &state)?;

    let mut warnings = Vec::new();
    let (_, _, root) = p.latest_root()?;
    if root.expires.unix() - now.unix() < i64::from(EXPIRY_WARNING_DAYS) * 86_400 {
        warnings.push(format!("root expires on {}", root.expires));
    }
    let snapshot_expires = state
        .snapshot
        .as_ref()
        .map_or(ts.expires, |s| s.root.expires);
    Ok(RenewReport {
        timestamp_version: ts.version,
        timestamp_expires: ts.expires,
        new_snapshot,
        snapshot_expires,
        warnings,
    })
}
