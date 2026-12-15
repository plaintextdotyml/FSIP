//! Free space before downloads (client guide §3): better to abort beforehand than to run half full.

use std::path::Path;

use crate::error::{ClientError, Result};

/// Reserve that should stay free after the download (journals, database, temporary files).
pub const RESERVE_BYTES: u64 = 32 * 1024 * 1024;

/// Free space for `path` (or the nearest existing parent folder).
/// `None` if the operating system does not tell.
pub fn available(path: &Path) -> Option<u64> {
    let mut p = Some(path);
    while let Some(dir) = p {
        if dir.exists() {
            return fs4::available_space(dir).ok();
        }
        p = dir.parent();
    }
    None
}

/// Checks whether `needed` bytes plus reserve fit under `path`.
pub fn ensure(path: &Path, needed: u64) -> Result<()> {
    let Some(free) = available(path) else {
        return Ok(());
    };
    let want = needed.saturating_add(RESERVE_BYTES);
    if free < want {
        return Err(ClientError::InsufficientSpace {
            needed: want,
            available: free,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_against_existing_parent_folder() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("does/not/exist/yet");
        assert!(available(&deep).is_some());
        assert!(ensure(&deep, 1).is_ok());
        assert!(matches!(
            ensure(&deep, u64::MAX / 2),
            Err(ClientError::InsufficientSpace { .. })
        ));
    }
}
