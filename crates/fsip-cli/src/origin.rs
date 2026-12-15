//! Origins for the root file (spec §4): lowercase host name, optionally `:port`.

use crate::error::{CliError, Result};

/// Turns `https://Store.Example:8443/path` into `store.example:8443`.
pub fn normalize_origin(input: &str) -> Result<String> {
    let s = input.trim();
    let s = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(s);
    let host_port = s.split('/').next().unwrap_or_default().to_ascii_lowercase();
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h.to_owned(), Some(p.to_owned())),
        _ => (host_port.clone(), None),
    };
    let host_ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    let port_ok = port.as_deref().is_none_or(|p| p.parse::<u16>().is_ok());
    if !host_ok || !port_ok {
        return Err(CliError::Usage(format!(
            "invalid origin {input:?} (expected e.g. store.example or localhost:8080)"
        )));
    }
    Ok(host_port)
}

/// Splits a base URL into host and port (for the origin check).
pub fn host_port_of_url(url: &str) -> Result<(String, Option<u16>)> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(|| CliError::Usage(format!("{url}: expected http(s)://…")))?;
    let hp = normalize_origin(rest)?;
    Ok(match hp.rsplit_once(':') {
        Some((h, p)) => (h.to_owned(), p.parse().ok()),
        None => (hp, None),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes() {
        assert_eq!(
            normalize_origin("https://Store.Example/x").unwrap(),
            "store.example"
        );
        assert_eq!(
            normalize_origin("localhost:8080").unwrap(),
            "localhost:8080"
        );
        assert!(normalize_origin("a b").is_err());
        assert!(normalize_origin("x:99999").is_err());
        assert_eq!(
            host_port_of_url("http://127.0.0.1:8080").unwrap(),
            ("127.0.0.1".into(), Some(8080))
        );
    }
}
