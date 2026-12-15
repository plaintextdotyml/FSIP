//! Fetcher over a local static folder: `https://<origin>/<path>` → `<folder>/<path>`.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use fsip_delivery::{FetchError, Fetcher};

/// Reads files of an output folder as if they were served under `origin`.
#[derive(Debug)]
pub struct DirFetcher {
    origin: String,
    dir: PathBuf,
    requests: AtomicUsize,
}

impl DirFetcher {
    /// New fetcher; `origin` e.g. `https://store.example`.
    pub fn new(origin: &str, dir: &Path) -> Self {
        Self {
            origin: origin.trim_end_matches('/').to_owned(),
            dir: dir.to_path_buf(),
            requests: AtomicUsize::new(0),
        }
    }

    /// Number of fetches (for tests: how much does a sync load?).
    pub fn request_count(&self) -> usize {
        self.requests.load(Ordering::Relaxed)
    }

    fn resolve(&self, url: &str) -> Result<PathBuf, FetchError> {
        let rest = url
            .strip_prefix(&self.origin)
            .and_then(|r| r.strip_prefix('/'))
            .ok_or_else(|| FetchError::Forbidden(format!("{url} is not under {}", self.origin)))?;
        let rest = rest.split('?').next().unwrap_or_default();
        if rest.split('/').any(|s| s.is_empty() || s == "..") {
            return Err(FetchError::Forbidden(url.to_owned()));
        }
        Ok(self.dir.join(rest))
    }
}

impl Fetcher for DirFetcher {
    fn fetch(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> impl Future<Output = Result<Vec<u8>, FetchError>> + Send {
        self.requests.fetch_add(1, Ordering::Relaxed);
        let res = self.resolve(url).and_then(|p| match std::fs::read(&p) {
            Ok(b) if b.len() > max_bytes => Err(FetchError::TooLarge {
                limit: max_bytes,
                url: url.to_owned(),
            }),
            Ok(b) => Ok(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(FetchError::NotFound(url.to_owned()))
            }
            Err(e) => Err(FetchError::Network(e.to_string())),
        });
        std::future::ready(res)
    }
}
