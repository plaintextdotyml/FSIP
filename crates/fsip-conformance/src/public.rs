//! Public checks: only a server's address, no account.

use fsip_delivery::ServerLocations;
use fsip_inspect::VerifyOptions;
use fsip_protocol::{Envelope, ServerId, ServerManifest};

use crate::{CheckResult, Outcome};

/// Settings.
#[derive(Debug, Clone)]
pub struct PublicConfig {
    /// Base URL, e.g. `https://store.example`.
    pub base_url: String,
    /// Expected server ID from an independent source (otherwise a TOFU notice).
    pub server_id: Option<ServerId>,
    /// Fetch and check every chunk.
    pub check_chunks: bool,
}

type R = Result<Outcome, String>;

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("fsip-conformance/0.1")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())
}

async fn locations(base: &str) -> Result<ServerLocations, String> {
    let resp = client()?
        .get(format!("{base}/.well-known/fsip.json"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    let m: ServerManifest = Envelope::from_slice(&bytes)
        .and_then(|e| e.payload_bytes())
        .map_err(|e| e.to_string())
        .and_then(|p| serde_json::from_slice(&p).map_err(|e| e.to_string()))?;
    Ok(ServerLocations::new(base, &m.endpoints_or_default()))
}

async fn https(base: &str) -> R {
    let u = url::Url::parse(base).map_err(|e| e.to_string())?;
    let local = u
        .host_str()
        .is_some_and(fsip_server::transport::is_loopback_host);
    Ok(match (u.scheme(), local) {
        ("https", _) => Outcome::Pass,
        ("http", true) => Outcome::Skip("http only locally (development mode)".into()),
        _ => Outcome::Fail(format!("{base} does not use HTTPS")),
    })
}

async fn inspector(cfg: &PublicConfig) -> R {
    let fetcher = fsip_delivery::http::ReqwestFetcher::new("fsip-conformance/0.1")
        .map_err(|e| e.to_string())?;
    let rep = fsip_inspect::run(
        &fetcher,
        &cfg.base_url,
        fsip_trust::SystemClock,
        &VerifyOptions {
            expected_server_id: cfg.server_id,
            check_chunks: cfg.check_chunks,
            partial: false,
            known_chunks: None,
        },
    )
    .await
    .map_err(|e| e.to_string())?;
    Ok(match rep.errors.first() {
        None => Outcome::Pass,
        Some(e) => Outcome::Fail(format!("{} errors, first: {e}", rep.errors.len())),
    })
}

async fn me_without_token(loc: &ServerLocations) -> R {
    let resp = client()?
        .get(format!("{}/session", loc.me))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    if status == 404 {
        return Ok(Outcome::Skip("no {me} (purely static server)".into()));
    }
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let body = resp.text().await.unwrap_or_default();
    if status != 401 {
        return Ok(Outcome::Fail(format!("status {status} instead of 401")));
    }
    if !ct.starts_with("application/problem+json") || !body.contains("auth_required") {
        return Ok(Outcome::Fail(format!(
            "401 without problem details with auth_required ({ct})"
        )));
    }
    Ok(Outcome::Pass)
}

async fn no_html(loc: &ServerLocations) -> R {
    for path in ["index.html", "x.js", "x.svg"] {
        let resp = client()?
            .get(format!("{}/{path}", loc.public))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let ct = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        if resp.status().is_success() {
            return Ok(Outcome::Fail(format!("{path} served ({ct})")));
        }
    }
    Ok(Outcome::Pass)
}

async fn traversal(loc: &ServerLocations) -> R {
    for path in [
        "%2e%2e/%2e%2e/etc/passwd",
        "..%2f..%2fCargo.toml",
        ".git/config",
        ".env",
    ] {
        let resp = client()?
            .get(format!("{}/{path}", loc.public))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if resp.status().is_success() {
            return Ok(Outcome::Fail(format!("{path} → {}", resp.status())));
        }
    }
    Ok(Outcome::Pass)
}

async fn caching(base: &str, loc: &ServerLocations) -> R {
    for url in [format!("{base}/.well-known/fsip.json"), loc.timestamp()] {
        let resp = client()?
            .get(&url)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let cc = resp
            .headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        if cc.contains("immutable") {
            return Ok(Outcome::Fail(format!(
                "{url}: mutable file marked immutable ({cc})"
            )));
        }
    }
    Ok(Outcome::Pass)
}

/// Runs all public checks.
pub async fn run(cfg: &PublicConfig) -> Vec<CheckResult> {
    let base = cfg.base_url.trim_end_matches('/').to_owned();
    let mut out = Vec::new();
    let mut push = |name: &'static str, r: R| {
        out.push(CheckResult {
            name,
            outcome: r.unwrap_or_else(Outcome::Fail),
        });
    };
    push("HTTPS", https(&base).await);
    push(
        "trust chain down to chunks (inspector)",
        inspector(cfg).await,
    );
    match locations(&base).await {
        Ok(loc) => {
            push(
                "{me} without token → 401 problem details",
                me_without_token(&loc).await,
            );
            push("no HTML/JS/SVG delivery", no_html(&loc).await);
            push(
                "path rules (traversal, hidden files)",
                traversal(&loc).await,
            );
            push("mutable files not immutable", caching(&base, &loc).await);
        }
        Err(e) => push("server manifest readable", Err(e)),
    }
    out
}
