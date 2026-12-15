//! Transport from a folder: `https://host[:port]/path` → `<root>/<host[_port]>/path`.
//! For tests and mirrors on storage media; there is no sign-in and no events here.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use fsip_auth::AuthError;
use fsip_auth::http::{AuthHttp, HttpRequest, HttpResponse};
use fsip_delivery::{Conditional, FetchError, Fetcher};
use fsip_policy::Zone;

use super::{ByteStream, Transport};
use crate::error::{ClientError, Result};

/// Fetcher from a folder.
#[derive(Debug, Clone)]
pub struct DirFetcher {
    root: PathBuf,
    requests: Arc<AtomicUsize>,
    not_modified: Arc<AtomicUsize>,
    /// Fixed answers per path (e.g. 403 as behind a CDN access rule).
    statuses: Arc<Mutex<BTreeMap<String, u16>>>,
    /// No network: every request fails as with a server that is switched off.
    offline: Arc<AtomicBool>,
    /// Simulated errors for paths with a prefix (download tests).
    faults: Arc<Mutex<Vec<Fault>>>,
    /// Requests per path.
    per_path: Arc<Mutex<BTreeMap<String, usize>>>,
    /// Delay per request in milliseconds (makes parallelism measurable).
    delay_ms: Arc<AtomicUsize>,
    /// Concurrently open requests and the maximum.
    in_flight: Arc<AtomicUsize>,
    max_in_flight: Arc<AtomicUsize>,
}

/// Simulated error: the next `times` requests to paths with `prefix` get
/// `status` (429/503 with optional `Retry-After`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    /// Path prefix, e.g. `/fsip/chunks/`.
    pub prefix: String,
    /// Status.
    pub status: u16,
    /// `Retry-After` in seconds.
    pub retry_after: Option<u64>,
    /// How many more times.
    pub times: usize,
    /// Answer this many matching requests normally first.
    pub after: usize,
}

/// Error for an HTTP status as with a real server.
fn status_error(status: u16, url: &str) -> FetchError {
    match status {
        403 => FetchError::Forbidden(url.to_owned()),
        404 => FetchError::NotFound(url.to_owned()),
        _ => FetchError::Status {
            status,
            url: url.to_owned(),
        },
    }
}

/// `ETag` like an HTTP server: hash of the content in quotes.
pub fn etag_of(bytes: &[u8]) -> String {
    format!("\"{}\"", fsip_protocol::Sha256Hash::of(bytes).to_hex())
}

/// File path for an address (only `https`/`http`, without `..`).
pub fn url_to_path(root: &Path, url: &str) -> Option<PathBuf> {
    let u = url::Url::parse(url).ok()?;
    let host = match u.port() {
        Some(p) => format!("{}_{p}", u.host_str()?),
        None => u.host_str()?.to_owned(),
    };
    let rel = PathBuf::from(u.path().trim_start_matches('/'));
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(root.join(host).join(rel))
}

impl DirFetcher {
    /// Fetcher for `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            requests: Arc::new(AtomicUsize::new(0)),
            not_modified: Arc::new(AtomicUsize::new(0)),
            statuses: Arc::new(Mutex::new(BTreeMap::new())),
            offline: Arc::new(AtomicBool::new(false)),
            faults: Arc::new(Mutex::new(Vec::new())),
            per_path: Arc::new(Mutex::new(BTreeMap::new())),
            delay_ms: Arc::new(AtomicUsize::new(0)),
            in_flight: Arc::new(AtomicUsize::new(0)),
            max_in_flight: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Simulates an error (see [`Fault`]).
    pub fn add_fault(&self, f: Fault) {
        if let Ok(mut v) = self.faults.lock() {
            v.push(f);
        }
    }

    fn take_fault(&self, url: &str) -> Option<FetchError> {
        let path = url::Url::parse(url).ok()?.path().to_owned();
        let mut v = self.faults.lock().ok()?;
        let f = v
            .iter_mut()
            .find(|f| f.times > 0 && path.starts_with(&f.prefix))?;
        if f.after > 0 {
            f.after -= 1;
            return None;
        }
        f.times -= 1;
        Some(match f.status {
            429 | 503 => FetchError::Busy {
                status: f.status,
                url: url.to_owned(),
                retry_after: f.retry_after,
            },
            s => status_error(s, url),
        })
    }

    /// Requests to paths with this prefix.
    pub fn requests_with_prefix(&self, prefix: &str) -> usize {
        self.per_path
            .lock()
            .map(|m| {
                m.iter()
                    .filter(|(k, _)| k.starts_with(prefix))
                    .map(|(_, v)| *v)
                    .sum()
            })
            .unwrap_or(0)
    }

    /// Delay per request (milliseconds).
    pub fn set_delay_ms(&self, ms: usize) {
        self.delay_ms.store(ms, Ordering::Relaxed);
    }

    /// Maximum number of concurrently open requests so far.
    pub fn max_in_flight(&self) -> usize {
        self.max_in_flight.load(Ordering::Relaxed)
    }

    /// Simulates an unreachable server (`true`) or undoes that.
    pub fn set_offline(&self, on: bool) {
        self.offline.store(on, Ordering::Relaxed);
    }

    /// Answers the address with path `path` (e.g. `/fsip/pub/root/2.json`)
    /// with `status` from now on; `None` undoes that.
    pub fn set_status(&self, path: &str, status: Option<u16>) {
        if let Ok(mut m) = self.statuses.lock() {
            match status {
                Some(s) => m.insert(path.to_owned(), s),
                None => m.remove(path),
            };
        }
    }

    fn forced_status(&self, url: &str) -> Option<u16> {
        let path = url::Url::parse(url).ok()?.path().to_owned();
        self.statuses.lock().ok()?.get(&path).copied()
    }

    /// "Not modified" answers (304) so far.
    pub fn not_modified_count(&self) -> usize {
        self.not_modified.load(Ordering::Relaxed)
    }

    /// Requests so far.
    pub fn request_count(&self) -> usize {
        self.requests.load(Ordering::Relaxed)
    }
}

impl Fetcher for DirFetcher {
    fn fetch(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> impl Future<Output = std::result::Result<Vec<u8>, FetchError>> + Send {
        self.requests.fetch_add(1, Ordering::Relaxed);
        if let (Ok(u), Ok(mut m)) = (url::Url::parse(url), self.per_path.lock()) {
            *m.entry(u.path().to_owned()).or_default() += 1;
        }
        let delay = self.delay_ms.load(Ordering::Relaxed);
        let in_flight = self.in_flight.clone();
        let max = self.max_in_flight.clone();
        let res = self.fetch_now(url, max_bytes);
        async move {
            if delay > 0 {
                let n = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                max.fetch_max(n, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(delay as u64)).await;
                in_flight.fetch_sub(1, Ordering::SeqCst);
            }
            res
        }
    }

    fn fetch_if_none_match(
        &self,
        url: &str,
        max_bytes: usize,
        etag: Option<&str>,
    ) -> impl Future<Output = std::result::Result<Conditional, FetchError>> + Send {
        let fut = self.fetch(url, max_bytes);
        let etag = etag.map(str::to_owned);
        let counter = self.not_modified.clone();
        async move {
            let bytes = fut.await?;
            let current = etag_of(&bytes);
            if etag.as_deref() == Some(current.as_str()) {
                counter.fetch_add(1, Ordering::Relaxed);
                return Ok(Conditional::NotModified);
            }
            Ok(Conditional::Modified {
                bytes,
                etag: Some(current),
            })
        }
    }
}

impl DirFetcher {
    fn fetch_now(&self, url: &str, max_bytes: usize) -> std::result::Result<Vec<u8>, FetchError> {
        if self.offline.load(Ordering::Relaxed) {
            return Err(FetchError::Network(format!("connection refused: {url}")));
        }
        if let Some(status) = self.forced_status(url) {
            return Err(status_error(status, url));
        }
        if let Some(e) = self.take_fault(url) {
            return Err(e);
        }
        match url_to_path(&self.root, url) {
            None => Err(FetchError::NotFound(url.to_owned())),
            Some(p) => match std::fs::read(&p) {
                Ok(b) if b.len() > max_bytes => Err(FetchError::TooLarge {
                    limit: max_bytes,
                    url: url.to_owned(),
                }),
                Ok(b) => Ok(b),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    Err(FetchError::NotFound(url.to_owned()))
                }
                Err(e) => Err(FetchError::Network(e.to_string())),
            },
        }
    }
}

/// No authorization server reachable.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoAuthHttp;

impl AuthHttp for NoAuthHttp {
    fn send(
        &self,
        _req: HttpRequest,
    ) -> impl Future<Output = fsip_auth::Result<HttpResponse>> + Send {
        std::future::ready(Err(AuthError::Network(
            "no network (folder transport)".into(),
        )))
    }
}

/// Transport from a folder.
#[derive(Debug, Clone)]
pub struct DirTransport {
    fetcher: DirFetcher,
    auth: NoAuthHttp,
}

impl DirTransport {
    /// Transport for `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            fetcher: DirFetcher::new(root),
            auth: NoAuthHttp,
        }
    }

    /// Requests so far.
    pub fn request_count(&self) -> usize {
        self.fetcher.request_count()
    }

    /// Requests so far to paths with this prefix (e.g. `/fsip/chunks/`).
    pub fn requests_with_prefix(&self, prefix: &str) -> usize {
        self.fetcher.requests_with_prefix(prefix)
    }

    /// "Not modified" answers (304) so far.
    pub fn not_modified_count(&self) -> usize {
        self.fetcher.not_modified_count()
    }

    /// Fixed answer for a path (see [`DirFetcher::set_status`]).
    pub fn set_status(&self, path: &str, status: Option<u16>) {
        self.fetcher.set_status(path, status);
    }

    /// Fetcher with simulated errors and counters (download tests).
    pub fn dir_fetcher(&self) -> &DirFetcher {
        &self.fetcher
    }

    /// Server unreachable (see [`DirFetcher::set_offline`]).
    pub fn set_offline(&self, on: bool) {
        self.fetcher.set_offline(on);
    }
}

impl Transport for DirTransport {
    type F = DirFetcher;
    type A = NoAuthHttp;

    fn fetcher(&self, _zone: Zone) -> Result<DirFetcher> {
        Ok(self.fetcher.clone())
    }

    fn auth_http(&self) -> &NoAuthHttp {
        &self.auth
    }

    fn request(
        &self,
        _zone: Zone,
        req: HttpRequest,
    ) -> impl Future<Output = Result<HttpResponse>> + Send {
        // Static servers have no {me}: everything 404.
        std::future::ready(Ok(HttpResponse {
            status: 404,
            headers: vec![],
            body: format!(
                "{{\"fsip_code\":\"not_found\",\"title\":\"{}\"}}",
                req.method
            )
            .into_bytes(),
        }))
    }

    fn stream(
        &self,
        _zone: Zone,
        url: &str,
        _headers: Vec<(String, String)>,
    ) -> impl Future<Output = Result<ByteStream>> + Send {
        std::future::ready(Err(ClientError::Unsupported(format!("events via {url}"))))
    }
}
