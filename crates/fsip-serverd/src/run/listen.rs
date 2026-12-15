//! Accepting connections: TCP, optionally TLS (file or ACME), then HTTP/1.1
//! or HTTP/2 (via ALPN or h2c in plaintext). Shuts down cleanly: no new
//! connections, running requests may finish for at most `grace`.

use std::convert::Infallible;
use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::extract::ConnectInfo;
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto;
use hyper_util::server::graceful::{GracefulShutdown, Watcher};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tower::ServiceExt;

use super::tls::TlsSetup;

/// Time for the TLS handshake.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Accepts connections until `stop` ends; then waits at most `grace` for
/// running requests.
pub async fn serve(
    listener: TcpListener,
    app: Router,
    tls: TlsSetup,
    stop: impl Future<Output = ()>,
    grace: Duration,
) {
    let graceful = GracefulShutdown::new();
    let builder = auto::Builder::new(TokioExecutor::new());
    tokio::pin!(stop);
    loop {
        tokio::select! {
            res = listener.accept() => {
                let (tcp, peer) = match res {
                    Ok(x) => x,
                    Err(e) => {
                        // E.g. too many open files: wait briefly instead of spinning.
                        tracing::warn!(error = %e, "connection not accepted");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                };
                let _ = tcp.set_nodelay(true);
                let conn = Conn {
                    app: app.clone(),
                    builder: builder.clone(),
                    watcher: graceful.watcher(),
                    peer,
                };
                let tls = tls.clone();
                tokio::spawn(conn.handle(tcp, tls));
            }
            () = &mut stop => break,
        }
    }
    drop(listener);
    let open = graceful.count();
    if tokio::time::timeout(grace, graceful.shutdown())
        .await
        .is_err()
    {
        tracing::warn!(offen = open, "grace period over, closing open connections");
    }
}

struct Conn {
    app: Router,
    builder: auto::Builder<TokioExecutor>,
    watcher: Watcher,
    peer: SocketAddr,
}

impl Conn {
    async fn handle(self, tcp: TcpStream, tls: TlsSetup) {
        match tls {
            TlsSetup::Off => self.http(tcp).await,
            TlsSetup::Static(cfg) => {
                let acceptor = tokio_rustls::TlsAcceptor::from(cfg);
                match tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(tcp)).await {
                    Ok(Ok(s)) => self.http(s).await,
                    Ok(Err(e)) => tracing::debug!(error = %e, "TLS handshake"),
                    Err(_) => tracing::debug!("TLS handshake: timeout"),
                }
            }
            #[cfg(feature = "acme")]
            TlsSetup::Acme { default, challenge } => {
                self.acme(tcp, default, challenge).await;
            }
        }
    }

    #[cfg(feature = "acme")]
    async fn acme(
        self,
        tcp: TcpStream,
        default: std::sync::Arc<rustls::ServerConfig>,
        challenge: std::sync::Arc<rustls::ServerConfig>,
    ) {
        use tokio::io::AsyncWriteExt;
        let start = tokio::time::timeout(
            HANDSHAKE_TIMEOUT,
            tokio_rustls::LazyConfigAcceptor::new(rustls::server::Acceptor::default(), tcp),
        )
        .await;
        let Ok(Ok(start)) = start else {
            return;
        };
        if rustls_acme::is_tls_alpn_challenge(&start.client_hello()) {
            tracing::info!("ACME challenge (tls-alpn-01)");
            if let Ok(mut s) = start.into_stream(challenge).await {
                let _ = s.shutdown().await;
            }
            return;
        }
        match start.into_stream(default).await {
            Ok(s) => self.http(s).await,
            Err(e) => tracing::debug!(error = %e, "TLS handshake"),
        }
    }

    async fn http<IO>(self, io: IO)
    where
        IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let app = self.app;
        let peer = self.peer;
        let svc = hyper::service::service_fn(move |mut req: hyper::Request<Incoming>| {
            req.extensions_mut().insert(ConnectInfo(peer));
            let app = app.clone();
            async move {
                Ok::<_, Infallible>(
                    app.oneshot(req.map(axum::body::Body::new))
                        .await
                        .unwrap_or_else(|e| match e {}),
                )
            }
        });
        let conn = self
            .builder
            .serve_connection_with_upgrades(TokioIo::new(io), svc);
        if let Err(e) = self.watcher.watch(conn.into_owned()).await {
            tracing::debug!(error = %e, "connection closed");
        }
    }
}
