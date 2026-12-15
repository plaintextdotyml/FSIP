//! Cache classes of the static delivery (spec §3).
//!
//! | Class | Files | `Cache-Control` |
//! | --- | --- | --- |
//! | [`CacheClass::Immutable`] | name is the SHA-256 of the bytes (`<hex>`, `<hex>.json`) | one year, `immutable` |
//! | [`CacheClass::Timestamp`] | `timestamp.json` | 10 s, then revalidate |
//! | [`CacheClass::Short`] | `fsip.json`, `root/{n}.json`, the rest | 60 s |
//! | [`CacheClass::Error`] | every error response | `no-store` |
//!
//! Personal responses (`{me}`) carry `private, no-store` (set in [`crate::me`]).

/// How long caches (CDN, client) may keep a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheClass {
    /// Content-addressed: never changes.
    Immutable,
    /// `timestamp.json`: short, so changes arrive quickly.
    Timestamp,
    /// Mutable, but rarely (`fsip.json`, `root/`).
    Short,
    /// Errors are not cached.
    Error,
}

impl CacheClass {
    /// Class by URL path (case-insensitive).
    pub fn for_path(path: &str) -> Self {
        let file = path.rsplit('/').next().unwrap_or(path);
        if is_hex64(content_stem(file)) {
            Self::Immutable
        } else if file == "timestamp.json" || file == "pointer.json" {
            Self::Timestamp
        } else {
            Self::Short
        }
    }

    /// Value for `Cache-Control`.
    pub const fn header(self) -> &'static str {
        match self {
            Self::Immutable => "public, max-age=31536000, immutable",
            Self::Timestamp => "public, max-age=10, must-revalidate",
            Self::Short => "public, max-age=60",
            Self::Error => "no-store",
        }
    }
}

/// File name without `.json`.
pub(crate) fn content_stem(file: &str) -> &str {
    file.strip_suffix(".json").unwrap_or(file)
}

/// 64 hex characters (SHA-256).
pub(crate) fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes() {
        let h = "ab".repeat(32);
        assert_eq!(
            CacheClass::for_path(&format!("/fsip/chunks/{h}")),
            CacheClass::Immutable
        );
        assert_eq!(
            CacheClass::for_path(&format!("/fsip/pub/items/{h}.json")),
            CacheClass::Immutable
        );
        assert_eq!(
            CacheClass::for_path("/fsip/pub/timestamp.json"),
            CacheClass::Timestamp
        );
        assert_eq!(
            CacheClass::for_path("/fsip/pub/root/1.json"),
            CacheClass::Short
        );
        assert_eq!(
            CacheClass::for_path("/.well-known/fsip.json"),
            CacheClass::Short
        );
        assert!(CacheClass::Immutable.header().contains("immutable"));
    }
}
