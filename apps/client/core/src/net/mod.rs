//! Network: every fetch goes through the policy (HTTPS, zone rule, client guide §2.6/§2.7).

pub mod dir;
pub mod http;

use std::future::Future;
use std::sync::Arc;

use fsip_auth::http::{AuthHttp, HttpRequest, HttpResponse};
use fsip_delivery::{Conditional, FetchError, Fetcher};
use fsip_policy::{Policy, Zone};
use tokio::sync::mpsc;

use crate::error::Result;

/// Byte stream of a server-sent events connection.
pub type ByteStream = mpsc::Receiver<std::result::Result<Vec<u8>, FetchError>>;

/// Network access. In production [`http::HttpTransport`], in tests [`dir::DirTransport`].
pub trait Transport: Send + Sync + 'static {
    /// Fetcher for public files.
    type F: Fetcher + Send + Sync + 'static;
    /// HTTP for the authorization server.
    type A: AuthHttp + 'static;

    /// Fetcher for a server in `zone` (DNS answers are checked against the zone rule).
    fn fetcher(&self, zone: Zone) -> Result<Self::F>;

    /// HTTP for sign-in.
    fn auth_http(&self) -> &Self::A;

    /// Request with headers to `{me}` (the caller checks the policy).
    fn request(
        &self,
        zone: Zone,
        req: HttpRequest,
    ) -> impl Future<Output = Result<HttpResponse>> + Send;

    /// Opens an event stream.
    fn stream(
        &self,
        zone: Zone,
        url: &str,
        headers: Vec<(String, String)>,
    ) -> impl Future<Output = Result<ByteStream>> + Send;
}

/// Checks every address against the policy before the inner fetcher sees it.
#[derive(Debug, Clone)]
pub struct PolicyFetcher<F> {
    inner: F,
    policy: Arc<Policy>,
    zone: Zone,
}

impl<F> PolicyFetcher<F> {
    /// New guard for a server from `zone`.
    pub fn new(inner: F, policy: Arc<Policy>, zone: Zone) -> Self {
        Self {
            inner,
            policy,
            zone,
        }
    }

    /// Checks an address: allowed transport and zone rule.
    pub fn check(&self, url: &str) -> std::result::Result<(), FetchError> {
        self.policy
            .check_transport(url)
            .and_then(|_| self.policy.check_reference(self.zone, url))
            .map(|_| ())
            .map_err(|e| FetchError::NotAllowed(e.to_string()))
    }
}

impl<F: Fetcher> Fetcher for PolicyFetcher<F> {
    fn fetch(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> impl Future<Output = std::result::Result<Vec<u8>, FetchError>> + Send {
        let checked = self.check(url);
        let fut = self.inner.fetch(url, max_bytes);
        async move {
            checked?;
            fut.await
        }
    }

    fn fetch_if_none_match(
        &self,
        url: &str,
        max_bytes: usize,
        etag: Option<&str>,
    ) -> impl Future<Output = std::result::Result<Conditional, FetchError>> + Send {
        let checked = self.check(url);
        let fut = self.inner.fetch_if_none_match(url, max_bytes, etag);
        async move {
            checked?;
            fut.await
        }
    }

    fn fetch_range(
        &self,
        url: &str,
        max_bytes: usize,
        start: u64,
        len: u64,
    ) -> impl Future<Output = std::result::Result<Vec<u8>, FetchError>> + Send {
        let checked = self.check(url);
        let fut = self.inner.fetch_range(url, max_bytes, start, len);
        async move {
            checked?;
            fut.await
        }
    }
}
