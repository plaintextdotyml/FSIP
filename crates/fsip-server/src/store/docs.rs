//! General document storage (namespace, key → JSON bytes) for the modules of
//! round 6.5–6.8: posts and decisions (`feedback@1` level 2), notices
//! (`notices@1`), devices (`device@1`), access areas (`spaces@1`). One storage for all
//! three backends (memory, SQLite, PostgreSQL) instead of separate tables per module.

use super::StoreResult;

/// Documents per namespace. `put_new` is atomic (insert only if free).
pub trait DocStore: Send + Sync {
    /// Reads a document.
    fn doc_get(&self, ns: &str, key: &str) -> StoreResult<Option<Vec<u8>>>;
    /// Writes a document (replace).
    fn doc_put(&self, ns: &str, key: &str, val: &[u8]) -> StoreResult<()>;
    /// Inserts only if the key is free; `true` on success.
    fn doc_put_new(&self, ns: &str, key: &str, val: &[u8]) -> StoreResult<bool>;
    /// Deletes; `true` if the key existed.
    fn doc_delete(&self, ns: &str, key: &str) -> StoreResult<bool>;
    /// All documents with a prefix, sorted by key.
    fn doc_list(&self, ns: &str, prefix: &str) -> StoreResult<Vec<(String, Vec<u8>)>>;
}

/// Reads JSON.
pub fn get_json<T: serde::de::DeserializeOwned>(
    s: &dyn DocStore,
    ns: &str,
    key: &str,
) -> StoreResult<Option<T>> {
    match s.doc_get(ns, key)? {
        Some(b) => serde_json::from_slice(&b)
            .map(Some)
            .map_err(|e| super::StoreError::Backend(format!("{ns}/{key}: {e}"))),
        None => Ok(None),
    }
}

/// Writes JSON.
pub fn put_json<T: serde::Serialize>(
    s: &dyn DocStore,
    ns: &str,
    key: &str,
    v: &T,
) -> StoreResult<()> {
    let b = serde_json::to_vec(v).map_err(|e| super::StoreError::Backend(e.to_string()))?;
    s.doc_put(ns, key, &b)
}

/// All JSON documents with a prefix (unreadable ones are skipped).
pub fn list_json<T: serde::de::DeserializeOwned>(
    s: &dyn DocStore,
    ns: &str,
    prefix: &str,
) -> StoreResult<Vec<(String, T)>> {
    Ok(s.doc_list(ns, prefix)?
        .into_iter()
        .filter_map(|(k, b)| serde_json::from_slice(&b).ok().map(|v| (k, v)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn exercise(s: &dyn DocStore) {
        assert!(s.doc_get("a", "x").unwrap().is_none());
        s.doc_put("a", "x/1", b"1").unwrap();
        s.doc_put("a", "x/2", b"2").unwrap();
        s.doc_put("b", "x/3", b"3").unwrap();
        assert!(!s.doc_put_new("a", "x/1", b"9").unwrap());
        assert!(s.doc_put_new("a", "y/1", b"4").unwrap());
        assert_eq!(s.doc_get("a", "x/1").unwrap().unwrap(), b"1");
        let l = s.doc_list("a", "x/").unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].0, "x/1");
        // `%` and `_` in the prefix are not wildcards.
        assert!(s.doc_list("a", "x%").unwrap().is_empty());
        assert!(s.doc_delete("a", "x/1").unwrap());
        assert!(!s.doc_delete("a", "x/1").unwrap());
        assert_eq!(s.doc_list("a", "").unwrap().len(), 2);
    }

    #[test]
    fn storage() {
        exercise(&super::super::memory::MemoryStore::default());
    }

    #[cfg(feature = "sqlite")]
    #[test]
    fn sqlite() {
        let d = tempfile::tempdir().unwrap();
        exercise(&super::super::sqlite::SqliteStore::open(&d.path().join("s.db")).unwrap());
    }
}
