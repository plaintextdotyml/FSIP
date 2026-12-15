//! `fsip serve`: small static HTTP/1.1 server for local tests.
//!
//! Only `GET`/`HEAD`, no directory listings, no paths with `..`. Sets
//! `Content-Type`, `ETag` (SHA-256 of the content) and `Cache-Control` per spec §3:
//! content-addressed files `immutable`, `timestamp.json` short, the rest moderate.
//! For production the folder belongs behind a real web server with TLS.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use fsip_protocol::Sha256Hash;

use crate::error::{CliError, Result};

/// Response header for a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Headers {
    /// `Content-Type`.
    pub content_type: &'static str,
    /// `Cache-Control`.
    pub cache_control: &'static str,
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Detects image formats by the first bytes (assets have no extension).
fn sniff(data: &[u8]) -> &'static str {
    match data {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "video/mp4",
        [b'%', b'P', b'D', b'F', ..] => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// Headers by path (relative, with `/`) and content.
pub fn headers_for(rel: &str, data: &[u8]) -> Headers {
    let file = rel.rsplit('/').next().unwrap_or(rel);
    let stem = file.strip_suffix(".json").unwrap_or(file);
    let immutable = is_hex64(stem);
    let content_type = if file.ends_with(".json") {
        "application/json"
    } else if rel.contains("/assets/") {
        sniff(data)
    } else {
        "application/octet-stream"
    };
    let cache_control = if immutable {
        "public, max-age=31536000, immutable"
    } else if file == "timestamp.json" {
        "public, max-age=60, must-revalidate"
    } else {
        "public, max-age=300"
    };
    Headers {
        content_type,
        cache_control,
    }
}

/// Resolves a URL path safely below `root`.
fn resolve(root: &Path, url_path: &str) -> Option<PathBuf> {
    let path = url_path.split(['?', '#']).next().unwrap_or_default();
    let rel = path.trim_start_matches('/');
    if rel.is_empty()
        || rel
            .split('/')
            .any(|s| s.is_empty() || s == ".." || s == "." || s.contains('\\'))
    {
        return None;
    }
    Some(root.join(rel))
}

fn respond(stream: &mut TcpStream, root: &Path) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let mut if_none_match = None;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.eq_ignore_ascii_case("if-none-match") {
                if_none_match = Some(v.trim().to_owned());
            }
        }
    }
    let head_only = method == "HEAD";
    if method != "GET" && !head_only {
        return write_status(stream, 405, "Method Not Allowed", &[("Allow", "GET, HEAD")]);
    }
    let Some(path) = resolve(root, target).filter(|p| p.is_file()) else {
        return write_status(stream, 404, "Not Found", &[]);
    };
    let data = std::fs::read(&path)?;
    let rel = target.split('?').next().unwrap_or(target);
    let h = headers_for(rel, &data);
    let etag = format!("\"{}\"", Sha256Hash::of(&data).to_hex());
    if if_none_match.as_deref() == Some(etag.as_str()) {
        return write_status(
            stream,
            304,
            "Not Modified",
            &[("ETag", &etag), ("Cache-Control", h.cache_control)],
        );
    }
    let len = data.len().to_string();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {len}\r\nETag: {etag}\r\nCache-Control: {}\r\nAccess-Control-Allow-Origin: *\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        h.content_type, h.cache_control
    );
    stream.write_all(head.as_bytes())?;
    if !head_only {
        stream.write_all(&data)?;
    }
    stream.flush()
}

fn write_status(
    stream: &mut TcpStream,
    code: u16,
    text: &str,
    extra: &[(&str, &str)],
) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {code} {text}\r\nContent-Length: 0\r\nConnection: close\r\n");
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.flush()
}

/// Serves requests on `listener` until `stop` is set (one thread per connection).
pub fn serve(listener: TcpListener, root: PathBuf, stop: Arc<AtomicBool>) -> Result<()> {
    if !root.is_dir() {
        return Err(CliError::Serve(format!(
            "{} is not a folder",
            root.display()
        )));
    }
    listener
        .set_nonblocking(true)
        .map_err(|e| CliError::Serve(e.to_string()))?;
    let root = Arc::new(root);
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let root = Arc::clone(&root);
                std::thread::spawn(move || {
                    let _ = stream.set_nonblocking(false);
                    let _ = respond(&mut stream, &root);
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(CliError::Serve(e.to_string())),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers() {
        let hex = "a".repeat(64);
        let h = headers_for(&format!("/fsip/pub/items/{hex}.json"), b"{}");
        assert_eq!(h.content_type, "application/json");
        assert!(h.cache_control.contains("immutable"));
        let t = headers_for("/fsip/pub/timestamp.json", b"{}");
        assert!(t.cache_control.contains("max-age=60"));
        let a = headers_for(&format!("/fsip/pub/assets/{hex}"), b"\x89PNG....");
        assert_eq!(a.content_type, "image/png");
        let c = headers_for(&format!("/fsip/chunks/{hex}"), b"x");
        assert_eq!(c.content_type, "application/octet-stream");
        assert!(resolve(Path::new("/x"), "/../etc/passwd").is_none());
        assert!(resolve(Path::new("/x"), "/a//b").is_none());
        assert!(resolve(Path::new("/x"), "/a/b.json?x=1").is_some());
    }
}
