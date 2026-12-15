//! TLS: own certificate from PEM files or ACME; ALPN `h2` and `http/1.1`.

use std::path::Path;
use std::sync::Arc;

use rustls::ServerConfig;
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};

use super::error::RunError;

/// ALPN in order of preference.
pub const ALPN: [&[u8]; 2] = [b"h2", b"http/1.1"];

/// How connections are accepted.
#[derive(Clone)]
pub enum TlsSetup {
    /// Plaintext (TLS at the load balancer or development mode). HTTP/1.1 and h2c.
    Off,
    /// Fixed configuration.
    Static(Arc<ServerConfig>),
    /// ACME: normal connections and TLS-ALPN-01 challenges.
    #[cfg(feature = "acme")]
    Acme {
        /// Normal connections.
        default: Arc<ServerConfig>,
        /// Challenge connections of the certificate authority.
        challenge: Arc<ServerConfig>,
    },
}

impl std::fmt::Debug for TlsSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "TlsSetup::Off",
            Self::Static(_) => "TlsSetup::Static",
            #[cfg(feature = "acme")]
            Self::Acme { .. } => "TlsSetup::Acme",
        })
    }
}

/// `ring` as the crypto provider (as in the rest of the workspace).
pub fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    #[allow(deprecated)]
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Reads the certificate chain and key (with clear errors).
pub fn load_pem(
    cert: &Path,
    key: &Path,
) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), RunError> {
    let certs = CertificateDer::pem_file_iter(cert)
        .and_then(|it| it.collect::<Result<Vec<_>, _>>())
        .map_err(|e| RunError::Tls(format!("{}: {e}", cert.display())))?;
    if certs.is_empty() {
        return Err(RunError::Tls(format!(
            "{}: no certificate (PEM \"BEGIN CERTIFICATE\") found",
            cert.display()
        )));
    }
    let key = PrivateKeyDer::from_pem_file(key).map_err(|e| {
        RunError::Tls(format!(
            "{}: no private key in PEM format ({e})",
            key.display()
        ))
    })?;
    Ok((certs, key))
}

/// Configuration from PEM files.
pub fn from_files(cert: &Path, key: &Path) -> Result<TlsSetup, RunError> {
    let (certs, key) = load_pem(cert, key)?;
    let mut cfg = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| RunError::Tls(e.to_string()))?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| RunError::Tls(format!("certificate and key do not match: {e}")))?;
    cfg.alpn_protocols = ALPN.iter().map(|p| p.to_vec()).collect();
    Ok(TlsSetup::Static(Arc::new(cfg)))
}

/// TLS with client certificates (mTLS) for the admin port: certificate and key from
/// `[tls]` (`mode = "files"`); client certificates must be issued by `ca`.
pub fn with_client_ca(
    cfg: &fsip_server::daemon::DaemonConfig,
    ca: &Path,
) -> Result<TlsSetup, RunError> {
    let (Some(c), Some(k)) = (&cfg.tls.cert_file, &cfg.tls.key_file) else {
        return Err(RunError::Tls(
            "admin.client_ca_file needs [tls] mode = \"files\" with cert_file and key_file".into(),
        ));
    };
    let (certs, key) = load_pem(c, k)?;
    let mut roots = rustls::RootCertStore::empty();
    for cert in CertificateDer::pem_file_iter(ca)
        .and_then(|it| it.collect::<Result<Vec<_>, _>>())
        .map_err(|e| RunError::Tls(format!("{}: {e}", ca.display())))?
    {
        roots
            .add(cert)
            .map_err(|e| RunError::Tls(format!("{}: {e}", ca.display())))?;
    }
    let verifier =
        rustls::server::WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider())
            .build()
            .map_err(|e| RunError::Tls(format!("{}: {e}", ca.display())))?;
    let mut sc = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| RunError::Tls(e.to_string()))?
        .with_client_cert_verifier(verifier)
        .with_single_cert(certs, key)
        .map_err(|e| RunError::Tls(format!("certificate and key do not match: {e}")))?;
    sc.alpn_protocols = ALPN.iter().map(|p| p.to_vec()).collect();
    Ok(TlsSetup::Static(Arc::new(sc)))
}
