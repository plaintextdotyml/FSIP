//! Unique, harmless names for files, services and rules.

use fsip_protocol::{ItemId, ServerId};

/// Prefix of all system objects created by the client.
pub const PREFIX: &str = "fsip-";

/// Only `[a-z0-9-]`; everything else becomes `-`.
pub fn slug(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while out.contains("--") {
        out = out.replace("--", "-");
    }
    out.trim_matches('-').to_owned()
}

/// Base name per server and item: `fsip-<8 hex digits of the server ID>-<item>`.
pub fn base_name(server: &ServerId, item: &ItemId) -> String {
    let hex = server.0.to_hex();
    let short = hex.get(..8).unwrap_or(&hex);
    format!("{PREFIX}{short}-{}", slug(item.as_str()))
}

/// Is this a name we assigned ourselves?
pub fn is_own_name(name: &str) -> bool {
    name.starts_with(PREFIX)
        && name.len() > PREFIX.len()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_')
}

/// Text for XML (plist, MIME packages).
pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// File name from a label (safe for Windows/macOS).
pub fn file_name(label: &str) -> String {
    let s: String = label
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let s = s.trim().trim_matches('.').to_owned();
    if s.is_empty() { "App".into() } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fsip_protocol::Sha256Hash;

    #[test]
    fn names() {
        assert_eq!(slug("de.my-studio.App"), "de-my-studio-app");
        let n = base_name(
            &ServerId(Sha256Hash::from_bytes([0xab; 32])),
            &"de.x".into(),
        );
        assert_eq!(n, "fsip-abababab-de-x");
        assert!(is_own_name(&n));
        assert!(!is_own_name("ssh"));
        assert!(!is_own_name("fsip-../x"));
    }
}
