//! Static `core` delivery from the directory that `fsip publish` creates.
//!
//! The directory mirrors the URL paths (`.well-known/fsip.json`,
//! `fsip/pub/…`, `fsip/chunks/…`). Cache durations per [`cache::CacheClass`],
//! strong `ETag`s with `If-None-Match` ([`etag`]), range requests and
//! precompressed variants (`.br`, `.zst`, `.gz` next to the file) via
//! `tower-http`; files are streamed, never loaded completely into memory.
//! HTML, scripts and stylesheets are never served (spec §1.6).

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::{Next, from_fn, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use tower_http::services::ServeDir;

use crate::blob::BlobPath;
use crate::error::ApiError;
use crate::jose::Jwk;

pub mod cache;
pub mod etag;
pub mod log;

pub use cache::CacheClass;
pub use log::StorageLog;

/// Settings of the static delivery.
#[derive(Debug, Clone)]
pub struct StaticConfig {
    /// Root of the published directory.
    pub root: PathBuf,
    /// Path of the chunks (`endpoints.chunks`), e.g. `/fsip/chunks`.
    pub chunks_path: String,
    /// Serve chunks only with a valid `fsip_grant` (spec §7, optional).
    pub require_chunk_grant: bool,
}

const FORBIDDEN_EXT: &[&str] = &[".html", ".htm", ".js", ".mjs", ".css", ".svg", ".xhtml"];

async fn headers_mw(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_ascii_lowercase();
    let hidden = path
        .split('/')
        .any(|seg| seg.starts_with('.') && seg != ".well-known");
    if hidden || FORBIDDEN_EXT.iter().any(|e| path.ends_with(e)) {
        return ApiError::NotFound.into_response();
    }
    let mut resp = next.run(req).await;
    let status = resp.status();
    let h = resp.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if status == StatusCode::NOT_MODIFIED {
        return resp;
    }
    if !status.is_success() {
        h.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static(CacheClass::Error.header()),
        );
        return resp;
    }
    let class = CacheClass::for_path(&path);
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(class.header()),
    );
    let json = path.ends_with(".json");
    let ct = if json {
        "application/json"
    } else {
        "application/octet-stream"
    };
    if !path.contains("/assets/") {
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
    }
    if json {
        h.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    }
    resp
}

struct Unreadable {
    root: PathBuf,
    log: Arc<StorageLog>,
    clock: crate::clock::SharedClock,
}

/// A `404` from the folder can also mean "present but unreadable" (`tower-http`
/// reports missing permissions as `404`). Then it is a server error: `500`,
/// an entry in the log and in `GET {admin}/status`, never silently a `404`.
async fn unreadable_mw(State(u): State<Arc<Unreadable>>, req: Request, next: Next) -> Response {
    let path = BlobPath::parse(req.uri().path());
    let resp = next.run(req).await;
    if resp.status() != StatusCode::NOT_FOUND {
        return resp;
    }
    let Some(path) = path else {
        return resp;
    };
    let file = u.root.join(path.as_str());
    let problem = match tokio::fs::metadata(&file).await {
        Ok(m) if m.is_file() => tokio::fs::File::open(&file).await.err(),
        Ok(_) => None,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            None
        }
        Err(e) => Some(e),
    };
    match problem {
        None => resp,
        Some(e) => {
            u.log.error(
                u.clock.now_unix(),
                format!("cannot read {} from the store folder: {e}", path.as_str()),
            );
            ApiError::internal(format!("{}: not readable", path.as_str())).into_response()
        }
    }
}

/// `ETag` and `304 Not Modified` for the directory.
async fn etag_mw(State(tags): State<Arc<etag::DirEtags>>, req: Request, next: Next) -> Response {
    let conditional = req.method() == Method::GET || req.method() == Method::HEAD;
    let Some(path) = BlobPath::parse(req.uri().path()).filter(|_| conditional) else {
        return next.run(req).await;
    };
    let Some(tag) = tags.etag(&path).await else {
        return next.run(req).await;
    };
    let inm = req
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok());
    if inm.is_some_and(|v| etag::matches(v, &tag)) {
        let class = CacheClass::for_path(path.as_str());
        let mut resp = StatusCode::NOT_MODIFIED.into_response();
        let h = resp.headers_mut();
        if let Ok(v) = HeaderValue::from_str(&tag) {
            h.insert(header::ETAG, v);
        }
        h.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static(class.header()),
        );
        return resp;
    }
    let mut resp = next.run(req).await;
    if resp.status().is_success() {
        let enc = resp
            .headers()
            .get(header::CONTENT_ENCODING)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        if let Ok(v) = HeaderValue::from_str(&etag::with_encoding(&tag, enc.as_deref())) {
            resp.headers_mut().insert(header::ETAG, v);
        }
    }
    resp
}

struct GrantGate {
    prefix: String,
    key: Jwk,
    clock: crate::clock::SharedClock,
}

async fn grant_mw(State(g): State<Arc<GrantGate>>, req: Request, next: Next) -> Response {
    if req.uri().path().starts_with(&g.prefix) {
        let grant = req.uri().query().and_then(|q| {
            url::form_urlencoded::parse(q.as_bytes())
                .find(|(k, _)| k == fsip_protocol::version::QUERY_FSIP_GRANT)
                .map(|(_, v)| v.into_owned())
        });
        let ok =
            grant.is_some_and(|t| crate::keys::verify_chunk_grant(&g.key, &t, g.clock.now_unix()));
        if !ok {
            return ApiError::Forbidden("fsip_grant missing or invalid".into()).into_response();
        }
    }
    next.run(req).await
}

/// Source of the static delivery.
#[derive(Debug, Clone)]
pub enum StaticSource {
    /// Directory from `fsip publish` (with range requests via `tower-http`).
    Dir(StaticConfig),
    /// Custom storage ([`crate::blob::BlobStore`]).
    Blobs(crate::blob::BlobConfig),
}

impl StaticSource {
    fn chunks_path(&self) -> &str {
        match self {
            Self::Dir(c) => &c.chunks_path,
            Self::Blobs(c) => &c.chunks_path,
        }
    }

    fn require_chunk_grant(&self) -> bool {
        match self {
            Self::Dir(c) => c.require_chunk_grant,
            Self::Blobs(c) => c.require_chunk_grant,
        }
    }
}

/// Router that serves the directory (as a fallback behind the dynamic routes).
///
/// `grant_key`: public key of the chunk access grants (only used
/// if `require_chunk_grant` is set).
pub fn router<S: Clone + Send + Sync + 'static>(
    cfg: &StaticConfig,
    grant_key: &Jwk,
    clock: crate::clock::SharedClock,
) -> Router<S> {
    source_router(
        &StaticSource::Dir(cfg.clone()),
        grant_key,
        clock,
        Arc::default(),
    )
}

/// Router for any source. The security layer (forbidden file kinds,
/// hidden files, cache headers, `fsip_grant`) always sits on top.
pub fn source_router<S: Clone + Send + Sync + 'static>(
    src: &StaticSource,
    grant_key: &Jwk,
    clock: crate::clock::SharedClock,
    log: Arc<StorageLog>,
) -> Router<S> {
    let inner: Router<S> = match src {
        StaticSource::Dir(cfg) => {
            let dir = ServeDir::new(&cfg.root)
                .append_index_html_on_directories(false)
                .precompressed_br()
                .precompressed_zstd()
                .precompressed_gzip();
            let tags = Arc::new(etag::DirEtags::new(&cfg.root));
            let unreadable = Arc::new(Unreadable {
                root: cfg.root.clone(),
                log,
                clock: clock.clone(),
            });
            Router::new()
                .fallback_service(dir)
                .layer(from_fn_with_state(unreadable, unreadable_mw))
                .layer(from_fn_with_state(tags, etag_mw))
        }
        StaticSource::Blobs(cfg) => crate::blob::raw_router(cfg.store.clone()),
    };
    let mut r = inner.layer(from_fn(headers_mw));
    if src.require_chunk_grant() {
        let gate = Arc::new(GrantGate {
            prefix: format!("{}/", src.chunks_path().trim_end_matches('/')),
            key: grant_key.clone(),
            clock,
        });
        r = r.layer(from_fn_with_state(gate, grant_mw));
    }
    r
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use tower::ServiceExt;

    use super::*;

    fn app(root: &std::path::Path) -> Router {
        let key = crate::jose::JwsSigner::ed25519_from_seed(&[1; 32]).unwrap();
        router(
            &StaticConfig {
                root: root.to_path_buf(),
                chunks_path: "/fsip/chunks".into(),
                require_chunk_grant: false,
            },
            key.public_jwk(),
            crate::clock::system(),
        )
    }

    async fn get(app: &Router, path: &str, h: &[(header::HeaderName, &str)]) -> Response {
        let mut r = Request::get(path);
        for (k, v) in h {
            r = r.header(k, *v);
        }
        app.clone()
            .oneshot(r.body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    fn hv(r: &Response, k: header::HeaderName) -> String {
        r.headers()
            .get(k)
            .map(|v| v.to_str().unwrap().to_owned())
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn etag_304_range_and_precompressed() {
        let d = tempfile::tempdir().unwrap();
        let hex = "ab".repeat(32);
        std::fs::create_dir_all(d.path().join("fsip/chunks")).unwrap();
        std::fs::create_dir_all(d.path().join("fsip/pub")).unwrap();
        std::fs::write(d.path().join(format!("fsip/chunks/{hex}")), b"0123456789").unwrap();
        std::fs::write(d.path().join("fsip/pub/timestamp.json"), b"{\"v\":1}").unwrap();
        std::fs::write(d.path().join("fsip/pub/timestamp.json.br"), b"BR").unwrap();
        let app = app(d.path());

        let chunk = format!("/fsip/chunks/{hex}");
        let r = get(&app, &chunk, &[]).await;
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(hv(&r, header::ETAG), format!("\"{hex}\""));
        assert!(hv(&r, header::CACHE_CONTROL).contains("immutable"));

        let r = get(&app, &chunk, &[(header::RANGE, "bytes=2-4")]).await;
        assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
        let body = axum::body::to_bytes(r.into_body(), 100).await.unwrap();
        assert_eq!(&body[..], b"234");

        let r = get(
            &app,
            &chunk,
            &[(header::IF_NONE_MATCH, &format!("\"{hex}\""))],
        )
        .await;
        assert_eq!(r.status(), StatusCode::NOT_MODIFIED);
        assert!(hv(&r, header::CACHE_CONTROL).contains("immutable"));

        let ts = "/fsip/pub/timestamp.json";
        let r = get(&app, ts, &[]).await;
        let tag = hv(&r, header::ETAG);
        assert!(tag.starts_with('"'));
        assert_eq!(
            hv(&r, header::CACHE_CONTROL),
            "public, max-age=10, must-revalidate"
        );
        let r = get(&app, ts, &[(header::ACCEPT_ENCODING, "br")]).await;
        assert_eq!(hv(&r, header::CONTENT_ENCODING), "br");
        assert_eq!(hv(&r, header::CONTENT_TYPE), "application/json");
        let br_tag = hv(&r, header::ETAG);
        assert!(br_tag.ends_with("-br\""), "{br_tag}");
        assert_ne!(br_tag, tag);
        let r = get(&app, ts, &[(header::IF_NONE_MATCH, &br_tag)]).await;
        assert_eq!(r.status(), StatusCode::NOT_MODIFIED);

        let r = get(&app, "/fsip/pub/missing.json", &[]).await;
        assert_eq!(r.status(), StatusCode::NOT_FOUND);
        assert_eq!(hv(&r, header::CACHE_CONTROL), "no-store");
    }
}
