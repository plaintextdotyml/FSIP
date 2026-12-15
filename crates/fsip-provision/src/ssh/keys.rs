//! Existing SSH keys of this machine (`~/.ssh/id_*`) and the ssh-agent, to
//! offer in the UI. Private keys are only read to detect their type and
//! encryption; they never leave the machine.

use std::path::{Path, PathBuf};

use russh::keys::HashAlg;
use serde::Serialize;

/// A key in `~/.ssh`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalKey {
    /// Path of the private key.
    pub path: String,
    /// Algorithm (`ssh-ed25519` …).
    pub algorithm: String,
    /// `SHA256:…` of the public part (if `.pub` sits next to it).
    pub fingerprint: Option<String>,
    /// Comment from the `.pub` file.
    pub comment: String,
    /// Protected with a passphrase.
    pub encrypted: bool,
}

/// What this machine offers for authentication.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LocalAuth {
    /// Key files.
    pub keys: Vec<LocalKey>,
    /// An ssh-agent is reachable (`SSH_AUTH_SOCK`).
    pub agent: bool,
    /// Number of keys in the agent.
    pub agent_keys: usize,
}

const NAMES: [&str; 4] = ["id_ed25519", "id_ecdsa", "id_rsa", "id_ed25519_sk"];

/// Reads `~/.ssh`: known names first, then other pairs `x` + `x.pub`.
pub fn scan(home: &Path) -> Vec<LocalKey> {
    let dir = home.join(".ssh");
    let mut paths: Vec<PathBuf> = NAMES.iter().map(|n| dir.join(n)).collect();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut more: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "pub"))
            .map(|p| p.with_extension(""))
            .filter(|p| !paths.contains(p))
            .collect();
        more.sort();
        paths.extend(more);
    }
    paths.iter().filter_map(|p| inspect(p)).collect()
}

/// Details of a key file (without passphrase).
pub fn inspect(path: &Path) -> Option<LocalKey> {
    let text = std::fs::read_to_string(path).ok()?;
    if !text.contains("PRIVATE KEY") {
        return None;
    }
    let pub_text = std::fs::read_to_string(path.with_extension(match path.extension() {
        Some(e) => format!("{}.pub", e.to_string_lossy()),
        None => "pub".into(),
    }))
    .ok();
    let public = pub_text
        .as_deref()
        .and_then(|t| russh::keys::PublicKey::from_openssh(t.trim()).ok());
    let (encrypted, algorithm) = match russh::keys::decode_secret_key(&text, None) {
        Ok(k) => (false, k.algorithm().as_str().to_owned()),
        Err(russh::keys::Error::KeyIsEncrypted) => (
            true,
            public
                .as_ref()
                .map(|p| p.algorithm().as_str().to_owned())
                .unwrap_or_default(),
        ),
        Err(_) => return None,
    };
    Some(LocalKey {
        path: path.display().to_string(),
        algorithm,
        fingerprint: public
            .as_ref()
            .map(|p| p.fingerprint(HashAlg::Sha256).to_string()),
        comment: public
            .as_ref()
            .map(|p| p.comment().to_string())
            .unwrap_or_default(),
        encrypted,
    })
}

/// Keys and agent of this machine.
pub async fn local_auth(home: &Path) -> LocalAuth {
    let keys = scan(home);
    let agent_keys = agent_identities().await;
    LocalAuth {
        keys,
        agent: agent_keys.is_some(),
        agent_keys: agent_keys.unwrap_or(0),
    }
}

#[cfg(unix)]
async fn agent_identities() -> Option<usize> {
    std::env::var_os("SSH_AUTH_SOCK")?;
    let mut a = russh::keys::agent::client::AgentClient::connect_env()
        .await
        .ok()?;
    a.request_identities().await.ok().map(|v| v.len())
}

#[cfg(not(unix))]
async fn agent_identities() -> Option<usize> {
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Test key (generated only for tests, registered nowhere).
    pub(crate) const PLAIN: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW\nQyNTUxOQAAACAu+raCss/19lQ9jk2VZ23+x0iJy6gjb//4CP8ND+MUxQAAAJBpYXJXaWFy\nVwAAAAtzc2gtZWQyNTUxOQAAACAu+raCss/19lQ9jk2VZ23+x0iJy6gjb//4CP8ND+MUxQ\nAAAEDPStsshkVZKM18piNgDLplaMonPTSBB9nYw2T1YMLYny76toKyz/X2VD2OTZVnbf7H\nSInLqCNv//gI/w0P4xTFAAAAB3Jvb3RAdm0BAgMEBQY=\n-----END OPENSSH PRIVATE KEY-----\n";
    pub(crate) const PLAIN_PUB: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIC76toKyz/X2VD2OTZVnbf7HSInLqCNv//gI/w0P4xTF";
    const ENCRYPTED: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAACmFlczI1Ni1jdHIAAAAGYmNyeXB0AAAAGAAAABBN3UhWxW\n+qusNIyC6sQW7qAAAAGAAAAAEAAAAzAAAAC3NzaC1lZDI1NTE5AAAAIAJKwueb9+K2NncK\nR/wIo3S6sS4tcA8Wu2thPi1DovxhAAAAkIwIrxDPy5tUR2gJVsaBpiiLZheLEskMz2Z1yU\njR5CTtm0P0AcdSflmbPWEZaM9ZCevM0yfANYUhgKX/CLHuEP97wdznQsZWx6TK+frng4lQ\nYywcktCOJGgz2wbMZFKr/lWHY0kbeKT3KU5gp4wDbpV4YnwmArOaqs0aVYIqEshMOEbFyL\nkNBA0GyVJXcvIytQ==\n-----END OPENSSH PRIVATE KEY-----\n";
    const ENCRYPTED_PUB: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAJKwueb9+K2NncKR/wIo3S6sS4tcA8Wu2thPi1Dovxh enc@test";

    #[test]
    fn finds_keys_and_detects_encryption() {
        let d = tempfile::tempdir().unwrap();
        let ssh = d.path().join(".ssh");
        std::fs::create_dir_all(&ssh).unwrap();
        std::fs::write(ssh.join("id_ed25519"), PLAIN).unwrap();
        std::fs::write(ssh.join("id_ed25519.pub"), PLAIN_PUB).unwrap();
        std::fs::write(ssh.join("deploy"), ENCRYPTED).unwrap();
        std::fs::write(ssh.join("deploy.pub"), ENCRYPTED_PUB).unwrap();
        std::fs::write(ssh.join("config"), "Host *\n").unwrap();
        let found = scan(d.path());
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].algorithm, "ssh-ed25519");
        assert!(!found[0].encrypted);
        assert_eq!(
            found[0].fingerprint.as_deref(),
            Some("SHA256:deFSHi92zFsV4X63K3yF1xUqyVb/VUDBy8kZFjAHqb0")
        );
        assert!(found[1].encrypted);
        assert_eq!(found[1].comment, "enc@test");
        assert_eq!(found[1].algorithm, "ssh-ed25519");
    }
}
