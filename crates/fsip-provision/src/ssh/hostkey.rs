//! Host keys: fingerprint like OpenSSH (`SHA256:…`) and comparison with
//! `known_hosts` files (including hashed entries `|1|salt|hash`).
//!
//! The result is [`HostKeyStatus`]: known (equal), unknown (show the fingerprint
//! and ask for confirmation) or **different** (hard stop).

use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, Mac};
use russh::keys::{HashAlg, PublicKey};
use serde::Serialize;
use sha1::Sha1;

/// Details of the presented host key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HostKey {
    /// Algorithm (`ssh-ed25519`, `ecdsa-sha2-nistp256`, `rsa-sha2-512` …).
    pub algorithm: String,
    /// `SHA256:…` like `ssh-keygen -lf`.
    pub fingerprint: String,
    /// Public key in OpenSSH format (`ssh-ed25519 AAAA…`).
    pub openssh: String,
}

impl HostKey {
    /// From the server's key.
    pub fn from_key(k: &PublicKey) -> Self {
        Self {
            algorithm: k.algorithm().as_str().to_owned(),
            fingerprint: k.fingerprint(HashAlg::Sha256).to_string(),
            openssh: k
                .to_openssh()
                .map(|s| {
                    // Without a comment: only algorithm and key.
                    s.split_whitespace().take(2).collect::<Vec<_>>().join(" ")
                })
                .unwrap_or_default(),
        }
    }
}

/// Fingerprint of a key in OpenSSH format (`ssh-ed25519 AAAA…`).
pub fn fingerprint_of(openssh: &str) -> Option<String> {
    let k = PublicKey::from_openssh(openssh.trim()).ok()?;
    Some(k.fingerprint(HashAlg::Sha256).to_string())
}

/// State of the host key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HostKeyStatus {
    /// Listed like this in a `known_hosts` file.
    Known {
        /// File.
        file: String,
        /// Line.
        line: usize,
    },
    /// Never seen.
    Unknown,
    /// A **different** key of the same algorithm is known for this address.
    Changed {
        /// File.
        file: String,
        /// Line.
        line: usize,
        /// Fingerprint of the known key.
        known: String,
    },
}

/// An entry of a `known_hosts` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Line (from 1).
    pub line: usize,
    /// Patterns (comma-separated in the original).
    pub patterns: Vec<String>,
    /// Algorithm.
    pub algorithm: String,
    /// Key (Base64).
    pub key_b64: String,
    /// `@revoked`.
    pub revoked: bool,
}

/// Reads a `known_hosts` file (unknown lines are skipped,
/// `@cert-authority` ignored).
pub fn parse_known_hosts(text: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let mut parts = l.split_whitespace();
        let mut first = parts.next().unwrap_or_default();
        let mut revoked = false;
        if first.starts_with('@') {
            if first == "@revoked" {
                revoked = true;
            } else {
                continue;
            }
            first = parts.next().unwrap_or_default();
        }
        let (Some(alg), Some(key)) = (parts.next(), parts.next()) else {
            continue;
        };
        out.push(Entry {
            line: i + 1,
            patterns: first.split(',').map(str::to_owned).collect(),
            algorithm: alg.to_owned(),
            key_b64: key.to_owned(),
            revoked,
        });
    }
    out
}

/// Name under which OpenSSH records the server (`host` or `[host]:port`).
pub fn host_name(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_owned()
    } else {
        format!("[{host}]:{port}")
    }
}

fn hashed_match(pattern: &str, name: &str) -> bool {
    let mut it = pattern.trim_start_matches("|1|").split('|');
    let (Some(salt), Some(hash)) = (it.next(), it.next()) else {
        return false;
    };
    let (Ok(salt), Ok(hash)) = (STANDARD.decode(salt), STANDARD.decode(hash)) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha1>::new_from_slice(&salt) else {
        return false;
    };
    mac.update(name.as_bytes());
    mac.verify_slice(&hash).is_ok()
}

fn wildcard(pattern: &str, name: &str) -> bool {
    // `*` and `?` like OpenSSH (without negation, which only excludes).
    fn m(p: &[u8], n: &[u8]) -> bool {
        match (p.first(), n.first()) {
            (None, None) => true,
            (Some(b'*'), _) => m(&p[1..], n) || (!n.is_empty() && m(p, &n[1..])),
            (Some(b'?'), Some(_)) => m(&p[1..], &n[1..]),
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => m(&p[1..], &n[1..]),
            _ => false,
        }
    }
    m(pattern.as_bytes(), name.as_bytes())
}

/// Does the entry match `name` (`host` or `[host]:port`)?
pub fn matches(e: &Entry, name: &str) -> bool {
    let mut hit = false;
    for p in &e.patterns {
        if let Some(neg) = p.strip_prefix('!') {
            if wildcard(neg, name) {
                return false;
            }
        } else if p.starts_with("|1|") {
            hit |= hashed_match(p, name);
        } else {
            hit |= wildcard(p, name);
        }
    }
    hit
}

/// Checks the presented key against the entries of several files (in this
/// order). A match anywhere counts as known; a different
/// key **of the same algorithm** or a revoked one as different.
pub fn check(names: &[String], presented: &HostKey, files: &[(PathBuf, String)]) -> HostKeyStatus {
    let parts: Vec<&str> = presented.openssh.split_whitespace().collect();
    let (alg, key) = match parts.as_slice() {
        [a, k, ..] => (*a, *k),
        _ => ("", ""),
    };
    let mut changed = None;
    for (path, text) in files {
        for e in parse_known_hosts(text) {
            if !names.iter().any(|n| matches(&e, n)) {
                continue;
            }
            let file = path.display().to_string();
            if e.key_b64 == key {
                if e.revoked {
                    return HostKeyStatus::Changed {
                        file,
                        line: e.line,
                        known: "revoked".into(),
                    };
                }
                return HostKeyStatus::Known { file, line: e.line };
            }
            if e.algorithm == alg && !e.revoked && changed.is_none() {
                let known = fingerprint_of(&format!("{} {}", e.algorithm, e.key_b64))
                    .unwrap_or_else(|| "?".into());
                changed = Some(HostKeyStatus::Changed {
                    file,
                    line: e.line,
                    known,
                });
            }
        }
    }
    changed.unwrap_or(HostKeyStatus::Unknown)
}

/// Reads the files (missing ones are skipped).
pub fn read_files(paths: &[PathBuf]) -> Vec<(PathBuf, String)> {
    paths
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok().map(|t| (p.clone(), t)))
        .collect()
}

/// Usual locations: `~/.ssh/known_hosts` and `~/.ssh/known_hosts2`.
pub fn default_files(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".ssh").join("known_hosts"),
        home.join(".ssh").join("known_hosts2"),
    ]
}

/// Line for an own `known_hosts` file (unhashed name).
pub fn line_for(name: &str, k: &HostKey) -> String {
    format!("{name} {}", k.openssh)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ED: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIC76toKyz/X2VD2OTZVnbf7HSInLqCNv//gI/w0P4xTF";
    const ED2: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILOjDBhoXMoEENxQRCTrw8XMd7bCb65SJwvLMnMJIDUZ";

    fn key(s: &str) -> HostKey {
        HostKey::from_key(&PublicKey::from_openssh(s).unwrap())
    }

    #[test]
    fn fingerprint_like_openssh() {
        let k = key(ED);
        assert!(k.fingerprint.starts_with("SHA256:"));
        // Like `ssh-keygen -lf`.
        assert_eq!(
            k.fingerprint,
            "SHA256:deFSHi92zFsV4X63K3yF1xUqyVb/VUDBy8kZFjAHqb0"
        );
        assert_eq!(k.algorithm, "ssh-ed25519");
        assert_eq!(k.openssh, ED);
    }

    #[test]
    fn known_unknown_mismatch() {
        let names = vec![host_name("203.0.113.7", 22)];
        let file = |t: &str| vec![(PathBuf::from("/h/.ssh/known_hosts"), t.to_owned())];
        let ok = check(
            &names,
            &key(ED),
            &file(&format!("# x\nother {ED2}\n203.0.113.7 {ED}\n")),
        );
        assert_eq!(
            ok,
            HostKeyStatus::Known {
                file: "/h/.ssh/known_hosts".into(),
                line: 3
            }
        );
        assert_eq!(check(&names, &key(ED), &file("")), HostKeyStatus::Unknown);
        let bad = check(&names, &key(ED), &file(&format!("203.0.113.7 {ED2}\n")));
        match bad {
            HostKeyStatus::Changed { line, known, .. } => {
                assert_eq!(line, 1);
                assert_eq!(known, key(ED2).fingerprint);
            }
            other => panic!("{other:?}"),
        }
        // A different algorithm for the same address: no conflict (OpenSSH remembers per algorithm).
        let rsa_line = "203.0.113.7 ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAAAgQC7";
        assert_eq!(
            check(&names, &key(ED), &file(rsa_line)),
            HostKeyStatus::Unknown
        );
        // Withdrawn.
        assert!(matches!(
            check(&names, &key(ED), &file(&format!("@revoked * {ED}"))),
            HostKeyStatus::Changed { .. }
        ));
    }

    #[test]
    fn port_and_pattern() {
        let names = vec![host_name("srv.example.de", 2222)];
        assert_eq!(names[0], "[srv.example.de]:2222");
        let t = format!("[srv.example.de]:2222,198.51.100.1 {ED}\n");
        assert!(matches!(
            check(&names, &key(ED), &[(PathBuf::from("k"), t)]),
            HostKeyStatus::Known { .. }
        ));
        let e = &parse_known_hosts(&format!("*.example.de,!bad.example.de {ED}"))[0];
        assert!(matches(e, "srv.example.de"));
        assert!(!matches(e, "bad.example.de"));
    }

    #[test]
    fn hashed_entries() {
        // `ssh-keygen -H` for "example.org": salt and HMAC-SHA1 of the name.
        let salt = [7u8; 20];
        let mut mac = Hmac::<Sha1>::new_from_slice(&salt).unwrap();
        mac.update(b"example.org");
        let hash = mac.finalize().into_bytes();
        let line = format!(
            "|1|{}|{} {ED}",
            STANDARD.encode(salt),
            STANDARD.encode(hash)
        );
        let e = &parse_known_hosts(&line)[0];
        assert!(matches(e, "example.org"));
        assert!(!matches(e, "example.com"));
    }
}
