//! Online roles: snapshot root with tree and delta list (spec §6, §13) and timestamp (spec §4).

use fsip_delivery::tree::{build_tree, diff_files};
use fsip_protocol::timestamp::Poll;
use fsip_protocol::{
    DeltaRef, FileMap, FileRef, PayloadKind, ServerStatus, Snapshot, SnapshotDelta, Timestamp,
    UtcTime,
};
use fsip_trust::KeyPair;
use fsip_trust::sign::sign_json;

use crate::error::Result;
use crate::fsutil;
use crate::project::Project;
use crate::publish::output::Output;
use crate::publish::state::{HistoryEntry, PublishState, SnapshotState};

/// When a snapshot root is reissued even though the files are unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotMode {
    /// Only on changes, a different key or upcoming expiry.
    IfNeeded,
    /// Always (e.g. `fsip renew --snapshot`).
    Always,
}

/// Storage of the delta files in the project (so that a new output folder is complete too).
fn delta_store_path(p: &Project, h: &fsip_protocol::Sha256Hash) -> std::path::PathBuf {
    p.dir
        .join("objects")
        .join("snapshot-delta")
        .join(format!("{}.json", h.to_hex()))
}

/// Issues the snapshot root (or takes over the previous one) and writes the root,
/// nodes and deltas. Updates `state.snapshot`.
pub fn snapshot_step(
    p: &Project,
    state: &mut PublishState,
    files: FileMap,
    key: &KeyPair,
    out: &mut Output,
    mode: SnapshotMode,
    now: UtcTime,
) -> Result<bool> {
    let cfg = &p.config;
    let min_left = i64::from(cfg.expiry.timestamp_days) * 86_400 + 86_400;
    let reusable = state.snapshot.as_ref().is_some_and(|s| {
        mode == SnapshotMode::IfNeeded
            && s.files == files
            && s.signed_by == key.key_id()
            && s.root.fanout == cfg.snapshot.fanout
            && s.root.expires.unix() - now.unix() > min_left
    });
    let root = match (&state.snapshot, reusable) {
        (Some(s), true) => s.root.clone(),
        (prev, _) => new_root(p, prev.as_ref(), &files, now)?,
    };
    // Write nodes (identical on reuse) and deltas.
    if !root.fanout.is_empty() {
        let tree = build_tree(&files, &root.fanout)?;
        for bytes in tree.blobs.values() {
            out.content("snapshot-node", bytes)?;
        }
    }
    for d in &root.deltas {
        let src = delta_store_path(p, &d.hash);
        if src.exists() {
            out.content("snapshot-delta", &fsutil::read(&src)?)?;
        }
    }
    let signed = sign_json(PayloadKind::Snapshot, &root, &[key])?;
    let file_hash = out.content("snapshot", &signed.file)?;
    state.snapshot = Some(SnapshotState {
        root,
        files,
        file_hash,
        signed_by: key.key_id(),
    });
    Ok(!reusable)
}

fn new_root(
    p: &Project,
    prev: Option<&SnapshotState>,
    files: &FileMap,
    now: UtcTime,
) -> Result<Snapshot> {
    let cfg = &p.config;
    let version = prev.map_or(1, |s| s.root.version + 1);
    let mut deltas = Vec::new();
    if let Some(prev) = prev {
        let diff = diff_files(&prev.files, files);
        let mut changes = std::collections::BTreeMap::new();
        for (k, v) in diff.added.into_iter().chain(diff.changed) {
            changes.insert(k, Some(v));
        }
        for k in diff.removed {
            changes.insert(k, None);
        }
        let delta = SnapshotDelta {
            from: prev.root.version,
            to: version,
            files: changes,
        };
        let bytes = fsutil::to_json("snapshot-delta", &delta)?;
        let hash = fsip_protocol::Sha256Hash::of(&bytes);
        fsutil::write_if_missing(&delta_store_path(p, &hash), &bytes)?;
        deltas.push(DeltaRef {
            from: prev.root.version,
            to: version,
            hash,
        });
        deltas.extend(prev.root.deltas.iter().copied());
        deltas.truncate(cfg.snapshot.max_deltas);
    }
    let flat = cfg.snapshot.fanout.is_empty();
    let nodes = if flat {
        None
    } else {
        Some(build_tree(files, &cfg.snapshot.fanout)?.nodes)
    };
    let root = Snapshot {
        version,
        expires: now.plus_seconds(i64::from(cfg.expiry.snapshot_days) * 86_400),
        fanout: cfg.snapshot.fanout.clone(),
        nodes,
        files: flat.then(|| files.clone()),
        deltas,
        realm: None,
        space: None,
        sealed: None,
    };
    root.validate_structure()?;
    Ok(root)
}

/// Issues a new timestamp and writes `{pub}/timestamp.json`.
pub fn timestamp_step(
    p: &Project,
    state: &mut PublishState,
    key: &KeyPair,
    out: &mut Output,
    now: UtcTime,
) -> Result<Timestamp> {
    let snap = state.snapshot.as_ref().ok_or_else(|| {
        crate::error::CliError::Usage("nothing published yet: run `fsip publish` first".into())
    })?;
    let ts = Timestamp {
        version: state.timestamp_version + 1,
        expires: now.plus_seconds(i64::from(p.config.expiry.timestamp_days) * 86_400),
        server_time: Some(now),
        snapshot: FileRef {
            hash: snap.file_hash,
            version: snap.root.version,
        },
        status: Some(ServerStatus::Ok),
        motd: None,
        maintenance: None,
        poll: Some(Poll {
            min_seconds: Some(p.config.poll.min_seconds),
            max_seconds: Some(p.config.poll.max_seconds),
            background_seconds: Some(p.config.poll.background_seconds),
        }),
        root_version: p.latest_root().ok().map(|(n, _, _)| n),
        manifest_version: state.server_manifest.as_ref().map(|m| m.version),
        // Pointer to the `members` area (`realms@1`); the server sets `advisory`.
        realms: state.members.as_ref().and_then(|m| m.pointer).map(|f| {
            std::collections::BTreeMap::from([(fsip_protocol::spaces::MEMBERS.to_owned(), f)])
        }),
        advisory: None,
    };
    let signed = sign_json(PayloadKind::Timestamp, &ts, &[key])?;
    let rel = out.pub_rel("timestamp.json");
    out.mutable(&rel, &signed.file)?;
    state.timestamp_version = ts.version;
    Ok(ts)
}

/// Remembers the paths of the current snapshot for retention.
pub fn record_history(state: &mut PublishState, out: &Output) {
    let Some(s) = &state.snapshot else { return };
    let entry = HistoryEntry {
        version: s.root.version,
        expires: s.root.expires,
        paths: out.paths.clone(),
    };
    match state
        .history
        .iter_mut()
        .find(|h| h.version == entry.version)
    {
        Some(h) => {
            h.expires = entry.expires;
            h.paths.extend(entry.paths);
        }
        None => state.history.push(entry),
    }
}
