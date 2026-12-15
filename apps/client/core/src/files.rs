//! Open content with the system's default app and show the install folder
//! in the file manager.
//!
//! Rules (see `docs/fsip-client.md`, "Opening with the default app"):
//!
//! 1. Only paths **inside the item's install folder**: relative path without
//!    `..` ([`SafeRelPath`]), then canonicalized; a link pointing outside is
//!    rejected.
//! 2. Only **regular files**, no folders (not even `.app` bundles).
//! 3. **No executable files:** extension on the block list
//!    ([`fsip_protocol::manifest::is_blocked_extension`], the same source as
//!    `file_association` in `fsip-install`), on Windows additionally `PATHEXT`,
//!    the execute bit (Unix) or a program or script signature at the start of the file
//!    (ELF, PE `MZ`, Mach-O, `#!`).
//! 4. The client still launches programs only via the signed `launch` entries.
//!
//! Main entry of an item without a path ([`main_entry`]): the only openable
//! file; otherwise in the top folder `index.*`, then `README*`, then `LIESMICH*`; otherwise
//! the user chooses from the list ([`OpenOutcome::Choose`]).

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use fsip_delivery::SafeRelPath;
use fsip_protocol::ServerId;
use fsip_protocol::manifest::{file_extension, is_blocked_extension};
use serde::Serialize;

use crate::core::ClientCore;
use crate::error::{ClientError, Result};
use crate::net::Transport;

/// Maximum number of listed files (selection in the UI).
pub const MAX_LISTED_FILES: usize = 500;
/// Maximum folder depth when listing.
pub const MAX_LIST_DEPTH: usize = 8;

/// Opens files and folders with the system's programs.
pub trait FileOpener: Send + Sync {
    /// Opens a (verified) file with the assigned default app.
    fn open_file(&self, path: &Path) -> Result<()>;
    /// Shows a folder in the file manager (Finder, Explorer, …).
    fn show_dir(&self, dir: &Path) -> Result<()>;
}

/// The system's default apps (Linux `xdg-open`, macOS `open`, Windows
/// `ShellExecute`) via the `open` crate.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemFiles;

impl FileOpener for SystemFiles {
    fn open_file(&self, path: &Path) -> Result<()> {
        open::that_detached(path).map_err(|e| ClientError::io(path.display(), e))
    }
    fn show_dir(&self, dir: &Path) -> Result<()> {
        open::that_detached(dir).map_err(|e| ClientError::io(dir.display(), e))
    }
}

/// Records what should have been opened (tests).
#[derive(Debug, Default)]
pub struct CapturingFiles {
    /// Opened files.
    pub opened: Mutex<Vec<PathBuf>>,
    /// Shown folders.
    pub shown: Mutex<Vec<PathBuf>>,
}

impl CapturingFiles {
    fn push(list: &Mutex<Vec<PathBuf>>, p: &Path) -> Result<()> {
        list.lock()
            .map_err(|_| ClientError::State("lock poisoned".into()))?
            .push(p.to_owned());
        Ok(())
    }
}

impl FileOpener for CapturingFiles {
    fn open_file(&self, path: &Path) -> Result<()> {
        Self::push(&self.opened, path)
    }
    fn show_dir(&self, dir: &Path) -> Result<()> {
        Self::push(&self.shown, dir)
    }
}

impl<F: FileOpener + ?Sized> FileOpener for std::sync::Arc<F> {
    fn open_file(&self, path: &Path) -> Result<()> {
        (**self).open_file(path)
    }
    fn show_dir(&self, dir: &Path) -> Result<()> {
        (**self).show_dir(dir)
    }
}

/// Why a file is not opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum OpenRefusal {
    /// The path points (via `..` or a link) outside the install folder.
    #[error("the path is outside the install folder")]
    Outside,
    /// Folder, device or similar instead of a file.
    #[error("not a file")]
    NotAFile,
    /// Extension on the block list.
    #[error("file type {0} is never opened")]
    BlockedExtension(String),
    /// The extension counts as executable on Windows (`PATHEXT`).
    #[error("file type {0} is executable on this system")]
    SystemExecutable(String),
    /// Execute bit set.
    #[error("executable file; programs start only with Launch")]
    ExecutableBit,
    /// Program or script detected at the start of the file.
    #[error("program or script; programs start only with Launch")]
    ProgramContent,
}

impl OpenRefusal {
    /// Stable code for UI texts.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Outside => "outside",
            Self::NotAFile => "not_a_file",
            Self::BlockedExtension(_) => "blocked_extension",
            Self::SystemExecutable(_) => "system_executable",
            Self::ExecutableBit => "executable_bit",
            Self::ProgramContent => "program_content",
        }
    }
}

/// Result of [`ClientCore::open_content`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpenOutcome {
    /// Opened (path relative to the install folder).
    Opened {
        /// Path.
        path: String,
    },
    /// No unique main entry: the user chooses.
    Choose {
        /// Openable files (relative, `/` as separator).
        files: Vec<String>,
    },
}

/// Checks a relative path and returns the canonical path inside `root`.
pub fn resolve_inside(root: &Path, rel: &str) -> Result<PathBuf> {
    let rel = SafeRelPath::parse(rel)?;
    let root_c = root
        .canonicalize()
        .map_err(|e| ClientError::io(root.display(), e))?;
    let p = rel.join_to(root);
    let p_c = p.canonicalize().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => ClientError::NotFound(rel.to_string()),
        _ => ClientError::io(p.display(), e),
    })?;
    if !p_c.starts_with(&root_c) || p_c == root_c {
        return Err(OpenRefusal::Outside.into());
    }
    Ok(p_c)
}

/// Signatures of executable formats at the start of a file.
const PROGRAM_MAGIC: &[&[u8]] = &[
    b"\x7fELF",
    b"MZ",
    b"#!",
    &[0xfe, 0xed, 0xfa, 0xce],
    &[0xce, 0xfa, 0xed, 0xfe],
    &[0xfe, 0xed, 0xfa, 0xcf],
    &[0xcf, 0xfa, 0xed, 0xfe],
    &[0xca, 0xfe, 0xba, 0xbe],
];

/// Does the start of the file look like a program or script?
pub fn looks_like_program(head: &[u8]) -> bool {
    PROGRAM_MAGIC.iter().any(|m| head.starts_with(m))
}

fn pathext() -> Option<String> {
    if cfg!(windows) {
        std::env::var("PATHEXT").ok()
    } else {
        None
    }
}

#[cfg(unix)]
fn has_exec_bit(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn has_exec_bit(_meta: &std::fs::Metadata) -> bool {
    false
}

/// Checks a file by name, permissions and content (rules 2 and 3). `pathext` is the
/// list from `PATHEXT` (Windows only).
pub fn check_openable(path: &Path, pathext: Option<&str>) -> Result<()> {
    let meta = std::fs::metadata(path).map_err(|e| ClientError::io(path.display(), e))?;
    if !meta.is_file() {
        return Err(OpenRefusal::NotAFile.into());
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    if let Some(ext) = file_extension(&name) {
        if is_blocked_extension(ext) {
            return Err(OpenRefusal::BlockedExtension(ext.to_ascii_lowercase()).into());
        }
        if fsip_install::plan::in_pathext(ext, pathext) {
            return Err(OpenRefusal::SystemExecutable(ext.to_ascii_lowercase()).into());
        }
    }
    if has_exec_bit(&meta) {
        return Err(OpenRefusal::ExecutableBit.into());
    }
    let mut head = [0u8; 4];
    let n = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .map_err(|e| ClientError::io(path.display(), e))?;
    if looks_like_program(head.get(..n).unwrap_or_default()) {
        return Err(OpenRefusal::ProgramContent.into());
    }
    Ok(())
}

/// Openable files under `root` (relative, `/`, sorted: top folder first).
/// Links and hidden entries are skipped; at most
/// [`MAX_LISTED_FILES`] files up to depth [`MAX_LIST_DEPTH`].
pub fn openable_files(root: &Path) -> Result<Vec<String>> {
    let px = pathext();
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new(), 0usize)];
    while let Some((dir, prefix, depth)) = stack.pop() {
        let rd = std::fs::read_dir(&dir).map_err(|e| ClientError::io(dir.display(), e))?;
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let rel = format!("{prefix}{name}");
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.is_dir() && depth < MAX_LIST_DEPTH {
                stack.push((entry.path(), format!("{rel}/"), depth + 1));
            } else if meta.is_file() && check_openable(&entry.path(), px.as_deref()).is_ok() {
                out.push(rel);
                if out.len() >= MAX_LISTED_FILES {
                    stack.clear();
                    break;
                }
            }
        }
    }
    out.sort_by_cached_key(|p| (p.matches('/').count(), p.to_lowercase()));
    Ok(out)
}

/// Main entry per the documented rule (see module docs).
pub fn main_entry(files: &[String]) -> Option<&str> {
    if let [only] = files {
        return Some(only);
    }
    ["index.", "readme", "liesmich"].iter().find_map(|prefix| {
        files
            .iter()
            .filter(|f| !f.contains('/'))
            .find(|f| f.to_lowercase().starts_with(prefix))
            .map(String::as_str)
    })
}

impl<T: Transport> ClientCore<T> {
    fn content_root(&self, id: &ServerId, item: &str) -> Result<PathBuf> {
        let lib = self.lib(id, item)?;
        if lib.damaged {
            return Err(ClientError::Blocked("damaged; repair it first".into()));
        }
        Ok(lib.install_dir)
    }

    /// Openable files of an installed item.
    pub fn content_files(&self, id: &ServerId, item: &str) -> Result<Vec<String>> {
        openable_files(&self.content_root(id, item)?)
    }

    /// Opens a file of an installed item with the default app. Without
    /// `path` the main entry; if that is not unique, the selection is returned.
    pub fn open_content(
        &self,
        id: &ServerId,
        item: &str,
        path: Option<&str>,
    ) -> Result<OpenOutcome> {
        let root = self.content_root(id, item)?;
        let rel = match path {
            Some(p) => p.to_owned(),
            None => {
                let files = openable_files(&root)?;
                match main_entry(&files) {
                    Some(m) => m.to_owned(),
                    None if files.is_empty() => {
                        return Err(ClientError::NotFound("no file that can be opened".into()));
                    }
                    None => return Ok(OpenOutcome::Choose { files }),
                }
            }
        };
        let target = resolve_inside(&root, &rel)?;
        check_openable(&target, pathext().as_deref())?;
        self.os.files.open_file(&target)?;
        Ok(OpenOutcome::Opened {
            path: SafeRelPath::parse(&rel)?.to_string(),
        })
    }

    /// Shows an item's install folder in the file manager. Only its own folder
    /// stored in the library; returns it as text.
    pub fn reveal_install_dir(&self, id: &ServerId, item: &str) -> Result<String> {
        let dir = self.lib(id, item)?.install_dir;
        let meta = std::fs::metadata(&dir).map_err(|e| ClientError::io(dir.display(), e))?;
        if !meta.is_dir() {
            return Err(OpenRefusal::NotAFile.into());
        }
        self.os.files.show_dir(&dir)?;
        Ok(dir.display().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_entry_rule() {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(main_entry(&v(&["doc/a.pdf"])), Some("doc/a.pdf"));
        assert_eq!(
            main_entry(&v(&["a.txt", "README.md", "index.html"])),
            Some("index.html")
        );
        assert_eq!(
            main_entry(&v(&["a.txt", "LIESMICH.txt"])),
            Some("LIESMICH.txt")
        );
        assert_eq!(main_entry(&v(&["a.txt", "sub/README.md"])), None);
        assert_eq!(main_entry(&[]), None);
    }

    #[test]
    fn program_magic() {
        assert!(looks_like_program(b"\x7fELF\x02"));
        assert!(looks_like_program(b"#!/bin/sh"));
        assert!(looks_like_program(b"MZ\x90\x00"));
        assert!(!looks_like_program(b"%PDF"));
        assert!(!looks_like_program(b""));
    }
}
