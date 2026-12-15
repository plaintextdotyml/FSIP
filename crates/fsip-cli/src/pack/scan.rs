//! Reading a build folder: files and relative symlinks with checked paths (spec §7).

use std::fs;
use std::path::{Path, PathBuf};

use fsip_delivery::paths::{SafeRelPath, check_symlink_target};

use crate::error::{CliError, IoContext, Result};

/// An entry of the build folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceEntry {
    /// Regular file.
    File {
        /// Relative path with `/`.
        rel: String,
        /// Absolute path.
        abs: PathBuf,
        /// Executable.
        exec: bool,
    },
    /// Symbolic link with a relative target inside the folder.
    Symlink {
        /// Relative path.
        rel: String,
        /// Target as stored.
        target: String,
    },
}

impl SourceEntry {
    /// Relative path.
    pub fn rel(&self) -> &str {
        match self {
            Self::File { rel, .. } | Self::Symlink { rel, .. } => rel,
        }
    }
}

/// Reads `root` recursively, sorted by path. Other file kinds (devices, sockets)
/// and links pointing outside are rejected.
pub fn scan(root: &Path) -> Result<Vec<SourceEntry>> {
    if !root.is_dir() {
        return Err(CliError::Usage(format!(
            "{} is not a folder",
            root.display()
        )));
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    out.sort_by(|a, b| a.rel().cmp(b.rel()));
    if out.is_empty() {
        return Err(CliError::Usage(format!("{} is empty", root.display())));
    }
    Ok(out)
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<SourceEntry>) -> Result<()> {
    for e in fs::read_dir(dir).at(dir)? {
        let e = e.at(dir)?;
        let path = e.path();
        let rel_os = path
            .strip_prefix(root)
            .map_err(|_| CliError::Usage(format!("{} outside the build folder", path.display())))?;
        let rel = rel_os
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let safe = SafeRelPath::parse(&rel)
            .map_err(|e| CliError::Usage(format!("path {rel:?} not allowed: {e}")))?;
        let meta = fs::symlink_metadata(&path).at(&path)?;
        let ft = meta.file_type();
        if ft.is_symlink() {
            let target = fs::read_link(&path).at(&path)?;
            let target = target.to_string_lossy().replace('\\', "/");
            check_symlink_target(&safe, &target).map_err(|e| {
                CliError::Usage(format!("symlink {rel} → {target} not allowed: {e}"))
            })?;
            out.push(SourceEntry::Symlink { rel, target });
        } else if ft.is_dir() {
            walk(root, &path, out)?;
        } else if ft.is_file() {
            out.push(SourceEntry::File {
                rel,
                exec: is_exec(&meta),
                abs: path,
            });
        } else {
            return Err(CliError::Usage(format!(
                "{rel}: only files, folders and relative symlinks allowed"
            )));
        }
    }
    Ok(())
}

#[cfg(unix)]
fn is_exec(m: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    m.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_exec(_m: &fs::Metadata) -> bool {
    false
}
