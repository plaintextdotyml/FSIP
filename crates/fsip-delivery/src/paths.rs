//! Path rules (spec §7): relative, separated by `/`; no `..`, no absolute path,
//! no drive letter; symbolic links only with a relative target inside
//! the install folder.

use std::fmt;
use std::path::{Path, PathBuf};

/// Violated path rule.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PathError {
    /// Empty.
    #[error("empty path")]
    Empty,
    /// Absolute (`/…`).
    #[error("absolute path: {0}")]
    Absolute(String),
    /// Drive letter or `:` (Windows, alternate data streams).
    #[error("drive or ':' in path: {0}")]
    Drive(String),
    /// `..`.
    #[error("'..' in path: {0}")]
    ParentDir(String),
    /// Backslash.
    #[error("'\\' in path: {0}")]
    Backslash(String),
    /// Control character or NUL.
    #[error("control character in path: {0}")]
    ControlChar(String),
    /// Reserved device name (Windows).
    #[error("reserved name in path: {0}")]
    Reserved(String),
    /// Symlink target leaves the install folder.
    #[error("symlink target leaves the install folder: {0}")]
    SymlinkEscape(String),
    /// Entry is below a symbolic link.
    #[error("path goes through a symbolic link: {0}")]
    ThroughSymlink(String),
}

const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Verified, normalized relative path. Empty = root of the install folder.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SafeRelPath {
    parts: Vec<String>,
}

impl fmt::Debug for SafeRelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SafeRelPath({})", self)
    }
}

impl fmt::Display for SafeRelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.parts.is_empty() {
            f.write_str(".")
        } else {
            f.write_str(&self.parts.join("/"))
        }
    }
}

fn check_common(s: &str) -> Result<(), PathError> {
    if s.contains('\\') {
        return Err(PathError::Backslash(s.into()));
    }
    if s.chars().any(char::is_control) {
        return Err(PathError::ControlChar(s.into()));
    }
    if s.starts_with('/') {
        return Err(PathError::Absolute(s.into()));
    }
    if s.contains(':') {
        return Err(PathError::Drive(s.into()));
    }
    Ok(())
}

fn check_component(s: &str, c: &str) -> Result<(), PathError> {
    let stem = c.split('.').next().unwrap_or(c).trim_end();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        return Err(PathError::Reserved(s.into()));
    }
    Ok(())
}

impl SafeRelPath {
    /// Checks a file path from a manifest. Empty paths and `.` are invalid.
    ///
    /// ```
    /// use fsip_delivery::paths::SafeRelPath;
    /// assert_eq!(SafeRelPath::parse("bin/./tool.exe").unwrap().to_string(), "bin/tool.exe");
    /// assert!(SafeRelPath::parse("../x").is_err());
    /// assert!(SafeRelPath::parse("/etc/passwd").is_err());
    /// assert!(SafeRelPath::parse("C:/Windows").is_err());
    /// assert!(SafeRelPath::parse("a\\b").is_err());
    /// ```
    pub fn parse(s: &str) -> Result<Self, PathError> {
        let p = Self::parse_dir(s)?;
        if p.parts.is_empty() {
            return Err(PathError::Empty);
        }
        Ok(p)
    }

    /// Like [`parse`](Self::parse), but allows `.` (root), e.g. for `workdir`.
    pub fn parse_dir(s: &str) -> Result<Self, PathError> {
        if s.is_empty() {
            return Err(PathError::Empty);
        }
        check_common(s)?;
        let mut parts = Vec::new();
        for c in s.split('/') {
            match c {
                "" | "." => continue,
                ".." => return Err(PathError::ParentDir(s.into())),
                c => {
                    check_component(s, c)?;
                    parts.push(c.to_owned());
                }
            }
        }
        Ok(Self { parts })
    }

    /// Components.
    pub fn components(&self) -> &[String] {
        &self.parts
    }

    /// Root?
    pub fn is_root(&self) -> bool {
        self.parts.is_empty()
    }

    /// Parent path (the root stays the root).
    pub fn parent(&self) -> Self {
        let mut parts = self.parts.clone();
        parts.pop();
        Self { parts }
    }

    /// Is `self` a proper ancestor of `other`?
    pub fn is_proper_prefix_of(&self, other: &Self) -> bool {
        self.parts.len() < other.parts.len() && other.parts.starts_with(&self.parts)
    }

    /// Path below a root folder.
    pub fn join_to(&self, root: &Path) -> PathBuf {
        let mut p = root.to_path_buf();
        for c in &self.parts {
            p.push(c);
        }
        p
    }
}

/// Checks a symlink target (spec §7) and returns the resolved target path.
///
/// The target is relative to the link's folder; `..` is allowed as long as the
/// install folder is not left (lexical resolution).
///
/// ```
/// use fsip_delivery::paths::{SafeRelPath, check_symlink_target};
/// let link = SafeRelPath::parse("Tool.framework/Versions/Current").unwrap();
/// assert_eq!(check_symlink_target(&link, "A").unwrap().to_string(), "Tool.framework/Versions/A");
/// assert!(check_symlink_target(&link, "../../../..").is_err());
/// assert!(check_symlink_target(&link, "/usr/lib").is_err());
/// ```
pub fn check_symlink_target(link: &SafeRelPath, target: &str) -> Result<SafeRelPath, PathError> {
    if target.is_empty() {
        return Err(PathError::Empty);
    }
    check_common(target)?;
    let mut parts = link.parent().parts;
    for c in target.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(PathError::SymlinkEscape(target.into()));
                }
            }
            c => {
                check_component(target, c)?;
                parts.push(c.to_owned());
            }
        }
    }
    Ok(SafeRelPath { parts })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        assert!(SafeRelPath::parse("a/../b").is_err());
        assert!(SafeRelPath::parse("").is_err());
        assert!(SafeRelPath::parse(".").is_err());
        assert!(SafeRelPath::parse_dir(".").unwrap().is_root());
        assert!(SafeRelPath::parse("data/CON.txt").is_err());
        assert!(SafeRelPath::parse("file.txt:stream").is_err());
        assert!(SafeRelPath::parse("a\u{0}b").is_err());
        assert_eq!(SafeRelPath::parse("a//b/").unwrap().to_string(), "a/b");
        let a = SafeRelPath::parse("a").unwrap();
        assert!(a.is_proper_prefix_of(&SafeRelPath::parse("a/b").unwrap()));
        assert!(!a.is_proper_prefix_of(&a));
    }

    #[test]
    fn symlink_inside() {
        let l = SafeRelPath::parse("lib/libx.so").unwrap();
        assert_eq!(
            check_symlink_target(&l, "../share/x").unwrap().to_string(),
            "share/x"
        );
        assert!(check_symlink_target(&l, "../../x").is_err());
    }
}
