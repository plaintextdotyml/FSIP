//! S3-compatible object storage as a [`BlobStore`] (feature `s3`).
//!
//! * **proxy** (default): the server fetches files from the bucket and streams them
//!   on, with `Range` and `If-None-Match` handled directly by the storage, without loading the file
//!   into memory. The SDK's security layer (path rules,
//!   file kinds, cache headers, `fsip_grant`) sits on top as always.
//! * **redirect**: the server answers chunks under `redirect_prefix` with
//!   `307` to a presigned URL (or to `public_base_url`, e.g. a
//!   CDN). Everything else (manifest, timestamp, root) still comes from the server.
//!   Note: the reference client deliberately follows no redirects; for it
//!   the CDN is entered as a mirror in `endpoints.chunks` (see
//!   `docs/server-operations.md`). The mode is meant for custom clients and CDNs.
//!
//! [`upload_dir`] uploads the output of `fsip publish` in a safe
//! order: content-addressed files first, `timestamp.json` last.

pub mod sigv4;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use reqwest::{Method, StatusCode, header};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::{BlobFuture, BlobPath, BlobReply, BlobRequest, BlobStore, FetchFuture};
use crate::store::{StoreError, StoreResult};
use sigv4::{AmzDate, Canonical, Credentials, Scope};

/// Delivery of the chunks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum S3Mode {
    /// Stream through the server.
    #[default]
    Proxy,
    /// `307` to a presigned URL or CDN.
    Redirect,
}

/// Settings.
#[derive(Debug)]
pub struct S3Config {
    /// Endpoint, e.g. `https://s3.eu-central-1.amazonaws.com` or `http://minio:9000`.
    pub endpoint: url::Url,
    /// Region (MinIO and many others: `us-east-1`).
    pub region: String,
    /// Bucket.
    pub bucket: String,
    /// Prefix in the bucket (without a leading `/`, e.g. `store/`).
    pub prefix: String,
    /// Path style (`endpoint/bucket/key`) instead of virtual hosts (`bucket.endpoint/key`).
    /// MinIO and most self-hosted storage need `true`.
    pub path_style: bool,
    /// Credentials.
    pub credentials: Credentials,
    /// Delivery.
    pub mode: S3Mode,
    /// Only these paths are redirected (default `fsip/chunks/`).
    pub redirect_prefix: String,
    /// Redirect to this base instead of presigned URLs (CDN in front of the bucket).
    pub public_base_url: Option<url::Url>,
    /// Validity of presigned URLs in seconds (60–3600).
    pub presign_secs: u64,
}

/// Low-level access to a bucket.
#[derive(Debug)]
pub struct S3Client {
    cfg: S3Config,
    http: reqwest::Client,
}

fn be(e: impl std::fmt::Display) -> StoreError {
    StoreError::Backend(format!("S3: {e}"))
}

/// Response of a fetch.
pub struct S3Object {
    /// Status (200, 206, 304, 404, 416 …).
    pub status: StatusCode,
    /// Response.
    pub response: reqwest::Response,
}

impl S3Client {
    /// New client.
    pub fn new(cfg: S3Config) -> StoreResult<Self> {
        if cfg.bucket.is_empty() || cfg.endpoint.host_str().is_none() {
            return Err(be("bucket and endpoint are required"));
        }
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(be)?;
        Ok(Self { cfg, http })
    }

    /// Settings.
    pub fn config(&self) -> &S3Config {
        &self.cfg
    }

    fn host(&self) -> String {
        let h = self.cfg.endpoint.host_str().unwrap_or_default();
        let host = match self.cfg.endpoint.port() {
            Some(p) => format!("{h}:{p}"),
            None => h.to_owned(),
        };
        if self.cfg.path_style {
            host
        } else {
            format!("{}.{host}", self.cfg.bucket)
        }
    }

    fn object_path(&self, key: &str) -> String {
        let full = format!("{}{key}", self.cfg.prefix);
        let enc = sigv4::uri_encode(&full, true);
        if self.cfg.path_style {
            format!("/{}/{enc}", self.cfg.bucket)
        } else {
            format!("/{enc}")
        }
    }

    fn scope(&self) -> Scope<'_> {
        Scope {
            region: &self.cfg.region,
            service: "s3",
        }
    }

    fn signed(
        &self,
        method: Method,
        key: &str,
        extra: Vec<(String, String)>,
        payload_hash: &str,
    ) -> reqwest::RequestBuilder {
        let date = AmzDate::now();
        let host = self.host();
        let path = self.object_path(key);
        let mut headers = extra;
        headers.push(("x-amz-content-sha256".into(), payload_hash.into()));
        headers.push(("x-amz-date".into(), date.as_str().into()));
        if let Some(t) = &self.cfg.credentials.session_token {
            headers.push(("x-amz-security-token".into(), t.to_string()));
        }
        let canon = Canonical {
            method: method.as_str(),
            host: &host,
            path: &path,
            query: vec![],
            headers: headers.clone(),
            payload_hash,
        };
        let auth = sigv4::authorization(&self.cfg.credentials, &self.scope(), &date, &canon);
        let url = format!("{}://{host}{path}", self.cfg.endpoint.scheme());
        let mut rb = self.http.request(method, url);
        for (k, v) in headers {
            rb = rb.header(k, v);
        }
        rb.header(header::AUTHORIZATION, auth)
    }

    /// `GET` with an optional range and `If-None-Match`.
    pub async fn get(&self, key: &str, req: &BlobRequest) -> StoreResult<S3Object> {
        let mut extra = Vec::new();
        if let Some(r) = req.range {
            extra.push(("range".to_owned(), r.header_value()));
        }
        if let Some(inm) = &req.if_none_match {
            extra.push(("if-none-match".to_owned(), inm.clone()));
        }
        let response = self
            .signed(Method::GET, key, extra, sigv4::EMPTY_SHA256)
            .send()
            .await
            .map_err(be)?;
        Ok(S3Object {
            status: response.status(),
            response,
        })
    }

    /// Does the object exist?
    pub async fn exists(&self, key: &str) -> StoreResult<bool> {
        let r = self
            .signed(Method::HEAD, key, vec![], sigv4::EMPTY_SHA256)
            .send()
            .await
            .map_err(be)?;
        match r.status() {
            s if s.is_success() => Ok(true),
            StatusCode::NOT_FOUND => Ok(false),
            s => Err(be(format!("HEAD {key}: {s}"))),
        }
    }

    /// Stores an object (body included in the signature).
    pub async fn put(
        &self,
        key: &str,
        bytes: Vec<u8>,
        content_type: &str,
        cache_control: &str,
    ) -> StoreResult<()> {
        let hash = hex::encode(Sha256::digest(&bytes));
        let extra = vec![
            ("cache-control".to_owned(), cache_control.to_owned()),
            ("content-type".to_owned(), content_type.to_owned()),
        ];
        let r = self
            .signed(Method::PUT, key, extra, &hash)
            .body(bytes)
            .send()
            .await
            .map_err(be)?;
        if r.status().is_success() {
            Ok(())
        } else {
            Err(be(format!("PUT {key}: {}", r.status())))
        }
    }

    /// Presigned `GET` URL.
    pub fn presign_get(&self, key: &str) -> String {
        let host = self.host();
        let path = self.object_path(key);
        let canon = Canonical {
            method: "GET",
            host: &host,
            path: &path,
            query: vec![],
            headers: vec![],
            payload_hash: sigv4::UNSIGNED_PAYLOAD,
        };
        sigv4::presign(
            &self.cfg.credentials,
            &self.scope(),
            &AmzDate::now(),
            self.cfg.endpoint.scheme(),
            &canon,
            self.cfg.presign_secs.clamp(60, 3600),
        )
    }
}

fn header_str(r: &reqwest::Response, name: header::HeaderName) -> Option<String> {
    r.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

/// [`BlobStore`] over a bucket.
#[derive(Debug, Clone)]
pub struct S3BlobStore {
    client: Arc<S3Client>,
}

impl S3BlobStore {
    /// New storage.
    pub fn new(cfg: S3Config) -> StoreResult<Self> {
        Ok(Self {
            client: Arc::new(S3Client::new(cfg)?),
        })
    }

    /// The client (e.g. for [`upload_dir`]).
    pub fn client(&self) -> &S3Client {
        &self.client
    }

    fn redirect_target(&self, path: &BlobPath) -> Option<String> {
        let cfg = self.client.config();
        if cfg.mode != S3Mode::Redirect || !path.as_str().starts_with(&cfg.redirect_prefix) {
            return None;
        }
        Some(match &cfg.public_base_url {
            Some(base) => format!("{}/{}", base.as_str().trim_end_matches('/'), path.as_str()),
            None => self.client.presign_get(path.as_str()),
        })
    }

    async fn fetch_inner(&self, path: &BlobPath, req: &BlobRequest) -> StoreResult<BlobReply> {
        if let Some(url) = self.redirect_target(path) {
            return Ok(BlobReply::Redirect(url));
        }
        // Content-addressed: the ETag is the name, 304 without a request to the storage.
        let named = crate::statics::etag::from_name(path.as_str());
        if let Some(e) = &named {
            if req
                .if_none_match
                .as_deref()
                .is_some_and(|v| crate::statics::etag::matches(v, e))
            {
                return Ok(BlobReply::NotModified { etag: named });
            }
        }
        let forwarded = BlobRequest {
            range: req.range,
            if_none_match: req.if_none_match.clone().filter(|_| named.is_none()),
        };
        let obj = self.client.get(path.as_str(), &forwarded).await?;
        let r = obj.response;
        let etag = named.or_else(|| header_str(&r, header::ETAG));
        match obj.status {
            StatusCode::NOT_FOUND | StatusCode::FORBIDDEN => Ok(BlobReply::NotFound),
            StatusCode::NOT_MODIFIED => Ok(BlobReply::NotModified { etag }),
            StatusCode::RANGE_NOT_SATISFIABLE => {
                let total = header_str(&r, header::CONTENT_RANGE)
                    .and_then(|v| v.rsplit('/').next().and_then(|t| t.parse().ok()))
                    .unwrap_or(0);
                Ok(BlobReply::Unsatisfiable { total })
            }
            s if s == StatusCode::OK || s == StatusCode::PARTIAL_CONTENT => {
                let range = if s == StatusCode::PARTIAL_CONTENT {
                    header_str(&r, header::CONTENT_RANGE)
                        .and_then(|v| super::range::parse_content_range(&v))
                } else {
                    None
                };
                let len = r.content_length().unwrap_or(0);
                Ok(BlobReply::Found {
                    body: Body::from_stream(r.bytes_stream()),
                    len,
                    range,
                    etag,
                })
            }
            s => Err(be(format!("GET {}: {s}", path.as_str()))),
        }
    }
}

impl BlobStore for S3BlobStore {
    fn get<'a>(&'a self, path: &'a BlobPath) -> BlobFuture<'a> {
        Box::pin(async move {
            let obj = self
                .client
                .get(path.as_str(), &BlobRequest::default())
                .await?;
            match obj.status {
                StatusCode::NOT_FOUND | StatusCode::FORBIDDEN => Ok(None),
                s if s.is_success() => Ok(Some(obj.response.bytes().await.map_err(be)?.to_vec())),
                s => Err(be(format!("GET {}: {s}", path.as_str()))),
            }
        })
    }

    fn fetch<'a>(&'a self, path: &'a BlobPath, req: &'a BlobRequest) -> FetchFuture<'a> {
        Box::pin(self.fetch_inner(path, req))
    }
}

/// Result of [`upload_dir`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct UploadReport {
    /// Newly uploaded.
    pub uploaded: usize,
    /// Already present (content-addressed, skipped).
    pub skipped: usize,
}

fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let p = e.path();
        if e.file_type()?.is_dir() {
            walk(&p, root, out)?;
        } else if let Ok(rel) = p.strip_prefix(root) {
            let rel = rel.to_string_lossy().replace('\\', "/");
            if BlobPath::parse(&rel).is_some() {
                out.push((rel, p));
            }
        }
    }
    Ok(())
}

/// Order: content-addressed (0), `root/` (1), manifest (2), `timestamp.json` (3).
fn upload_rank(rel: &str) -> u8 {
    match crate::statics::CacheClass::for_path(rel) {
        crate::statics::CacheClass::Immutable => 0,
        crate::statics::CacheClass::Timestamp => 3,
        _ if rel.contains("/root/") => 1,
        _ => 2,
    }
}

/// Uploads the output of `fsip publish`. Content-addressed files that already exist in the
/// bucket are skipped; precompressed variants (`.br`,
/// `.zst`, `.gz`) and forbidden file kinds stay local. `timestamp.json` comes
/// last so that clients never point to files that are still missing.
pub async fn upload_dir(client: &S3Client, dir: &Path) -> StoreResult<UploadReport> {
    let mut files = Vec::new();
    walk(dir, dir, &mut files).map_err(be)?;
    files.retain(|(rel, _)| {
        let l = rel.to_ascii_lowercase();
        ![".br", ".zst", ".gz", ".html", ".htm", ".js", ".css", ".svg"]
            .iter()
            .any(|e| l.ends_with(e))
    });
    files.sort_by_key(|(rel, _)| (upload_rank(rel), rel.clone()));
    let mut report = UploadReport::default();
    for (rel, path) in files {
        let class = crate::statics::CacheClass::for_path(&rel);
        if class == crate::statics::CacheClass::Immutable && client.exists(&rel).await? {
            report.skipped += 1;
            continue;
        }
        let bytes = Zeroizing::new(std::fs::read(&path).map_err(be)?);
        let ct = if rel.ends_with(".json") {
            "application/json"
        } else {
            "application/octet-stream"
        };
        client.put(&rel, bytes.to_vec(), ct, class.header()).await?;
        report.uploaded += 1;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(endpoint: &str, path_style: bool, mode: S3Mode) -> S3Config {
        S3Config {
            endpoint: endpoint.parse().unwrap(),
            region: "us-east-1".into(),
            bucket: "store".into(),
            prefix: "p/".into(),
            path_style,
            credentials: Credentials {
                access_key_id: "AK".into(),
                secret_access_key: Zeroizing::new("SK".into()),
                session_token: None,
            },
            mode,
            redirect_prefix: "fsip/chunks/".into(),
            public_base_url: None,
            presign_secs: 600,
        }
    }

    #[test]
    fn addresses_and_forwarding() {
        let c = S3Client::new(cfg("http://minio:9000", true, S3Mode::Proxy)).unwrap();
        assert_eq!(c.host(), "minio:9000");
        assert_eq!(c.object_path("fsip/x.json"), "/store/p/fsip/x.json");
        let c = S3Client::new(cfg("https://s3.example", false, S3Mode::Proxy)).unwrap();
        assert_eq!(c.host(), "store.s3.example");
        assert_eq!(c.object_path("a"), "/p/a");

        let s = S3BlobStore::new(cfg("https://s3.example", false, S3Mode::Redirect)).unwrap();
        let chunk = BlobPath::parse(&format!("fsip/chunks/{}", "ab".repeat(32))).unwrap();
        let url = s.redirect_target(&chunk).unwrap();
        assert!(url.starts_with("https://store.s3.example/p/fsip/chunks/"));
        assert!(url.contains("X-Amz-Signature="));
        assert!(!url.contains("SK"));
        let ts = BlobPath::parse("fsip/pub/timestamp.json").unwrap();
        assert!(s.redirect_target(&ts).is_none(), "chunks only");

        let mut c = cfg("https://s3.example", false, S3Mode::Redirect);
        c.public_base_url = Some("https://cdn.example/".parse().unwrap());
        let s = S3BlobStore::new(c).unwrap();
        assert_eq!(
            s.redirect_target(&chunk).unwrap(),
            format!("https://cdn.example/{}", chunk.as_str())
        );
        assert!(S3Client::new(cfg("http://x", true, S3Mode::Proxy)).is_ok());
    }

    #[test]
    fn upload_order() {
        let h = "ab".repeat(32);
        let mut v = [
            "fsip/pub/timestamp.json".to_owned(),
            ".well-known/fsip.json".to_owned(),
            "fsip/pub/root/2.json".to_owned(),
            format!("fsip/chunks/{h}"),
        ];
        v.sort_by_key(|r| upload_rank(r));
        assert_eq!(v[0], format!("fsip/chunks/{h}"));
        assert_eq!(v[3], "fsip/pub/timestamp.json");
        assert_eq!(v[1], "fsip/pub/root/2.json");
    }

    /// Against a real S3-compatible service (e.g. `moto_server`, MinIO), only
    /// if `FSIP_TEST_S3_ENDPOINT` is set; the bucket `fsiptest` is created.
    #[tokio::test]
    async fn real_storage_upload_range_and_304() {
        let Ok(ep) = std::env::var("FSIP_TEST_S3_ENDPOINT") else {
            eprintln!("FSIP_TEST_S3_ENDPOINT not set; S3 test skipped");
            return;
        };
        let mut c = cfg(&ep, true, S3Mode::Proxy);
        c.bucket = "fsiptest".into();
        c.prefix = String::new();
        let client = S3Client::new(c).unwrap();
        // Create the bucket (PUT on the bucket; an "already exists" error does not matter).
        let _ = client
            .signed(Method::PUT, "", vec![], sigv4::EMPTY_SHA256)
            .send()
            .await;
        let d = tempfile::tempdir().unwrap();
        let mut rnd = [0u8; 32];
        rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut rnd);
        let h = hex::encode(rnd);
        std::fs::create_dir_all(d.path().join("fsip/chunks")).unwrap();
        std::fs::create_dir_all(d.path().join("fsip/pub")).unwrap();
        std::fs::write(d.path().join(format!("fsip/chunks/{h}")), b"0123456789").unwrap();
        std::fs::write(d.path().join("fsip/pub/timestamp.json"), b"{}").unwrap();
        std::fs::write(d.path().join("fsip/pub/timestamp.json.br"), b"x").unwrap();
        let r = upload_dir(&client, d.path()).await.unwrap();
        assert_eq!(r.uploaded, 2);
        let r = upload_dir(&client, d.path()).await.unwrap();
        assert_eq!((r.uploaded, r.skipped), (1, 1));

        let store = S3BlobStore {
            client: Arc::new(client),
        };
        let chunk = BlobPath::parse(&format!("fsip/chunks/{h}")).unwrap();
        let req = BlobRequest {
            range: Some(super::super::ByteRange::FromTo(2, 4)),
            if_none_match: None,
        };
        match store.fetch(&chunk, &req).await.unwrap() {
            BlobReply::Found { body, range, .. } => {
                assert_eq!(range, Some((2, 4, 10)));
                let b = axum::body::to_bytes(body, 100).await.unwrap();
                assert_eq!(&b[..], b"234");
            }
            other => panic!("{other:?}"),
        }
        let cached = BlobRequest {
            range: None,
            if_none_match: Some(format!("\"{h}\"")),
        };
        assert!(matches!(
            store.fetch(&chunk, &cached).await.unwrap(),
            BlobReply::NotModified { .. }
        ));
        let ts = BlobPath::parse("fsip/pub/timestamp.json").unwrap();
        let etag = match store.fetch(&ts, &BlobRequest::default()).await.unwrap() {
            BlobReply::Found { etag, .. } => etag.unwrap(),
            other => panic!("{other:?}"),
        };
        let again = BlobRequest {
            range: None,
            if_none_match: Some(etag),
        };
        assert!(matches!(
            store.fetch(&ts, &again).await.unwrap(),
            BlobReply::NotModified { .. }
        ));
        let missing = BlobPath::parse("fsip/pub/nix.json").unwrap();
        assert!(store.get(&missing).await.unwrap().is_none());
        assert_eq!(
            store
                .get(&BlobPath::parse("fsip/pub/timestamp.json").unwrap())
                .await
                .unwrap()
                .unwrap(),
            b"{}"
        );
    }
}
