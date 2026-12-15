//! Understands paths from input fields (`~`, relative paths, quotes) and
//! reports file system errors clearly: "Folder not found" with a suggestion if
//! `/Users` or `/home` is missing at the start, "No permission to write here", "Not enough space".

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::error::StudioError;

/// Home folder (`HOME`, on Windows `USERPROFILE`).
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// Interprets a typed folder path: strips whitespace and surrounding quotes,
/// `~` or `~/…` is the home folder, relative paths are relative to the
/// home folder (an app started from Finder otherwise runs in `/`).
pub fn expand(input: &str, home: Option<&Path>) -> PathBuf {
    let mut s = input.trim();
    for q in ['"', '\'', '“', '”'] {
        s = s.trim_start_matches(q).trim_end_matches(q);
    }
    let s = s.trim();
    // Paths from "Copy as path" sometimes contain escaped spaces (`a\ b`).
    let unescaped;
    let s = if cfg!(windows) || !s.contains("\\ ") {
        s
    } else {
        unescaped = s.replace("\\ ", " ");
        unescaped.as_str()
    };
    if let Some(h) = home {
        if s == "~" {
            return h.to_path_buf();
        }
        if let Some(rest) = s.strip_prefix("~/").or_else(|| s.strip_prefix("~\\")) {
            return h.join(rest);
        }
        let p = Path::new(s);
        if !s.is_empty() && p.is_relative() && !s.starts_with('~') {
            return h.join(p);
        }
    }
    PathBuf::from(s)
}

/// Suggestion for a folder that was not found: `/Users` (macOS) or
/// `/home` (Linux) missing at the start, e.g. `/alex/Documents` instead of `/Users/alex/Documents`.
/// Only if the first part of the suggestion (the user folder) exists.
pub fn suggest(missing: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let home = home?;
    let users = home.parent()?;
    if !missing.is_absolute() || missing.starts_with(users) {
        return None;
    }
    let rel = missing.strip_prefix("/").ok()?;
    let first = rel.components().next()?;
    let candidate = users.join(rel);
    users.join(first).is_dir().then_some(candidate)
}

/// Nearest existing folder above `p` (for "Create folder").
fn existing_ancestor(p: &Path) -> Option<&Path> {
    p.ancestors().skip(1).find(|a| a.is_dir())
}

/// "Folder not found" for a target folder, with a suggestion and whether Studio
/// can create it (a folder above exists).
pub fn folder_not_found(p: &Path, home: Option<&Path>) -> StudioError {
    let mut e = StudioError::new(
        "folder_not_found",
        format!("folder not found: {}", p.display()),
    )
    .with("path", p.display().to_string());
    if let Some(s) = suggest(p, home) {
        e = e.with("suggestion", s.display().to_string());
    }
    let can_create = existing_ancestor(p).is_some_and(|a| a != Path::new("/"));
    e.with("can_create", if can_create { "true" } else { "false" })
}

/// Maps a file system error to a clear code.
pub fn io_error(e: &std::io::Error, path: Option<&Path>) -> StudioError {
    let code = match e.kind() {
        ErrorKind::NotFound => "io_not_found",
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => "io_permission",
        ErrorKind::StorageFull | ErrorKind::FileTooLarge => "io_full",
        _ => "io",
    };
    let message = match path {
        Some(p) => format!("{}: {e}", p.display()),
        None => e.to_string(),
    };
    let mut err = StudioError::new(code, message);
    if let Some(p) = path {
        err = err.with("path", p.display().to_string());
    }
    err
}

/// Converts a file access `Result` with a path into a [`StudioError`].
pub trait IoContext<T> {
    /// With the path for the message.
    fn at(self, path: &Path) -> crate::Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn at(self, path: &Path) -> crate::Result<T> {
        self.map_err(|e| io_error(&e, Some(path)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tilde_relative_and_quotes() {
        let h = Path::new("/Users/alex");
        assert_eq!(expand("~", Some(h)), h);
        assert_eq!(
            expand(" ~/Documents/Keys ", Some(h)),
            h.join("Documents/Keys")
        );
        assert_eq!(expand("Documents/Keys", Some(h)), h.join("Documents/Keys"));
        assert_eq!(
            expand("\"/Volumes/USB Stick\"", Some(h)),
            Path::new("/Volumes/USB Stick")
        );
        assert_eq!(expand("'/tmp/x'", Some(h)), Path::new("/tmp/x"));
        assert_eq!(expand("/a/b", Some(h)), Path::new("/a/b"));
        assert_eq!(expand("~other/x", Some(h)), Path::new("~other/x"));
        #[cfg(unix)]
        assert_eq!(
            expand("/Volumes/USB\\ Stick", Some(h)),
            Path::new("/Volumes/USB Stick")
        );
        assert_eq!(expand("~/x", None), Path::new("~/x"));
    }

    #[cfg(unix)]
    #[test]
    fn suggestion_when_users_is_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let users = tmp.path().join("Users");
        let home = users.join("alex");
        std::fs::create_dir_all(home.join("Documents")).unwrap();
        // "/alex/Documents/fsip": the "/Users" in front is missing.
        let typed = Path::new("/alex/Documents/fsip");
        assert_eq!(
            suggest(typed, Some(&home)),
            Some(users.join("alex/Documents/fsip"))
        );
        // No user folder with this name: no suggestion.
        assert_eq!(suggest(Path::new("/zzz-not-there/x"), Some(&home)), None);
        // Already under /Users: no suggestion.
        assert_eq!(suggest(&home.join("x"), Some(&home)), None);
        let e = folder_not_found(typed, Some(&home));
        assert_eq!(e.code, "folder_not_found");
        assert_eq!(
            e.params.get("suggestion").map(String::as_str),
            Some(users.join("alex/Documents/fsip").to_str().unwrap())
        );
        let e = folder_not_found(&home.join("Documents/new/deeper"), Some(&home));
        assert_eq!(e.params["can_create"], "true");
        assert!(!e.params.contains_key("suggestion"));
    }

    #[test]
    fn io_errors_by_kind() {
        use std::io::Error;
        let p = Path::new("/x");
        assert_eq!(
            io_error(&Error::from(ErrorKind::NotFound), Some(p)).code,
            "io_not_found"
        );
        assert_eq!(
            io_error(&Error::from(ErrorKind::PermissionDenied), Some(p)).code,
            "io_permission"
        );
        assert_eq!(
            io_error(&Error::from(ErrorKind::ReadOnlyFilesystem), None).code,
            "io_permission"
        );
        assert_eq!(
            io_error(&Error::from(ErrorKind::StorageFull), None).code,
            "io_full"
        );
        assert_eq!(io_error(&Error::other("x"), None).code, "io");
        assert_eq!(
            io_error(&Error::from(ErrorKind::NotFound), Some(p)).params["path"],
            "/x"
        );
    }
}
