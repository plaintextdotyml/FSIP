//! Strong `ETag`s and `If-None-Match` (RFC 9110 sections 8.8.3 and 13.1.2).
//!
//! * Content-addressed files: the hash from the name (costs nothing).
//! * Small mutable files (`timestamp.json`, `fsip.json`, `root/`): SHA-256
//!   of the content, cached by size and modification time.
//! * Large files without a hash in the name: weak `ETag` from size and modification time.
//!
//! Precompressed variants get their own `ETag` (suffix `-br`, `-zst`,
//! `-gz`) because strong `ETag`s must be unique per representation. When comparing,
//! all variants of the same file count as a match; the content is the same.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use super::cache::{content_stem, is_hex64};

/// Files up to this size are read and hashed for the `ETag`.
const HASH_LIMIT: u64 = 1024 * 1024;
/// Maximum number of cached `ETag`s.
const CACHE_ENTRIES: usize = 4096;

/// `ETag` from a content-addressed name, otherwise `None`.
pub fn from_name(path: &str) -> Option<String> {
    let file = path.rsplit('/').next()?;
    let stem = content_stem(file);
    is_hex64(stem).then(|| format!("\"{}\"", stem.to_ascii_lowercase()))
}

/// Appends the content encoding (`"abc"` → `"abc-br"`).
pub fn with_encoding(etag: &str, encoding: Option<&str>) -> String {
    let suffix = match encoding {
        Some("br") => "-br",
        Some("zstd") => "-zst",
        Some("gzip") => "-gz",
        _ => return etag.to_owned(),
    };
    match etag.strip_suffix('"') {
        Some(head) => format!("{head}{suffix}\""),
        None => etag.to_owned(),
    }
}

fn opaque(tag: &str) -> &str {
    let t = tag.trim();
    let t = t.strip_prefix("W/").unwrap_or(t);
    let t = t.trim_matches('"');
    ["-br", "-zst", "-gz"]
        .iter()
        .find_map(|s| t.strip_suffix(s))
        .unwrap_or(t)
}

/// Weak comparison for `If-None-Match` (also `*` and lists).
pub fn matches(if_none_match: &str, etag: &str) -> bool {
    let mine = opaque(etag);
    if_none_match
        .split(',')
        .any(|t| t.trim() == "*" || (!t.trim().is_empty() && opaque(t) == mine))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    len: u64,
    modified: Option<SystemTime>,
    etag: String,
}

/// Computes `ETag`s for the files of a directory.
#[derive(Debug)]
pub struct DirEtags {
    root: PathBuf,
    cache: Mutex<HashMap<PathBuf, Entry>>,
}

impl DirEtags {
    /// For the directory `root`.
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// `ETag` of the file at the (checked) relative path `rel`; `None` if
    /// it does not exist.
    pub async fn etag(&self, rel: &crate::blob::BlobPath) -> Option<String> {
        if let Some(e) = from_name(rel.as_str()) {
            return Some(e);
        }
        let path = self.root.join(rel.as_str());
        let meta = tokio::fs::metadata(&path).await.ok()?;
        if !meta.is_file() {
            return None;
        }
        let len = meta.len();
        let modified = meta.modified().ok();
        if let Some(hit) = self.cached(&path, len, modified) {
            return Some(hit);
        }
        let etag = if len <= HASH_LIMIT {
            let bytes = tokio::fs::read(&path).await.ok()?;
            let h = Sha256::digest(&bytes);
            format!("\"{}\"", hex::encode(&h[..16]))
        } else {
            let nanos = modified
                .and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or_default();
            format!("W/\"{len:x}-{nanos:x}\"")
        };
        self.remember(path, len, modified, &etag);
        Some(etag)
    }

    fn cached(&self, path: &Path, len: u64, modified: Option<SystemTime>) -> Option<String> {
        let c = self.cache.lock().ok()?;
        c.get(path)
            .filter(|e| e.len == len && e.modified == modified)
            .map(|e| e.etag.clone())
    }

    fn remember(&self, path: PathBuf, len: u64, modified: Option<SystemTime>, etag: &str) {
        if let Ok(mut c) = self.cache.lock() {
            if c.len() >= CACHE_ENTRIES {
                c.clear();
            }
            c.insert(
                path,
                Entry {
                    len,
                    modified,
                    etag: etag.to_owned(),
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_and_comparison() {
        let h = "AB".repeat(32);
        let e = from_name(&format!("fsip/chunks/{h}")).unwrap();
        assert_eq!(e, format!("\"{}\"", "ab".repeat(32)));
        assert!(from_name("fsip/pub/timestamp.json").is_none());
        let br = with_encoding(&e, Some("br"));
        assert!(br.ends_with("-br\""));
        assert!(matches(&br, &e));
        assert!(matches(&format!("\"x\", W/{e}"), &e));
        assert!(matches("*", &e));
        assert!(!matches("\"x\"", &e));
        assert!(!matches("", &e));
    }

    #[tokio::test]
    async fn directory_hash_and_change() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("t.json"), b"{\"a\":1}").unwrap();
        let tags = DirEtags::new(d.path());
        let p = crate::blob::BlobPath::parse("t.json").unwrap();
        let a = tags.etag(&p).await.unwrap();
        assert_eq!(tags.etag(&p).await.unwrap(), a);
        std::fs::write(d.path().join("t.json"), b"{\"a\":22}").unwrap();
        assert_ne!(tags.etag(&p).await.unwrap(), a);
        let missing = crate::blob::BlobPath::parse("nix.json").unwrap();
        assert!(tags.etag(&missing).await.is_none());
    }
}
