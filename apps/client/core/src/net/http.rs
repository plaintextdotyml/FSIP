//! HTTPS transport with `reqwest`/rustls. DNS answers are checked per zone against the
//! zone rule (an internet server must not point into the LAN via DNS).

use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fsip_auth::http::{HttpRequest, HttpResponse, ReqwestHttp};
use fsip_delivery::FetchError;
use fsip_delivery::http::ReqwestFetcher;
use fsip_policy::{Policy, Zone};
use fsip_protocol::version::{HEADER_FSIP_CLIENT, HEADER_FSIP_VERSION, SPEC_VERSION};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use tokio::sync::mpsc;

use super::{ByteStream, Transport};
use crate::error::{ClientError, Result};

/// Start of the message when a DNS answer violates the zone rule.
pub const ZONE_RULE_DNS: &str = "Zone rule (DNS):";

/// Maximum size of answers under `{me}`.
pub const MAX_ME_RESPONSE: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
struct ZoneResolver {
    policy: Arc<Policy>,
    from: Zone,
}

impl Resolve for ZoneResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let policy = self.policy.clone();
        let from = self.from;
        Box::pin(async move {
            let host = name.as_str().to_owned();
            let addrs: Vec<SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            let allowed: Vec<SocketAddr> = addrs
                .into_iter()
                .filter(|a| policy.check_resolved_ip(from, &host, a.ip()).is_ok())
                .collect();
            if allowed.is_empty() {
                return Err(format!(
                    "{ZONE_RULE_DNS} {host} points into a network that is not allowed"
                )
                .into());
            }
            let it: Addrs = Box::new(allowed.into_iter());
            Ok(it)
        })
    }
}

/// HTTPS-Transport.
#[derive(Debug)]
pub struct HttpTransport {
    policy: Arc<Policy>,
    client_name: String,
    clients: Mutex<HashMap<Zone, reqwest::Client>>,
    auth: ReqwestHttp,
}

impl HttpTransport {
    /// New transport; `client_name` is sent as `FSIP-Client` (spec §12, statistics only).
    pub fn new(policy: Arc<Policy>, client_name: &str) -> Result<Self> {
        Ok(Self {
            auth: ReqwestHttp::new()?,
            policy,
            client_name: client_name.to_owned(),
            clients: Mutex::new(HashMap::new()),
        })
    }

    fn client(&self, zone: Zone) -> Result<reqwest::Client> {
        let mut map = self
            .clients
            .lock()
            .map_err(|_| ClientError::State("network lock".into()))?;
        if let Some(c) = map.get(&zone) {
            return Ok(c.clone());
        }
        let mut headers = reqwest::header::HeaderMap::new();
        let hv = |s: &str| {
            reqwest::header::HeaderValue::from_str(s).map_err(|e| ClientError::State(e.to_string()))
        };
        headers.insert(HEADER_FSIP_VERSION, hv(SPEC_VERSION)?);
        headers.insert(HEADER_FSIP_CLIENT, hv(&self.client_name)?);
        let c = reqwest::Client::builder()
            .use_rustls_tls()
            .min_tls_version(reqwest::tls::Version::TLS_1_3)
            .https_only(!self.policy.network.allow_http_private)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .default_headers(headers)
            .dns_resolver(Arc::new(ZoneResolver {
                policy: self.policy.clone(),
                from: zone,
            }))
            .build()
            .map_err(|e| ClientError::Fetch(FetchError::Network(e.to_string())))?;
        map.insert(zone, c.clone());
        Ok(c)
    }
}

fn net(e: reqwest::Error) -> ClientError {
    ClientError::Fetch(fsip_delivery::http::network_error(&e))
}

impl Transport for HttpTransport {
    type F = ReqwestFetcher;
    type A = ReqwestHttp;

    fn fetcher(&self, zone: Zone) -> Result<ReqwestFetcher> {
        Ok(ReqwestFetcher::with_client(self.client(zone)?))
    }

    fn auth_http(&self) -> &ReqwestHttp {
        &self.auth
    }

    fn request(
        &self,
        zone: Zone,
        req: HttpRequest,
    ) -> impl Future<Output = Result<HttpResponse>> + Send {
        let client = self.client(zone);
        async move {
            let client = client?;
            let mut b = match req.method {
                "POST" => client.post(&req.url),
                "PUT" => client.put(&req.url),
                "DELETE" => client.delete(&req.url),
                _ => client.get(&req.url),
            };
            for (k, v) in &req.headers {
                b = b.header(k, v);
            }
            if let Some(f) = &req.form {
                b = b.form(f);
            }
            if let Some(j) = &req.json {
                b = b.header("Content-Type", "application/json").body(j.clone());
            }
            let mut resp = b.send().await.map_err(net)?;
            let status = resp.status().as_u16();
            let headers = resp
                .headers()
                .iter()
                .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.to_string(), v.to_owned())))
                .collect();
            let mut body = Vec::new();
            while let Some(c) = resp.chunk().await.map_err(net)? {
                if body.len() + c.len() > MAX_ME_RESPONSE {
                    return Err(ClientError::Fetch(FetchError::TooLarge {
                        limit: MAX_ME_RESPONSE,
                        url: req.url.clone(),
                    }));
                }
                body.extend_from_slice(&c);
            }
            Ok(HttpResponse {
                status,
                headers,
                body,
            })
        }
    }

    fn stream(
        &self,
        zone: Zone,
        url: &str,
        headers: Vec<(String, String)>,
    ) -> impl Future<Output = Result<ByteStream>> + Send {
        let client = self.client(zone);
        let url = url.to_owned();
        async move {
            let client = client?;
            let mut b = client.get(&url).header("Accept", "text/event-stream");
            for (k, v) in &headers {
                b = b.header(k, v);
            }
            let mut resp = b.send().await.map_err(net)?;
            if !resp.status().is_success() {
                return Err(ClientError::Fetch(FetchError::Status {
                    status: resp.status().as_u16(),
                    url,
                }));
            }
            let (tx, rx) = mpsc::channel(16);
            tokio::spawn(async move {
                loop {
                    match resp.chunk().await {
                        Ok(Some(c)) => {
                            if tx.send(Ok(c.to_vec())).await.is_err() {
                                break;
                            }
                        }
                        Ok(None) => break,
                        Err(e) => {
                            let _ = tx.send(Err(FetchError::Network(e.to_string()))).await;
                            break;
                        }
                    }
                }
            });
            Ok(rx)
        }
    }
}
