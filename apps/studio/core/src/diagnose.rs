//! Diagnosis: Is the store visible from outside the way the server published
//! it? Checks like a client over the public internet (DNS, TLS,
//! `/.well-known/fsip.json`, `{pub}/timestamp.json`) and via `admin@1` (version,
//! storage, recent errors) and compares both.
//!
//! Every finding has a stable ID `<check>.<state>` (text `diag.<id>` and
//! `diag.<id>.fix` in `ui/i18n/en.js`, see [`FINDINGS`]), a level and values for
//! the text. Findings never contain secrets (no keys, no passwords).

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::Duration;

use fsip_admin::proto::{Info, RuntimeStatus};
use fsip_protocol::{Envelope, ServerManifest, Timestamp};
use serde::Serialize;

use crate::Studio;
use crate::error::{Result, StudioError};

/// All findings (for checking the texts with `scripts/check-ui-strings.sh`).
pub const FINDINGS: [&str; 33] = [
    "dns.ok",
    "dns.matches",
    "dns.mismatch",
    "dns.none",
    "tls.ok",
    "tls.expiring",
    "tls.invalid",
    "tls.unreachable",
    "public.ok",
    "public.not_found",
    "public.status",
    "public.invalid",
    "public.wrong_server",
    "timestamp.ok",
    "timestamp.missing",
    "timestamp.expired",
    "admin.ok",
    "admin.unreachable",
    "admin.old",
    "admin.info_failed",
    "storage.ok",
    "storage.not_writable",
    "storage.data_not_writable",
    "storage.not_served",
    "storage.publish_failed",
    "storage.errors",
    "storage.unknown",
    "match.ok",
    "match.not_published",
    "match.missing",
    "match.behind",
    "match.other_server",
    "match.skip",
];

/// Level of a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// OK.
    Ok,
    /// Notice, not an error.
    Info,
    /// Should be fixed.
    Warn,
    /// Prevents clients from seeing the store.
    Error,
}

/// A finding.
#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    /// `<check>.<state>`, e.g. `public.not_found`.
    pub id: &'static str,
    /// Level.
    pub level: Level,
    /// Values for the text.
    pub params: BTreeMap<String, String>,
    /// Technical details (English, no secrets).
    pub detail: Option<String>,
}

impl Finding {
    fn new(id: &'static str, level: Level) -> Self {
        debug_assert!(FINDINGS.contains(&id), "{id}");
        Self {
            id,
            level,
            params: BTreeMap::new(),
            detail: None,
        }
    }

    fn with(mut self, k: &str, v: impl Into<String>) -> Self {
        self.params.insert(k.to_owned(), v.into());
        self
    }

    fn detail(mut self, d: impl Into<String>) -> Self {
        self.detail = Some(d.into());
        self
    }

    /// Check (part before the dot).
    pub fn check(&self) -> &str {
        self.id.split('.').next().unwrap_or(self.id)
    }
}

/// Result of a diagnosis or of the post-publish check.
#[derive(Debug, Clone, Serialize)]
pub struct Diagnosis {
    /// Domain of the store.
    pub domain: String,
    /// Public address (`https://<domain>`).
    pub public_url: String,
    /// Time (RFC 3339, UTC).
    pub time: String,
    /// Reachable from outside and up to date (no finding with level `error`).
    pub online: bool,
    /// Findings in a fixed order.
    pub findings: Vec<Finding>,
}

impl Diagnosis {
    fn new(public_url: &str, findings: Vec<Finding>) -> Self {
        let domain = host_of(public_url);
        Self {
            online: !findings.iter().any(|f| f.level == Level::Error),
            domain,
            public_url: public_url.to_owned(),
            time: fsip_protocol::UtcTime::now_system().to_string(),
            findings,
        }
    }

    /// First finding with level `error`.
    pub fn first_error(&self) -> Option<&Finding> {
        self.findings.iter().find(|f| f.level == Level::Error)
    }
}

/// Output of "Check over SSH…", in sections.
#[derive(Debug, Clone, Serialize)]
pub struct SshReport {
    /// Server.
    pub host: String,
    /// Sections (`check`, `folders`, `config`, `journal`).
    pub sections: Vec<SshSection>,
}

/// A section of [`SshReport`].
#[derive(Debug, Clone, Serialize)]
pub struct SshSection {
    /// Name.
    pub name: String,
    /// Output.
    pub text: String,
}

fn host_of(url: &str) -> String {
    url.trim_start_matches("https://")
        .trim_start_matches("http://")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn split_host_port(authority: &str) -> (String, u16) {
    match authority.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || authority.starts_with('[') => match p.parse() {
            Ok(port) if !h.contains(':') || h.starts_with('[') => {
                (h.trim_matches(['[', ']']).to_owned(), port)
            }
            _ => (authority.trim_matches(['[', ']']).to_owned(), 443),
        },
        _ => (authority.trim_matches(['[', ']']).to_owned(), 443),
    }
}

/// Public HTTPS client like a client of the store (no redirects,
/// with certificate details).
pub fn public_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .tls_info(true)
        .user_agent(concat!("fsip-studio-diagnosis/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| StudioError::new("server", e.to_string()))
}

/// Cause of a fetch error in the diagnosis's words.
fn classify(e: &reqwest::Error) -> (&'static str, String) {
    let mut text = e.to_string();
    let mut src: Option<&dyn std::error::Error> = std::error::Error::source(e);
    while let Some(s) = src {
        text.push_str(": ");
        text.push_str(&s.to_string());
        src = s.source();
    }
    let low = text.to_ascii_lowercase();
    let kind = if low.contains("certificate")
        || low.contains("tls")
        || low.contains("handshake")
        || low.contains("notvalidforname")
        || low.contains("unknownissuer")
    {
        "tls"
    } else if low.contains("dns") || low.contains("failed to lookup") {
        "dns"
    } else {
        "connect"
    };
    (kind, text)
}

/// A public fetch.
struct Fetched {
    status: u16,
    body: Vec<u8>,
    server: Option<String>,
    cert_not_after: Option<i64>,
}

async fn fetch(http: &reqwest::Client, url: &str) -> std::result::Result<Fetched, reqwest::Error> {
    let r = http.get(url).send().await?;
    let status = r.status().as_u16();
    let server = r
        .headers()
        .get(reqwest::header::SERVER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let cert_not_after = r
        .extensions()
        .get::<reqwest::tls::TlsInfo>()
        .and_then(|t| t.peer_certificate())
        .and_then(crate::certinfo::not_after);
    let body = r.bytes().await?.to_vec();
    Ok(Fetched {
        status,
        body,
        server,
        cert_not_after,
    })
}

fn payload<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    let env = Envelope::from_slice(bytes).ok()?;
    serde_json::from_slice(&env.payload_bytes().ok()?).ok()
}

/// What the server published according to `admin@1` (or a just-completed
/// publish).
#[derive(Debug, Clone, Default)]
pub struct Expected {
    /// Server ID of the project.
    pub server_id: String,
    /// Version of `fsip.json` (0 = nothing yet).
    pub manifest: u64,
    /// Version of `timestamp.json`.
    pub timestamp: u64,
    /// `{pub}` relative.
    pub pub_dir: String,
}

/// The public checks (fsip.json, timestamp.json, comparison) and – with
/// `with_tls` – the certificate.
pub async fn public_checks(
    http: &reqwest::Client,
    public_url: &str,
    exp: &Expected,
    with_tls: bool,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let base = public_url.trim_end_matches('/');
    let url = format!("{base}/.well-known/fsip.json");
    let manifest = match fetch(http, &url).await {
        Err(e) => {
            let (kind, text) = classify(&e);
            let f = match kind {
                "tls" => Finding::new("tls.invalid", Level::Error),
                _ => Finding::new("tls.unreachable", Level::Error),
            };
            out.push(
                f.with("url", url.clone())
                    .with("domain", host_of(public_url))
                    .detail(text),
            );
            out.push(Finding::new("match.skip", Level::Info));
            return out;
        }
        Ok(f) => f,
    };
    if with_tls && base.starts_with("https://") {
        let now = fsip_protocol::UtcTime::now_system().unix();
        match manifest.cert_not_after {
            Some(t) => {
                let days = (t - now) / 86_400;
                let until = fsip_protocol::UtcTime::from_unix(t)
                    .map(|u| u.to_string().chars().take(10).collect::<String>())
                    .unwrap_or_default();
                let level = if days < 14 { Level::Warn } else { Level::Ok };
                let id = if days < 14 { "tls.expiring" } else { "tls.ok" };
                out.push(
                    Finding::new(id, level)
                        .with("days", days.to_string())
                        .with("until", until),
                );
            }
            None => out.push(Finding::new("tls.ok", Level::Ok)),
        }
    }
    let server_hdr = manifest.server.clone().unwrap_or_default();
    let m: Option<ServerManifest> = if manifest.status == 200 {
        payload(&manifest.body)
    } else {
        None
    };
    let pub_dir = if exp.pub_dir.is_empty() {
        "fsip/pub"
    } else {
        exp.pub_dir.as_str()
    };
    match (manifest.status, &m) {
        (200, Some(m)) if !exp.server_id.is_empty() && m.id.to_string() != exp.server_id => {
            out.push(
                Finding::new("public.wrong_server", Level::Error)
                    .with("theirs", m.id.to_string())
                    .with("ours", exp.server_id.clone()),
            );
        }
        (200, Some(m)) => {
            out.push(Finding::new("public.ok", Level::Ok).with("version", m.version.to_string()))
        }
        (200, None) => out.push(
            Finding::new("public.invalid", Level::Error)
                .with("url", url.clone())
                .detail(
                    String::from_utf8_lossy(&manifest.body)
                        .chars()
                        .take(200)
                        .collect::<String>(),
                ),
        ),
        (404, _) => out.push(
            Finding::new("public.not_found", Level::Error)
                .with("url", url.clone())
                .with("server", server_hdr.clone()),
        ),
        (s, _) => out.push(
            Finding::new("public.status", Level::Error)
                .with("url", url.clone())
                .with("status", s.to_string())
                .with("server", server_hdr.clone()),
        ),
    }
    // timestamp.json
    let ts_url = format!("{base}/{pub_dir}/timestamp.json");
    let ts: Option<Timestamp> = match fetch(http, &ts_url).await {
        Ok(f) if f.status == 200 => payload(&f.body),
        _ => None,
    };
    match &ts {
        Some(t) if t.expires.unix() < fsip_protocol::UtcTime::now_system().unix() => out.push(
            Finding::new("timestamp.expired", Level::Error).with("expires", t.expires.to_string()),
        ),
        Some(t) => out.push(
            Finding::new("timestamp.ok", Level::Ok)
                .with("version", t.version.to_string())
                .with("expires", t.expires.to_string()),
        ),
        None => out.push(Finding::new("timestamp.missing", Level::Error).with("url", ts_url)),
    }
    // Compare with what the server published.
    let public_v = m.as_ref().map_or(0, |m| m.version);
    let public_ts = ts.as_ref().map_or(0, |t| t.version);
    let f = if exp.manifest == 0 {
        Finding::new("match.not_published", Level::Info)
    } else if m
        .as_ref()
        .is_some_and(|m| !exp.server_id.is_empty() && m.id.to_string() != exp.server_id)
    {
        Finding::new("match.other_server", Level::Error)
    } else if public_v == 0 {
        Finding::new("match.missing", Level::Error)
            .with("server", server_hdr)
            .with("version", exp.manifest.to_string())
    } else if public_v < exp.manifest || public_ts < exp.timestamp {
        Finding::new("match.behind", Level::Error)
            .with("public", format!("{public_v}/{public_ts}"))
            .with("server", format!("{}/{}", exp.manifest, exp.timestamp))
    } else {
        Finding::new("match.ok", Level::Ok).with("version", public_v.to_string())
    };
    out.push(f);
    out
}

/// DNS: addresses of the domain, compared with the server's address (if known).
pub async fn dns_check(domain: &str, server_host: Option<&str>) -> Finding {
    let (host, port) = split_host_port(domain);
    let found = tokio::net::lookup_host((host.clone(), port))
        .await
        .map(Iterator::collect::<Vec<_>>);
    let ips: Vec<IpAddr> = match found {
        Ok(a) => {
            let mut v: Vec<IpAddr> = a.iter().map(std::net::SocketAddr::ip).collect();
            v.sort();
            v.dedup();
            v
        }
        Err(e) => {
            return Finding::new("dns.none", Level::Error)
                .with("domain", host)
                .detail(e.to_string());
        }
    };
    let shown = ips
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let Some(sh) = server_host.filter(|s| !s.is_empty()) else {
        return Finding::new("dns.ok", Level::Ok)
            .with("domain", host)
            .with("ips", shown);
    };
    let server_ips: Vec<IpAddr> = match sh.parse::<IpAddr>() {
        Ok(ip) => vec![ip],
        Err(_) => tokio::net::lookup_host((sh, 22))
            .await
            .map(|a| a.map(|s| s.ip()).collect())
            .unwrap_or_default(),
    };
    let server_shown = server_ips
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    if server_ips.is_empty() {
        return Finding::new("dns.ok", Level::Ok)
            .with("domain", host)
            .with("ips", shown);
    }
    let all_match = ips.iter().all(|ip| server_ips.contains(ip));
    if all_match {
        Finding::new("dns.matches", Level::Ok)
            .with("domain", host)
            .with("ips", shown)
    } else {
        // Only IPv6 differing (the server remembers no IPv6) is still suspicious.
        Finding::new("dns.mismatch", Level::Warn)
            .with("domain", host)
            .with("ips", shown)
            .with("server", server_shown)
    }
}

/// Findings from `GET {admin}/status`.
pub fn admin_findings(status: &RuntimeStatus) -> Vec<Finding> {
    let mut out = vec![Finding::new("admin.ok", Level::Ok).with("version", status.version.clone())];
    let Some(s) = &status.storage else {
        out.push(Finding::new("storage.unknown", Level::Info));
        return out;
    };
    let store = s.store_dir.clone().unwrap_or_default();
    let mut bad = false;
    if s.store_writable == Some(false) {
        bad = true;
        out.push(Finding::new("storage.not_writable", Level::Error).with("path", store.clone()));
    }
    if s.data_writable == Some(false) {
        bad = true;
        out.push(
            Finding::new("storage.data_not_writable", Level::Error)
                .with("path", s.data_dir.clone().unwrap_or_default()),
        );
    }
    if let Some(p) = s.last_publish.as_ref().filter(|p| !p.ok) {
        bad = true;
        out.push(
            Finding::new("storage.publish_failed", Level::Error)
                .with("time", p.time.clone())
                .detail(p.error.clone().unwrap_or_default()),
        );
    }
    let published = s.last_publish.as_ref().is_some_and(|p| p.ok);
    if s.manifest_served == Some(false) && published {
        bad = true;
        out.push(Finding::new("storage.not_served", Level::Error).with("path", store.clone()));
    }
    if let Some(e) = s.errors.last() {
        bad = true;
        out.push(
            Finding::new("storage.errors", Level::Warn)
                .with("count", s.errors.len().to_string())
                .with("time", e.time.clone())
                .detail(e.message.clone()),
        );
    }
    if !bad {
        out.push(
            Finding::new("storage.ok", Level::Ok)
                .with("path", store)
                .with("data", s.data_dir.clone().unwrap_or_default()),
        );
    }
    out
}

fn expected_from(info: &Info, server_id: &str) -> Expected {
    Expected {
        server_id: server_id.to_owned(),
        manifest: info.versions.manifest,
        timestamp: info.versions.timestamp,
        pub_dir: info.pub_dir.clone(),
    }
}

impl Studio {
    /// Tests and demos only: a custom HTTP client for the public
    /// checks (e.g. with a custom CA and fixed address).
    pub fn set_public_http(&self, client: Option<reqwest::Client>) {
        if let Ok(mut c) = self.public_http.lock() {
            *c = client;
        }
    }

    pub(crate) fn public_http(&self) -> Result<reqwest::Client> {
        if let Some(c) = self.public_http.lock().ok().and_then(|c| c.clone()) {
            return Ok(c);
        }
        public_client()
    }

    /// Public address of the store: from `admin@1`, otherwise from the pairing,
    /// otherwise from the root's origin.
    async fn public_url_guess(&self) -> Result<String> {
        self.with(|o| {
            let origin =
                o.p.latest_root()
                    .ok()
                    .and_then(|(_, _, r)| r.origins.first().cloned())
                    .unwrap_or_default();
            let link = o.meta.server.as_ref().map(|l| host_of(&l.url));
            let host = link.filter(|h| !h.is_empty() && !h.starts_with("127.") && h != "localhost");
            let d = host.unwrap_or(origin);
            Ok(if d.starts_with("http") {
                d
            } else {
                format!("https://{d}")
            })
        })
        .await
    }

    /// After publishing: check from outside like a client whether exactly this state
    /// is visible.
    pub async fn verify_online(
        &self,
        report: &fsip_admin::proto::PublishReport,
    ) -> Result<Diagnosis> {
        let (p, _, _, _) = self.snapshot().await?;
        let server_id = p.server_id()?.to_string();
        let client = self.client().await?;
        let info = client.info().await?;
        let exp = Expected {
            server_id,
            manifest: report.versions.manifest,
            timestamp: report.versions.timestamp,
            pub_dir: info.pub_dir.clone(),
        };
        let http = self.public_http()?;
        let findings = public_checks(&http, &info.public_url, &exp, false).await;
        Ok(Diagnosis::new(&info.public_url, findings))
    }

    /// "Run diagnosis": DNS, certificate, public files, `admin@1` with storage,
    /// comparison.
    pub async fn diagnose(&self) -> Result<Diagnosis> {
        let (p, _, meta, _) = self.snapshot().await?;
        let server_id = p.server_id()?.to_string();
        let mut findings = Vec::new();
        // admin@1 first: returns the public address and the published state.
        let mut admin_part = Vec::new();
        let (info, status) = match self.client().await {
            Ok(c) => (
                c.info().await.map_err(StudioError::from),
                Some(c.status().await),
            ),
            Err(e) => (Err(e), None),
        };
        match &status {
            Some(Ok(s)) => admin_part.extend(admin_findings(s)),
            Some(Err(fsip_admin::client::ClientError::Status { status: 404, .. })) => {
                admin_part.push(Finding::new("admin.old", Level::Warn));
            }
            Some(Err(e)) => admin_part.push(
                Finding::new("admin.unreachable", Level::Error)
                    .with(
                        "url",
                        meta.server
                            .as_ref()
                            .map(|l| l.url.clone())
                            .unwrap_or_default(),
                    )
                    .detail(e.to_string()),
            ),
            None => {}
        }
        if let Err(e) = &info {
            let reached = matches!(status, Some(Ok(_)));
            let f = if reached {
                Finding::new("admin.info_failed", Level::Error)
            } else {
                Finding::new("admin.unreachable", Level::Error).with(
                    "url",
                    meta.server
                        .as_ref()
                        .map(|l| l.url.clone())
                        .unwrap_or_default(),
                )
            };
            if !admin_part.iter().any(|f| f.id == "admin.unreachable") {
                admin_part.push(f.detail(e.message.clone()));
            }
        }
        let public_url = match &info {
            Ok(info) => info.public_url.clone(),
            Err(_) => self.public_url_guess().await?,
        };
        let domain = host_of(&public_url);
        let ssh_host = meta.ssh.as_ref().map(|m| m.host.clone());
        findings.push(dns_check(&domain, ssh_host.as_deref()).await);
        let exp = match &info {
            Ok(info) => expected_from(info, &server_id),
            Err(_) => Expected {
                server_id: server_id.clone(),
                ..Expected::default()
            },
        };
        let http = self.public_http()?;
        let mut public = public_checks(&http, &public_url, &exp, true).await;
        if info.is_err() {
            for f in &mut public {
                if f.check() == "match" {
                    *f = Finding::new("match.skip", Level::Info);
                }
            }
        }
        // Order: DNS, TLS, public, timestamp, admin, storage, comparison.
        let (tls, rest): (Vec<_>, Vec<_>) = public.into_iter().partition(|f| f.check() == "tls");
        let (matching, rest): (Vec<_>, Vec<_>) =
            rest.into_iter().partition(|f| f.check() == "match");
        findings.extend(tls);
        findings.extend(rest);
        findings.extend(admin_part);
        findings.extend(matching);
        Ok(Diagnosis::new(&public_url, findings))
    }

    /// Only `GET {admin}/status` (also works if `info` fails, e.g. because
    /// published files are unreadable).
    pub async fn runtime_status(&self) -> Result<RuntimeStatus> {
        Ok(self.client().await?.status().await?)
    }

    /// "Check over SSH…": needs a signed-in session of the wizard
    /// ([`Studio::setup_connect`] and [`Studio::setup_trust`]); runs only read-only
    /// commands and ends the session afterwards (credentials are discarded).
    pub async fn diagnose_ssh(&self) -> Result<SshReport> {
        let r = self.setup_diagnose_script().await;
        self.setup_cancel().await;
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_address() {
        assert_eq!(host_of("https://store.example.de/x"), "store.example.de");
        assert_eq!(
            split_host_port("store.example.de"),
            ("store.example.de".into(), 443)
        );
        assert_eq!(
            split_host_port("store.example.de:8443"),
            ("store.example.de".into(), 8443)
        );
        assert_eq!(split_host_port("[::1]:8443"), ("::1".into(), 8443));
    }

    #[test]
    fn storage_findings() {
        let mut s = RuntimeStatus {
            version: "0.1.0".into(),
            ..Default::default()
        };
        let f = admin_findings(&s);
        assert_eq!(f[1].id, "storage.unknown");
        s.storage = Some(fsip_admin::proto::StorageStatus {
            kind: "dir".into(),
            store_dir: Some("/var/lib/fsip/public".into()),
            store_writable: Some(false),
            manifest_served: Some(false),
            last_publish: Some(fsip_admin::proto::PublishEvent {
                time: "t".into(),
                ok: true,
                snapshot: 1,
                error: None,
            }),
            ..Default::default()
        });
        let ids: Vec<&str> = admin_findings(&s).iter().map(|f| f.id).collect();
        assert_eq!(
            ids,
            ["admin.ok", "storage.not_writable", "storage.not_served"]
        );
    }

    #[test]
    fn all_ids_have_texts() {
        let en = include_str!("../../ui/i18n/en.js");
        for id in FINDINGS {
            assert!(en.contains(&format!("\"diag.{id}\":")), "diag.{id}");
            assert!(en.contains(&format!("\"diag.{id}.fix\":")), "diag.{id}.fix");
        }
    }
}
