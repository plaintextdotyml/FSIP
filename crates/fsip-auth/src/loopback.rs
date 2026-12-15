//! Redirect via a loopback address (RFC 8252 §7.3).
//!
//! The server listens only on `127.0.0.1` (otherwise `[::1]`) on a free port, accepts
//! exactly one valid redirect at `/callback` and answers with a fixed page
//! containing no data from the request.

use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use crate::error::{AuthError, Result};

const PAGE_OK: &str = "<!doctype html><meta charset=utf-8><title>FSIP</title><p>Sign-in complete. You can close this window.</p>";
const PAGE_ERR: &str = "<!doctype html><meta charset=utf-8><title>FSIP</title><p>Sign-in failed. Please try again in the client.</p>";

/// Listening redirect server.
#[derive(Debug)]
pub struct LoopbackServer {
    listener: TcpListener,
    redirect_uri: String,
}

/// Result of a redirect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Callback {
    /// Authorization code.
    pub code: String,
}

impl LoopbackServer {
    /// Binds to a free port on `127.0.0.1`, otherwise `[::1]`.
    pub async fn bind() -> Result<Self> {
        let listener = match TcpListener::bind("127.0.0.1:0").await {
            Ok(l) => l,
            Err(_) => TcpListener::bind("[::1]:0")
                .await
                .map_err(|e| AuthError::Network(format!("Loopback: {e}")))?,
        };
        let addr = listener
            .local_addr()
            .map_err(|e| AuthError::Network(e.to_string()))?;
        let host = if addr.is_ipv4() {
            "127.0.0.1".to_owned()
        } else {
            "[::1]".to_owned()
        };
        Ok(Self {
            listener,
            redirect_uri: format!("http://{host}:{}/callback", addr.port()),
        })
    }

    /// `redirect_uri` for authorization and token exchange.
    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    /// Waits for the redirect with a matching `state`. Other requests (e.g. favicon)
    /// are rejected and waiting continues.
    pub async fn wait(self, expected_state: &str, timeout: Duration) -> Result<Callback> {
        tokio::time::timeout(timeout, self.accept_loop(expected_state))
            .await
            .map_err(|_| AuthError::Timeout)?
    }

    async fn accept_loop(self, expected_state: &str) -> Result<Callback> {
        loop {
            let (mut sock, _) = self
                .listener
                .accept()
                .await
                .map_err(|e| AuthError::Network(e.to_string()))?;
            let mut buf = vec![0u8; 8192];
            let mut n = 0;
            // Only the request line is needed.
            while n < buf.len() {
                let Ok(Ok(r)) =
                    tokio::time::timeout(Duration::from_secs(5), sock.read(&mut buf[n..])).await
                else {
                    break;
                };
                if r == 0 {
                    break;
                }
                n += r;
                if buf[..n].windows(2).any(|w| w == b"\r\n") {
                    break;
                }
            }
            let line = String::from_utf8_lossy(&buf[..n]);
            let first = line.lines().next().unwrap_or_default().to_owned();
            let outcome = parse_request_line(&first, expected_state);
            let (status, page) = match &outcome {
                Some(Ok(_)) => ("200 OK", PAGE_OK),
                Some(Err(_)) => ("400 Bad Request", PAGE_ERR),
                None => ("404 Not Found", PAGE_ERR),
            };
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: default-src 'none'\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{page}",
                page.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
            match outcome {
                Some(r) => return r,
                None => continue,
            }
        }
    }
}

/// Parses `GET /callback?… HTTP/1.1`. `None` = not the redirect.
pub fn parse_request_line(line: &str, expected_state: &str) -> Option<Result<Callback>> {
    let mut parts = line.split(' ');
    let (method, target) = (parts.next()?, parts.next()?);
    if method != "GET" {
        return None;
    }
    let url = url::Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
    if url.path() != "/callback" {
        return None;
    }
    let get = |k: &str| {
        url.query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.into_owned())
    };
    if get("state").as_deref() != Some(expected_state) {
        return Some(Err(AuthError::Callback("state does not match".into())));
    }
    if let Some(e) = get("error") {
        return Some(Err(AuthError::OAuth {
            error: e,
            description: get("error_description"),
        }));
    }
    Some(match get("code") {
        Some(code) if !code.is_empty() => Ok(Callback { code }),
        _ => Err(AuthError::Callback("code missing".into())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_lines() {
        assert!(parse_request_line("GET /favicon.ico HTTP/1.1", "s").is_none());
        assert!(matches!(
            parse_request_line("GET /callback?code=x&state=t HTTP/1.1", "s"),
            Some(Err(AuthError::Callback(_)))
        ));
        assert!(matches!(
            parse_request_line("GET /callback?error=access_denied&state=s HTTP/1.1", "s"),
            Some(Err(AuthError::OAuth { .. }))
        ));
        assert_eq!(
            parse_request_line("GET /callback?code=abc&state=s HTTP/1.1", "s")
                .unwrap()
                .unwrap(),
            Callback { code: "abc".into() }
        );
    }
}
