//! Transport requirement (server guide §2): a server runs behind HTTPS. Plaintext HTTP exists only in
//! the explicitly chosen development mode and only for addresses of this machine.

/// How the server is reachable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransportMode {
    /// Default: `public_url` MUST be `https://` (TLS terminates here or at the proxy).
    #[default]
    Tls,
    /// Development: `http://` only for `localhost`, `127.0.0.0/8` and `[::1]`.
    /// A loud warning is given at startup (log and standard error).
    Development,
}

/// Transport check errors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    /// Not a valid absolute URL.
    #[error("public_url is not a valid URL: {0}")]
    InvalidUrl(String),
    /// `http://` without development mode.
    #[error(
        "public_url {0} does not use HTTPS. FSIP servers run only behind TLS; for local \
         development explicitly enable development mode (localhost only)"
    )]
    PlainHttp(String),
    /// `http://` to an address outside this machine.
    #[error("development mode allows http only for localhost/127.0.0.1/[::1], not for {0}")]
    NotLoopback(String),
    /// Other scheme.
    #[error("public_url {0}: https only (or http in development mode)")]
    Scheme(String),
}

/// `true` for `localhost`, `*.localhost`, `127.0.0.0/8` and `::1`.
pub fn is_loopback_host(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    if h.eq_ignore_ascii_case("localhost") || h.to_ascii_lowercase().ends_with(".localhost") {
        return true;
    }
    h.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

/// Checks `public_url` against the mode. Returns `true` if working unencrypted
/// (development mode); the caller then warns.
pub fn check_public_url(public_url: &str, mode: TransportMode) -> Result<bool, TransportError> {
    let u = url::Url::parse(public_url)
        .map_err(|_| TransportError::InvalidUrl(public_url.to_owned()))?;
    let host = u
        .host_str()
        .ok_or_else(|| TransportError::InvalidUrl(public_url.to_owned()))?;
    match (u.scheme(), mode) {
        ("https", _) => Ok(false),
        ("http", TransportMode::Tls) => Err(TransportError::PlainHttp(public_url.to_owned())),
        ("http", TransportMode::Development) if is_loopback_host(host) => Ok(true),
        ("http", TransportMode::Development) => Err(TransportError::NotLoopback(host.to_owned())),
        _ => Err(TransportError::Scheme(public_url.to_owned())),
    }
}

/// Loud warning at startup in development mode.
pub fn warn_development(public_url: &str) {
    let msg = format!(
        "DEVELOPMENT MODE: {public_url} without TLS. Only for local tests; \
         never run like this in production."
    );
    tracing::warn!("{msg}");
    eprintln!("WARNING fsip-server: {msg}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_always_http_only_local_in_development_mode() {
        use TransportMode::*;
        assert_eq!(check_public_url("https://store.example", Tls), Ok(false));
        assert!(matches!(
            check_public_url("http://127.0.0.1:8080", Tls),
            Err(TransportError::PlainHttp(_))
        ));
        assert_eq!(
            check_public_url("http://127.0.0.1:8080", Development),
            Ok(true)
        );
        assert_eq!(check_public_url("http://[::1]:1", Development), Ok(true));
        assert_eq!(check_public_url("http://localhost", Development), Ok(true));
        assert!(matches!(
            check_public_url("http://store.example", Development),
            Err(TransportError::NotLoopback(_))
        ));
        assert!(matches!(
            check_public_url("http://10.0.0.1", Development),
            Err(TransportError::NotLoopback(_))
        ));
        assert!(check_public_url("ftp://x", Development).is_err());
        assert!(check_public_url("no url", Tls).is_err());
    }
}
