//! Minimal HTTP access (replaceable for tests).

use std::future::Future;

#[cfg(feature = "http")]
use crate::error::AuthError;
use crate::error::Result;

/// Request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// `GET` or `POST`.
    pub method: &'static str,
    /// URL.
    pub url: String,
    /// Headers.
    pub headers: Vec<(String, String)>,
    /// Body (for POST `application/x-www-form-urlencoded`).
    pub form: Option<Vec<(String, String)>>,
    /// JSON body (`application/json`), e.g. for `{me}/orders`.
    pub json: Option<Vec<u8>>,
}

impl HttpRequest {
    /// GET.
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: "GET",
            url: url.into(),
            headers: Vec::new(),
            form: None,
            json: None,
        }
    }

    /// POST with a form.
    pub fn post_form(url: impl Into<String>, form: Vec<(String, String)>) -> Self {
        Self {
            method: "POST",
            url: url.into(),
            headers: Vec::new(),
            form: Some(form),
            json: None,
        }
    }

    /// Appends a header.
    pub fn header(mut self, k: &str, v: impl Into<String>) -> Self {
        self.headers.push((k.to_owned(), v.into()));
        self
    }

    /// Reads a header (case-insensitive).
    pub fn header_value(&self, k: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(k))
            .map(|(_, v)| v.as_str())
    }
}

/// Response.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HttpResponse {
    /// Status.
    pub status: u16,
    /// Headers.
    pub headers: Vec<(String, String)>,
    /// Body.
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// Reads a header (case-insensitive).
    pub fn header(&self, k: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(k))
            .map(|(_, v)| v.as_str())
    }
}

/// HTTP for sign-in. Implementations limit response sizes themselves.
pub trait AuthHttp: Send + Sync {
    /// Sends a request.
    fn send(&self, req: HttpRequest) -> impl Future<Output = Result<HttpResponse>> + Send;
}

/// Maximum size of authorization server responses.
pub const MAX_RESPONSE: usize = 256 * 1024;

/// HTTP via `reqwest` (rustls, no redirects).
#[cfg(feature = "http")]
#[derive(Debug, Clone)]
pub struct ReqwestHttp {
    client: reqwest::Client,
}

#[cfg(feature = "http")]
impl ReqwestHttp {
    /// New client.
    pub fn new() -> Result<Self> {
        let client = reqwest::Client::builder()
            .use_rustls_tls()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| AuthError::Network(e.to_string()))?;
        Ok(Self { client })
    }

    /// With a preconfigured client.
    pub fn with_client(client: reqwest::Client) -> Self {
        Self { client }
    }
}

#[cfg(feature = "http")]
impl AuthHttp for ReqwestHttp {
    fn send(&self, req: HttpRequest) -> impl Future<Output = Result<HttpResponse>> + Send {
        let client = self.client.clone();
        async move {
            let mut b = match req.method {
                "POST" => client.post(&req.url),
                _ => client.get(&req.url),
            };
            for (k, v) in &req.headers {
                b = b.header(k, v);
            }
            if let Some(f) = &req.form {
                let body: String = url::form_urlencoded::Serializer::new(String::new())
                    .extend_pairs(f.iter())
                    .finish();
                b = b
                    .header("Content-Type", "application/x-www-form-urlencoded")
                    .body(body);
            }
            if let Some(j) = &req.json {
                b = b.header("Content-Type", "application/json").body(j.clone());
            }
            let mut resp = b
                .send()
                .await
                .map_err(|e| AuthError::Network(e.to_string()))?;
            let status = resp.status().as_u16();
            let headers = resp
                .headers()
                .iter()
                .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.to_string(), v.to_owned())))
                .collect();
            let mut body = Vec::new();
            while let Some(chunk) = resp
                .chunk()
                .await
                .map_err(|e| AuthError::Network(e.to_string()))?
            {
                if body.len() + chunk.len() > MAX_RESPONSE {
                    return Err(AuthError::InvalidResponse("response too large".into()));
                }
                body.extend_from_slice(&chunk);
            }
            Ok(HttpResponse {
                status,
                headers,
                body,
            })
        }
    }
}
