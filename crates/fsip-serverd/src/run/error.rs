//! Errors at startup and during operation, with a clear hint on what to do.

use std::net::SocketAddr;

/// Errors of `fsip-serverd run`.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    /// Configuration or construction.
    #[error("{0}")]
    Config(#[from] fsip_server::daemon::ConfigError),
    /// Port not available.
    #[error("{addr}: {err}{hint}")]
    Bind {
        /// Address.
        addr: SocketAddr,
        /// Error.
        err: std::io::Error,
        /// Hint.
        hint: &'static str,
    },
    /// Certificate or TLS settings.
    #[error("TLS: {0}")]
    Tls(String),
    /// Admin API (`[admin]`).
    #[error("[admin]: {0}")]
    Admin(String),
}

/// Hint for a bind error.
pub fn bind_hint(addr: SocketAddr, err: &std::io::Error) -> &'static str {
    match err.kind() {
        std::io::ErrorKind::PermissionDenied if addr.port() < 1024 => {
            " – ports below 1024 need privileges: set up the service with `fsip-serverd setup` \
             (systemd grants CAP_NET_BIND_SERVICE) or choose a port from 1024"
        }
        std::io::ErrorKind::AddrInUse => {
            " – the port is in use (is fsip-serverd already running, or another web server?)"
        }
        std::io::ErrorKind::AddrNotAvailable => {
            " – this address does not exist on this machine (0.0.0.0 takes all)"
        }
        _ => "",
    }
}

/// Binds a TCP port with a clear error.
pub async fn bind(addr: SocketAddr) -> Result<tokio::net::TcpListener, RunError> {
    tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|err| RunError::Bind {
            addr,
            hint: bind_hint(addr, &err),
            err,
        })
}
