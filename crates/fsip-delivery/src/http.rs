//! HTTP fetcher based on `reqwest` with rustls (feature `http`).

use std::future::Future;

use fsip_protocol::version::{HEADER_FSIP_CLIENT, HEADER_FSIP_VERSION, SPEC_VERSION};

use crate::fetch::{Conditional, FetchError, Fetcher};

/// Fetcher over HTTPS (TLS via rustls).
///
/// Sends `FSIP-Version` and `FSIP-Client`. The caller enforces the zone rule and
/// "HTTPS only" with `fsip-policy` before fetching.
#[derive(Debug, Clone)]
pub struct ReqwestFetcher {
    client: reqwest::Client,
}

impl ReqwestFetcher {
    /// New fetcher with a client identifier for `FSIP-Client` (e.g. `fsip-cli/0.1`).
    pub fn new(client_name: &str) -> Result<Self, FetchError> {
        let mut headers = reqwest::header::HeaderMap::new();
        let v = |s: &str| {
            reqwest::header::HeaderValue::from_str(s)
                .map_err(|e| FetchError::Network(e.to_string()))
        };
        headers.insert(HEADER_FSIP_VERSION, v(SPEC_VERSION)?);
        headers.insert(HEADER_FSIP_CLIENT, v(client_name)?);
        let client = reqwest::Client::builder()
            .use_rustls_tls()
            .https_only(false)
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| FetchError::Network(e.to_string()))?;
        Ok(Self { client })
    }

    /// With a custom, preconfigured client.
    pub fn with_client(client: reqwest::Client) -> Self {
        Self { client }
    }
}

/// Network error with its cause chain (e.g. "dns error: …"); otherwise only "error
/// sending request" remains and the reason cannot be seen.
pub fn network_error(e: &reqwest::Error) -> FetchError {
    let mut msg = e.to_string();
    let mut src = std::error::Error::source(e);
    while let Some(s) = src {
        let part = s.to_string();
        if !msg.contains(&part) {
            msg.push_str(": ");
            msg.push_str(&part);
        }
        src = s.source();
    }
    FetchError::Network(msg)
}

async fn get(
    client: reqwest::Client,
    url: String,
    max_bytes: usize,
    etag: Option<String>,
) -> Result<Conditional, FetchError> {
    let mut req = client.get(&url);
    if let Some(e) = &etag {
        req = req.header(reqwest::header::IF_NONE_MATCH, e);
    }
    let mut resp = req.send().await.map_err(|e| network_error(&e))?;
    let status = resp.status().as_u16();
    match status {
        304 if etag.is_some() => return Ok(Conditional::NotModified),
        200..=299 => {}
        404 => return Err(FetchError::NotFound(url)),
        403 => return Err(FetchError::Forbidden(url)),
        429 | 503 => {
            let retry_after = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
                        .unwrap_or(0);
                    crate::fetch::parse_retry_after(v, now)
                });
            return Err(FetchError::Busy {
                status,
                url,
                retry_after,
            });
        }
        s => return Err(FetchError::Status { status: s, url }),
    }
    if resp.content_length().is_some_and(|l| l > max_bytes as u64) {
        return Err(FetchError::TooLarge {
            limit: max_bytes,
            url,
        });
    }
    let new_etag = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| network_error(&e))? {
        if out.len() + chunk.len() > max_bytes {
            return Err(FetchError::TooLarge {
                limit: max_bytes,
                url,
            });
        }
        out.extend_from_slice(&chunk);
    }
    Ok(Conditional::Modified {
        bytes: out,
        etag: new_etag,
    })
}

/// GET with `Range: bytes=start-end`. `206` returns exactly the range; a server
/// without range support answers `200` with everything, which is then cut.
async fn get_range(
    client: reqwest::Client,
    url: String,
    max_bytes: usize,
    start: u64,
    len: u64,
) -> Result<Vec<u8>, FetchError> {
    if len == 0 {
        return Ok(Vec::new());
    }
    let end = start.saturating_add(len) - 1;
    let resp = client
        .get(&url)
        .header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
        .send()
        .await
        .map_err(|e| network_error(&e))?;
    let status = resp.status().as_u16();
    if status == 206 {
        let mut resp = resp;
        let mut out = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| network_error(&e))? {
            if out.len() + chunk.len() > max_bytes || out.len() as u64 + chunk.len() as u64 > len {
                return Err(FetchError::TooLarge {
                    limit: max_bytes,
                    url,
                });
            }
            out.extend_from_slice(&chunk);
        }
        return Ok(out);
    }
    if status == 416 {
        return Ok(Vec::new());
    }
    drop(resp);
    match get(client, url.clone(), max_bytes, None).await? {
        Conditional::Modified { bytes, .. } => Ok(crate::fetch::slice_range(bytes, start, len)),
        Conditional::NotModified => Err(FetchError::Status { status: 304, url }),
    }
}

impl Fetcher for ReqwestFetcher {
    fn fetch_range(
        &self,
        url: &str,
        max_bytes: usize,
        start: u64,
        len: u64,
    ) -> impl Future<Output = Result<Vec<u8>, FetchError>> + Send {
        get_range(self.client.clone(), url.to_owned(), max_bytes, start, len)
    }

    fn fetch(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> impl Future<Output = Result<Vec<u8>, FetchError>> + Send {
        let fut = get(self.client.clone(), url.to_owned(), max_bytes, None);
        async move {
            match fut.await? {
                Conditional::Modified { bytes, .. } => Ok(bytes),
                Conditional::NotModified => Err(FetchError::Status {
                    status: 304,
                    url: String::new(),
                }),
            }
        }
    }

    fn fetch_if_none_match(
        &self,
        url: &str,
        max_bytes: usize,
        etag: Option<&str>,
    ) -> impl Future<Output = Result<Conditional, FetchError>> + Send {
        get(
            self.client.clone(),
            url.to_owned(),
            max_bytes,
            etag.map(str::to_owned),
        )
    }
}
