//! Replaceable storage for the static `core` delivery (files from
//! `fsip publish`): file system, object storage, database …
//!
//! The delivery's security rules apply regardless of the storage and are
//! not up to it: paths are checked beforehand ([`BlobPath`]);
//! HTML/JS/CSS/SVG and hidden files are never served; cache headers
//! and the `fsip_grant` requirement are set by [`crate::statics`].

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::error::ApiError;
use crate::store::{StoreError, StoreResult};

pub mod range;
#[cfg(feature = "s3")]
pub mod s3;

pub use range::ByteRange;

/// Checked relative path of a file (without a leading `/`), e.g.
/// `fsip/pub/timestamp.json`. Contains no `..`, empty segments, `\`, NUL or
/// hidden segments (except `.well-known`). Only the SDK creates it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlobPath(String);

impl BlobPath {
    /// Checks a URL path (with or without a leading `/`).
    pub fn parse(url_path: &str) -> Option<Self> {
        let p = url_path.trim_start_matches('/');
        if p.is_empty() || p.len() > 1024 {
            return None;
        }
        let ok = p.split('/').all(|seg| {
            !seg.is_empty()
                && seg != "."
                && seg != ".."
                && (!seg.starts_with('.') || seg == ".well-known")
                && !seg.contains(['\\', '\0', '%'])
        });
        ok.then(|| Self(p.to_owned()))
    }

    /// The path.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Return type of [`BlobStore::get`].
pub type BlobFuture<'a> = Pin<Box<dyn Future<Output = StoreResult<Option<Vec<u8>>>> + Send + 'a>>;

/// What the caller wants to know.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlobRequest {
    /// `Range` (one range).
    pub range: Option<ByteRange>,
    /// `If-None-Match`.
    pub if_none_match: Option<String>,
}

/// Response of [`BlobStore::fetch`].
pub enum BlobReply {
    /// Does not exist.
    NotFound,
    /// Unchanged (`If-None-Match` matched).
    NotModified {
        /// `ETag`.
        etag: Option<String>,
    },
    /// Content (whole or a range), as a stream.
    Found {
        /// Body.
        body: Body,
        /// Length of the body.
        len: u64,
        /// Served range and total length, if it is a range.
        range: Option<(u64, u64, u64)>,
        /// `ETag`.
        etag: Option<String>,
    },
    /// Range not satisfiable (416).
    Unsatisfiable {
        /// Total length.
        total: u64,
    },
    /// The client should fetch the file elsewhere (presigned URL, CDN).
    Redirect(String),
}

impl std::fmt::Debug for BlobReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => f.write_str("NotFound"),
            Self::NotModified { .. } => f.write_str("NotModified"),
            Self::Found { len, range, .. } => write!(f, "Found({len}, {range:?})"),
            Self::Unsatisfiable { total } => write!(f, "Unsatisfiable({total})"),
            Self::Redirect(_) => f.write_str("Redirect(…)"),
        }
    }
}

/// Return type of [`BlobStore::fetch`].
pub type FetchFuture<'a> = Pin<Box<dyn Future<Output = StoreResult<BlobReply>> + Send + 'a>>;

/// Serves published files. `Ok(None)` = does not exist (404).
///
/// Only [`Self::get`] is required. Whoever wants to stream large files, request ranges
/// directly from the storage or redirect to an object storage
/// overrides [`Self::fetch`] (example: `S3BlobStore`).
pub trait BlobStore: Send + Sync {
    /// Content of the file `path`.
    fn get<'a>(&'a self, path: &'a BlobPath) -> BlobFuture<'a>;

    /// File with range and `ETag`. Default: [`Self::get`], then range and
    /// `ETag` (SHA-256) in memory.
    fn fetch<'a>(&'a self, path: &'a BlobPath, req: &'a BlobRequest) -> FetchFuture<'a> {
        Box::pin(async move {
            let Some(bytes) = self.get(path).await? else {
                return Ok(BlobReply::NotFound);
            };
            Ok(reply_from_bytes(path, bytes, req))
        })
    }
}

/// Range and `ETag` for a file in memory.
pub fn reply_from_bytes(path: &BlobPath, bytes: Vec<u8>, req: &BlobRequest) -> BlobReply {
    let etag = crate::statics::etag::from_name(path.as_str()).unwrap_or_else(|| {
        let h = <sha2::Sha256 as sha2::Digest>::digest(&bytes);
        format!("\"{}\"", hex::encode(&h[..16]))
    });
    if req
        .if_none_match
        .as_deref()
        .is_some_and(|v| crate::statics::etag::matches(v, &etag))
    {
        return BlobReply::NotModified { etag: Some(etag) };
    }
    let total = bytes.len() as u64;
    match req.range {
        None => BlobReply::Found {
            len: total,
            body: Body::from(bytes),
            range: None,
            etag: Some(etag),
        },
        Some(r) => match r.resolve(total) {
            None => BlobReply::Unsatisfiable { total },
            Some((a, b)) => {
                let slice = usize::try_from(a)
                    .ok()
                    .zip(usize::try_from(b).ok())
                    .and_then(|(a, b)| bytes.get(a..=b))
                    .map(<[u8]>::to_vec)
                    .unwrap_or_default();
                BlobReply::Found {
                    len: slice.len() as u64,
                    body: Body::from(slice),
                    range: Some((a, b, total)),
                    etag: Some(etag),
                }
            }
        },
    }
}

/// Files in memory (tests, small embedded stores).
#[derive(Debug, Default)]
pub struct MemoryBlobStore(RwLock<HashMap<String, Arc<Vec<u8>>>>);

impl MemoryBlobStore {
    /// Stores a file. Invalid paths are rejected.
    pub fn put(&self, path: &str, bytes: Vec<u8>) -> StoreResult<()> {
        let p = BlobPath::parse(path)
            .ok_or_else(|| StoreError::Backend(format!("invalid path {path}")))?;
        self.0
            .write()
            .map_err(|_| StoreError::Backend("lock poisoned".into()))?
            .insert(p.0, Arc::new(bytes));
        Ok(())
    }
}

impl BlobStore for MemoryBlobStore {
    fn get<'a>(&'a self, path: &'a BlobPath) -> BlobFuture<'a> {
        let r = self
            .0
            .read()
            .map(|m| m.get(path.as_str()).map(|b| b.as_ref().clone()))
            .map_err(|_| StoreError::Backend("lock poisoned".into()));
        Box::pin(async move { r })
    }
}

/// Delivery settings from a [`BlobStore`].
#[derive(Clone)]
pub struct BlobConfig {
    /// Storage.
    pub store: Arc<dyn BlobStore>,
    /// Path of the chunks (`endpoints.chunks`), e.g. `/fsip/chunks`.
    pub chunks_path: String,
    /// Serve chunks only with a valid `fsip_grant` (spec §7, optional).
    pub require_chunk_grant: bool,
}

impl std::fmt::Debug for BlobConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlobConfig")
            .field("chunks_path", &self.chunks_path)
            .field("require_chunk_grant", &self.require_chunk_grant)
            .finish_non_exhaustive()
    }
}

fn blob_request(req: &Request) -> BlobRequest {
    let h = req.headers();
    BlobRequest {
        range: h
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(ByteRange::parse),
        if_none_match: h
            .get(header::IF_NONE_MATCH)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned),
    }
}

fn set(resp: &mut Response, name: header::HeaderName, value: &str) {
    if let Ok(v) = header::HeaderValue::from_str(value) {
        resp.headers_mut().insert(name, v);
    }
}

async fn serve(State(store): State<Arc<dyn BlobStore>>, req: Request) -> Response {
    let head = req.method() == Method::HEAD;
    if req.method() != Method::GET && !head {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let Some(path) = BlobPath::parse(req.uri().path()) else {
        return ApiError::NotFound.into_response();
    };
    let breq = blob_request(&req);
    match store.fetch(&path, &breq).await {
        Ok(reply) => into_response(reply, head),
        Err(e) => ApiError::internal(e).into_response(),
    }
}

fn into_response(reply: BlobReply, head: bool) -> Response {
    match reply {
        BlobReply::NotFound => ApiError::NotFound.into_response(),
        BlobReply::NotModified { etag } => {
            let mut r = StatusCode::NOT_MODIFIED.into_response();
            if let Some(e) = etag {
                set(&mut r, header::ETAG, &e);
            }
            r
        }
        BlobReply::Unsatisfiable { total } => {
            let mut r = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            set(&mut r, header::CONTENT_RANGE, &format!("bytes */{total}"));
            r
        }
        BlobReply::Redirect(url) => {
            let mut r = StatusCode::TEMPORARY_REDIRECT.into_response();
            set(&mut r, header::LOCATION, &url);
            r
        }
        BlobReply::Found {
            body,
            len,
            range,
            etag,
        } => {
            let status = if range.is_some() {
                StatusCode::PARTIAL_CONTENT
            } else {
                StatusCode::OK
            };
            let body = if head { Body::empty() } else { body };
            let mut r = (status, body).into_response();
            set(&mut r, header::CONTENT_LENGTH, &len.to_string());
            set(&mut r, header::ACCEPT_RANGES, "bytes");
            if let Some((a, b, total)) = range {
                set(
                    &mut r,
                    header::CONTENT_RANGE,
                    &format!("bytes {a}-{b}/{total}"),
                );
            }
            if let Some(e) = etag {
                set(&mut r, header::ETAG, &e);
            }
            r
        }
    }
}

/// Router over a storage (without the security layer; [`crate::statics`] adds it on top).
pub(crate) fn raw_router<S: Clone + Send + Sync + 'static>(store: Arc<dyn BlobStore>) -> Router<S> {
    Router::new().fallback(serve).with_state(store)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_checked() {
        assert!(BlobPath::parse("/fsip/pub/timestamp.json").is_some());
        assert!(BlobPath::parse(".well-known/fsip.json").is_some());
        for bad in [
            "",
            "/",
            "a//b",
            "../x",
            "a/../b",
            "a/./b",
            ".git/config",
            "a/.env",
            "a\\b",
            "a%2e%2e/b",
        ] {
            assert!(BlobPath::parse(bad).is_none(), "{bad}");
        }
    }

    #[tokio::test]
    async fn own_storage_with_range_etag_and_416() {
        use tower::ServiceExt;
        let m = Arc::new(MemoryBlobStore::default());
        m.put("fsip/pub/timestamp.json", b"0123456789".to_vec())
            .unwrap();
        let app: Router = raw_router(m);
        let call = |h: Option<(header::HeaderName, String)>| {
            let mut r = axum::http::Request::get("/fsip/pub/timestamp.json");
            if let Some((k, v)) = h {
                r = r.header(k, v);
            }
            app.clone().oneshot(r.body(Body::empty()).unwrap())
        };
        let full = call(None).await.unwrap();
        assert_eq!(full.status(), StatusCode::OK);
        let etag = full.headers()[header::ETAG].to_str().unwrap().to_owned();
        let part = call(Some((header::RANGE, "bytes=-3".into())))
            .await
            .unwrap();
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(part.headers()[header::CONTENT_RANGE], "bytes 7-9/10");
        let body = axum::body::to_bytes(part.into_body(), 64).await.unwrap();
        assert_eq!(&body[..], b"789");
        let nm = call(Some((header::IF_NONE_MATCH, etag))).await.unwrap();
        assert_eq!(nm.status(), StatusCode::NOT_MODIFIED);
        let bad = call(Some((header::RANGE, "bytes=50-".into())))
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(bad.headers()[header::CONTENT_RANGE], "bytes */10");
    }
}
