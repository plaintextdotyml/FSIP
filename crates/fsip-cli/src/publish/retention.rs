//! Retention (spec §6): content-addressed files of an older snapshot stay
//! fetchable as long as it is valid. `--prune` deletes them only afterwards.

use std::collections::BTreeSet;
use std::path::Path;

use fsip_protocol::UtcTime;

use crate::error::{IoContext, Result};
use crate::publish::output::{CONTENT_DIRS, Output};
use crate::publish::state::PublishState;

/// Removes expired entries from the history and returns the paths still needed.
pub fn live_paths(state: &mut PublishState, now: UtcTime) -> BTreeSet<String> {
    let current = state.snapshot.as_ref().map(|s| s.root.version);
    state
        .history
        .retain(|h| h.expires > now || Some(h.version) == current);
    state
        .history
        .iter()
        .flat_map(|h| h.paths.iter().cloned())
        .collect()
}

/// Deletes content-addressed files that no valid snapshot needs anymore.
/// Returns the number of deleted files.
pub fn prune(out: &Output, live: &BTreeSet<String>) -> Result<usize> {
    let mut dirs: Vec<String> = CONTENT_DIRS.iter().map(|d| out.pub_rel(d)).collect();
    dirs.push(out.pub_rel("assets"));
    dirs.push(out.chunk_dir().to_owned());
    let mut removed = 0;
    for rel_dir in dirs {
        let abs = out.abs(&rel_dir);
        if !abs.is_dir() {
            continue;
        }
        removed += prune_dir(&abs, &rel_dir, live)?;
    }
    Ok(removed)
}

fn prune_dir(abs: &Path, rel_dir: &str, live: &BTreeSet<String>) -> Result<usize> {
    let mut removed = 0;
    for e in std::fs::read_dir(abs).at(abs)? {
        let e = e.at(abs)?;
        if !e.file_type().at(e.path())?.is_file() {
            continue;
        }
        let rel = format!("{rel_dir}/{}", e.file_name().to_string_lossy());
        if !live.contains(&rel) {
            std::fs::remove_file(e.path()).at(e.path())?;
            removed += 1;
        }
    }
    Ok(removed)
}
