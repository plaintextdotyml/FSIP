//! Staging folder and atomic switch-over (spec §7 "Install vocabulary", client guide §3).
//!
//! Layout next to the install folder `X`:
//! * `X.fsip-staging`: the new version is built and verified here,
//! * `X.fsip-previous`: the old version until the first successful start.
//!
//! Switch-over = two `rename` calls on the same file system. If the process aborts exactly
//! in between, [`Staging::recover`] restores the old state.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::paths::SafeRelPath;

/// Staging for an install folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staging {
    install: PathBuf,
    staging: PathBuf,
    previous: PathBuf,
}

fn sibling(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

impl Staging {
    /// Staging for the install folder `install_dir`.
    pub fn new(install_dir: impl Into<PathBuf>) -> Self {
        let install = install_dir.into();
        Self {
            staging: sibling(&install, ".fsip-staging"),
            previous: sibling(&install, ".fsip-previous"),
            install,
        }
    }

    /// Install folder.
    pub fn install_dir(&self) -> &Path {
        &self.install
    }

    /// Staging folder.
    pub fn staging_dir(&self) -> &Path {
        &self.staging
    }

    /// Folder of the previous version.
    pub fn previous_dir(&self) -> &Path {
        &self.previous
    }

    /// Creates the staging folder. Existing content is kept (resume after abort, client guide §3).
    pub fn prepare(&self) -> io::Result<()> {
        fs::create_dir_all(&self.staging)
    }

    /// Target of a path in staging.
    pub fn staged_path(&self, rel: &SafeRelPath) -> PathBuf {
        rel.join_to(&self.staging)
    }

    /// Takes an unchanged file from the installed version (delta update).
    pub fn reuse_from_install(&self, rel: &SafeRelPath) -> io::Result<()> {
        let from = rel.join_to(&self.install);
        let to = self.staged_path(rel);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(from, to).map(|_| ())
    }

    /// Switches over atomically: installed → previous version, staging → installed.
    /// An older previous version is removed first.
    pub fn commit(&self) -> io::Result<()> {
        if !self.staging.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "staging folder missing",
            ));
        }
        if exists(&self.previous) {
            fs::remove_dir_all(&self.previous)?;
        }
        let had_install = exists(&self.install);
        if had_install {
            fs::rename(&self.install, &self.previous)?;
        }
        if let Err(e) = fs::rename(&self.staging, &self.install) {
            if had_install {
                // Restore the old state.
                let _ = fs::rename(&self.previous, &self.install);
            }
            return Err(e);
        }
        Ok(())
    }

    /// Returns to the previous version (first start after an update failed, client guide §3).
    pub fn rollback(&self) -> io::Result<()> {
        if !exists(&self.previous) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "no previous version",
            ));
        }
        let failed = sibling(&self.install, ".fsip-failed");
        if exists(&failed) {
            fs::remove_dir_all(&failed)?;
        }
        if exists(&self.install) {
            fs::rename(&self.install, &failed)?;
        }
        fs::rename(&self.previous, &self.install)?;
        fs::remove_dir_all(&failed).or_else(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(e)
            }
        })
    }

    /// Removes the previous version (after the first successful start).
    pub fn finalize(&self) -> io::Result<()> {
        if exists(&self.previous) {
            fs::remove_dir_all(&self.previous)?;
        }
        Ok(())
    }

    /// Discards the staging.
    pub fn discard(&self) -> io::Result<()> {
        if exists(&self.staging) {
            fs::remove_dir_all(&self.staging)?;
        }
        Ok(())
    }

    /// Restores the old state after a crash between the two `rename` calls.
    /// Returns `true` if something was repaired.
    pub fn recover(&self) -> io::Result<bool> {
        if !exists(&self.install) && exists(&self.previous) {
            fs::rename(&self.previous, &self.install)?;
            return Ok(true);
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_rollback_finalize() {
        let dir = tempfile::tempdir().unwrap();
        let s = Staging::new(dir.path().join("app"));
        // Initial install
        s.prepare().unwrap();
        fs::write(s.staging_dir().join("v"), "1").unwrap();
        s.commit().unwrap();
        assert_eq!(fs::read_to_string(s.install_dir().join("v")).unwrap(), "1");
        // Update
        s.prepare().unwrap();
        fs::write(s.staging_dir().join("v"), "2").unwrap();
        s.commit().unwrap();
        assert_eq!(fs::read_to_string(s.install_dir().join("v")).unwrap(), "2");
        assert_eq!(fs::read_to_string(s.previous_dir().join("v")).unwrap(), "1");
        // first start failed
        s.rollback().unwrap();
        assert_eq!(fs::read_to_string(s.install_dir().join("v")).unwrap(), "1");
        assert!(!s.previous_dir().exists());
        // crash between the renames
        fs::rename(s.install_dir(), s.previous_dir()).unwrap();
        assert!(s.recover().unwrap());
        assert_eq!(fs::read_to_string(s.install_dir().join("v")).unwrap(), "1");
        s.finalize().unwrap();
        s.discard().unwrap();
    }
}
