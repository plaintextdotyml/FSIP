//! Automatic certificates via ACME (Let's Encrypt) with the
//! `tls-alpn-01` challenge: port 443 must be reachable from the internet, port 80 need not be.
//! Account and certificates live in `acme_cache_dir` and survive restarts;
//! renewal happens in time during operation.

use std::path::PathBuf;
use std::sync::Arc;

use fsip_server::daemon::DaemonConfig;
use futures_util::StreamExt;
use rustls::ServerConfig;
use rustls_acme::AcmeConfig;
use rustls_acme::caches::DirCache;

use super::error::RunError;
use super::tls::{ALPN, TlsSetup, provider};

/// Domains: from `[tls] acme_domains` or the host of `public_url`.
pub fn domains(cfg: &DaemonConfig) -> Result<Vec<String>, RunError> {
    if !cfg.tls.acme_domains.is_empty() {
        return Ok(cfg.tls.acme_domains.clone());
    }
    let url =
        url::Url::parse(&cfg.public_url).map_err(|e| RunError::Tls(format!("public_url: {e}")))?;
    match url.host() {
        Some(url::Host::Domain(d)) if d.contains('.') => Ok(vec![d.to_owned()]),
        _ => Err(RunError::Tls(
            "ACME needs a real domain name in public_url (no IP, no localhost)".into(),
        )),
    }
}

/// Storage for account and certificates.
pub fn cache_dir(cfg: &DaemonConfig) -> PathBuf {
    cfg.tls.acme_cache_dir.clone().unwrap_or_else(|| {
        std::path::Path::new(&cfg.database)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("acme"), |p| p.join("acme"))
    })
}

/// Starts certificate management (keeps running in the background).
pub fn start(cfg: &DaemonConfig) -> Result<TlsSetup, RunError> {
    let domains = domains(cfg)?;
    let dir = cache_dir(cfg);
    std::fs::create_dir_all(&dir).map_err(|e| RunError::Tls(format!("{}: {e}", dir.display())))?;
    let mut state = AcmeConfig::new_with_provider(domains.clone(), provider())
        .contact(cfg.tls.acme_email.iter().map(|e| format!("mailto:{e}")))
        .cache(DirCache::new(dir))
        .directory_lets_encrypt(!cfg.tls.acme_staging)
        .state();
    let challenge = state.challenge_rustls_config_with_provider(provider());
    let mut default = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| RunError::Tls(e.to_string()))?
        .with_no_client_auth()
        .with_cert_resolver(state.resolver());
    default.alpn_protocols = ALPN.iter().map(|p| p.to_vec()).collect();
    tokio::spawn(async move {
        while let Some(ev) = state.next().await {
            match ev {
                Ok(ok) => tracing::info!(ereignis = ?ok, "ACME"),
                Err(err) => tracing::error!(fehler = ?err, "ACME: Zertifikat noch nicht erhalten \
                    (Domain zeigt auf diesen Rechner? Port 443 offen?)"),
            }
        }
    });
    tracing::info!(domains = ?domains, staging = cfg.tls.acme_staging, "ACME active");
    Ok(TlsSetup::Acme {
        default: Arc::new(default),
        challenge,
    })
}
