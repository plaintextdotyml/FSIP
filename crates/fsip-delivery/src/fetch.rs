//! Network access as a trait so the core is testable without a network.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};

use fsip_protocol::Sha256Hash;
use fsip_protocol::server_manifest::Endpoints;
use fsip_protocol::version::QUERY_FSIP_GRANT;

/// Fetch error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FetchError {
    /// 404: per spec §6, reload timestamp and snapshot and retry once.
    #[error("not found: {0}")]
    NotFound(String),
    /// 403 (e.g. end of the root chain, expired chunk grant).
    #[error("forbidden: {0}")]
    Forbidden(String),
    /// Other HTTP status.
    #[error("HTTP {status}: {url}")]
    Status {
        /// Status.
        status: u16,
        /// URL.
        url: String,
    },
    /// Response larger than allowed.
    #[error("response larger than {limit} bytes: {url}")]
    TooLarge {
        /// Limit.
        limit: usize,
        /// URL.
        url: String,
    },
    /// Connection, TLS, timeout.
    #[error("network: {0}")]
    Network(String),
    /// Rejected by the client itself before a request went out (transport rules:
    /// HTTPS only, zone rule). Says nothing about the server.
    #[error("not allowed by the client: {0}")]
    NotAllowed(String),
    /// 429 or 503 (also from a CDN without problem details): `Retry-After` in
    /// seconds, if the server sends it (spec §9 "Load and retries").
    #[error("server busy (HTTP {status}): {url}")]
    Busy {
        /// 429 or 503.
        status: u16,
        /// URL.
        url: String,
        /// `Retry-After` in seconds.
        retry_after: Option<u64>,
    },
}

impl FetchError {
    /// Transient error the client may retry per spec §9
    /// (network, timeout, 408, 429, 5xx).
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Network(_) | Self::Busy { .. } => true,
            Self::Status { status, .. } => *status == 408 || *status >= 500,
            _ => false,
        }
    }
}

/// Parses `Retry-After` (seconds or HTTP date, RFC 9110 section 10.2.3) relative
/// to `now_unix`. A date in the past yields 0.
pub fn parse_retry_after(v: &str, now_unix: i64) -> Option<u64> {
    let v = v.trim();
    if let Ok(s) = v.parse::<u64>() {
        return Some(s);
    }
    let t = time::OffsetDateTime::parse(v, &time::format_description::well_known::Rfc2822).ok()?;
    Some(u64::try_from((t.unix_timestamp() - now_unix).max(0)).unwrap_or(0))
}

/// Response of a conditional fetch (`If-None-Match`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conditional {
    /// New bytes with their `ETag` (if the server sends one).
    Modified {
        /// Content.
        bytes: Vec<u8>,
        /// `ETag` of the response.
        etag: Option<String>,
    },
    /// 304: the remembered state is current.
    NotModified,
}

/// Fetches bytes from a URL.
///
/// Implementations MUST respect the limit and return at most `max_bytes`.
/// With feature `http` there is `http::ReqwestFetcher`.
pub trait Fetcher: Send + Sync {
    /// GET on `url`.
    fn fetch(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> impl Future<Output = Result<Vec<u8>, FetchError>> + Send;

    /// Conditional GET with `If-None-Match` (spec §3: ping via `fsip.json`/`timestamp.json`).
    /// Default: fetch unconditionally (without `ETag`).
    fn fetch_if_none_match(
        &self,
        url: &str,
        max_bytes: usize,
        etag: Option<&str>,
    ) -> impl Future<Output = Result<Conditional, FetchError>> + Send {
        let _ = etag;
        let fut = self.fetch(url, max_bytes);
        async move {
            fut.await
                .map(|bytes| Conditional::Modified { bytes, etag: None })
        }
    }

    /// Part of a file from byte `start`, at most `len` bytes (HTTP `Range`). For
    /// resuming within a chunk and even bandwidth. The
    /// result is only a part: only the whole chunk is verified. Default:
    /// fetch the whole file and cut it.
    fn fetch_range(
        &self,
        url: &str,
        max_bytes: usize,
        start: u64,
        len: u64,
    ) -> impl Future<Output = Result<Vec<u8>, FetchError>> + Send {
        let fut = self.fetch(url, max_bytes);
        async move { Ok(slice_range(fut.await?, start, len)) }
    }
}

/// Range `start..start+len` of whole bytes (empty if `start` is beyond the end).
pub fn slice_range(bytes: Vec<u8>, start: u64, len: u64) -> Vec<u8> {
    let s = usize::try_from(start)
        .unwrap_or(usize::MAX)
        .min(bytes.len());
    let e = usize::try_from(start.saturating_add(len))
        .unwrap_or(usize::MAX)
        .min(bytes.len());
    bytes.get(s..e).map(<[u8]>::to_vec).unwrap_or_default()
}

impl<F: Fetcher> Fetcher for &F {
    fn fetch(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> impl Future<Output = Result<Vec<u8>, FetchError>> + Send {
        (**self).fetch(url, max_bytes)
    }

    fn fetch_if_none_match(
        &self,
        url: &str,
        max_bytes: usize,
        etag: Option<&str>,
    ) -> impl Future<Output = Result<Conditional, FetchError>> + Send {
        (**self).fetch_if_none_match(url, max_bytes, etag)
    }

    fn fetch_range(
        &self,
        url: &str,
        max_bytes: usize,
        start: u64,
        len: u64,
    ) -> impl Future<Output = Result<Vec<u8>, FetchError>> + Send {
        (**self).fetch_range(url, max_bytes, start, len)
    }
}

/// In-memory fetcher (tests, offline bundles). Counts requests.
#[derive(Debug, Default)]
pub struct MemoryFetcher {
    files: HashMap<String, Vec<u8>>,
    requests: AtomicUsize,
}

impl MemoryFetcher {
    /// Empty fetcher.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores bytes under a URL.
    pub fn insert(&mut self, url: impl Into<String>, bytes: Vec<u8>) {
        self.files.insert(url.into(), bytes);
    }

    /// Removes a URL.
    pub fn remove(&mut self, url: &str) -> Option<Vec<u8>> {
        self.files.remove(url)
    }

    /// Requests so far.
    pub fn request_count(&self) -> usize {
        self.requests.load(Ordering::Relaxed)
    }
}

impl Fetcher for MemoryFetcher {
    fn fetch(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> impl Future<Output = Result<Vec<u8>, FetchError>> + Send {
        self.requests.fetch_add(1, Ordering::Relaxed);
        let res = match self.files.get(url) {
            None => Err(FetchError::NotFound(url.to_owned())),
            Some(b) if b.len() > max_bytes => Err(FetchError::TooLarge {
                limit: max_bytes,
                url: url.to_owned(),
            }),
            Some(b) => Ok(b.clone()),
        };
        std::future::ready(res)
    }
}

/// Fixed URLs of a server (spec §3), resolved against the origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerLocations {
    /// `https://host[:port]` without a path.
    pub origin: String,
    /// `{pub}` absolute.
    pub public: String,
    /// `{me}` absolute.
    pub me: String,
    /// `{chunks}` absolute, in mirror order.
    pub chunks: Vec<String>,
}

fn absolutize(origin: &str, base: &str) -> String {
    let b = base.trim_end_matches('/');
    if b.starts_with("https://") || b.starts_with("http://") {
        b.to_owned()
    } else if b.starts_with('/') {
        format!("{}{b}", origin.trim_end_matches('/'))
    } else {
        format!("{}/{b}", origin.trim_end_matches('/'))
    }
}

impl ServerLocations {
    /// From the origin (`https://store.example`) and the manifest's base URLs.
    pub fn new(origin: &str, endpoints: &Endpoints) -> Self {
        let origin = origin.trim_end_matches('/').to_owned();
        Self {
            public: absolutize(&origin, endpoints.public_base()),
            me: absolutize(&origin, endpoints.me_base()),
            chunks: endpoints
                .chunk_bases()
                .iter()
                .map(|c| absolutize(&origin, c))
                .collect(),
            origin,
        }
    }

    /// `/.well-known/fsip.json`.
    pub fn server_manifest(&self) -> String {
        format!("{}{}", self.origin, fsip_protocol::version::WELL_KNOWN_PATH)
    }

    /// `{pub}/root/{n}.json`.
    pub fn root(&self, n: u64) -> String {
        format!("{}/root/{n}.json", self.public)
    }

    /// `{pub}/timestamp.json`.
    pub fn timestamp(&self) -> String {
        format!("{}/timestamp.json", self.public)
    }

    /// Content-addressed file under `{pub}`, e.g. `snapshot`, `items`, `manifests`.
    pub fn content(&self, dir: &str, hash: &Sha256Hash) -> String {
        format!("{}/{dir}/{}.json", self.public, hash.to_hex())
    }

    /// Like [`Self::chunk_urls`], each URL with its base (for mirror rules, spec §7).
    pub fn chunk_mirrors(&self, hash: &Sha256Hash, grant: Option<&str>) -> Vec<(String, String)> {
        self.chunks
            .iter()
            .cloned()
            .zip(self.chunk_urls(hash, grant))
            .collect()
    }

    /// All URLs of a chunk (mirrors in order), optionally with `fsip_grant`.
    pub fn chunk_urls(&self, hash: &Sha256Hash, grant: Option<&str>) -> Vec<String> {
        self.chunks
            .iter()
            .map(|base| match grant {
                Some(g) => format!("{base}/{}?{QUERY_FSIP_GRANT}={g}", hash.to_hex()),
                None => format!("{base}/{}", hash.to_hex()),
            })
            .collect()
    }
}

/// Directory names under `{pub}` (spec §3).
pub mod dirs {
    /// Snapshot roots.
    pub const SNAPSHOT: &str = "snapshot";
    /// Snapshot nodes.
    pub const SNAPSHOT_NODE: &str = "snapshot-node";
    /// Snapshot-Deltas.
    pub const SNAPSHOT_DELTA: &str = "snapshot-delta";
    /// Catalog.
    pub const CATALOG: &str = "catalog";
    /// Product pages.
    pub const ITEMS: &str = "items";
    /// Release lists.
    pub const RELEASES: &str = "releases";
    /// Release manifests (head and parts).
    pub const MANIFESTS: &str = "manifests";
    /// Layout.
    pub const LAYOUT: &str = "layout";
    /// Design (`look@1`).
    pub const LOOK: &str = "look";
    /// Translations.
    pub const STRINGS: &str = "strings";
    /// Search data.
    pub const SEARCH_INDEX: &str = "search-index";
    /// News heads and archive parts (spec §6 "News").
    pub const NEWS: &str = "news";
    /// News posts.
    pub const POSTS: &str = "posts";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locations() {
        let e: Endpoints =
            serde_json::from_str(r#"{"pub":"/fsip/pub","chunks":["https://cdn1.x/fsip","/c"]}"#)
                .unwrap();
        let l = ServerLocations::new("https://store.example/", &e);
        assert_eq!(
            l.timestamp(),
            "https://store.example/fsip/pub/timestamp.json"
        );
        assert_eq!(l.me, "https://store.example/fsip/me");
        let h = Sha256Hash::of(b"x");
        let urls = l.chunk_urls(&h, Some("abc"));
        assert_eq!(
            urls[0],
            format!("https://cdn1.x/fsip/{}?fsip_grant=abc", h.to_hex())
        );
        assert_eq!(
            urls[1],
            format!("https://store.example/c/{}?fsip_grant=abc", h.to_hex())
        );
    }
}
