//! SSH connection in Rust (russh): first key exchange and host key
//! ([`open`] → [`Pending`]), then, only after the fingerprint has been checked or
//! confirmed, authentication ([`Pending::login`] → [`Session`]).
//!
//! Algorithms: russh defaults (curve25519/ECDH, Ed25519/ECDSA/RSA-SHA2,
//! ChaCha20-Poly1305/AES-GCM); no external `ssh` program.

pub mod hostkey;
pub mod keys;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::ChannelMsg;
use russh::client::{self, AuthResult, Handle};
use russh::keys::{PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use serde::{Deserialize, Serialize};

use crate::error::{ProvisionError, Result, invalid};
use crate::remote::{Output, Remote};
use crate::secret::Secret;
pub use hostkey::{HostKey, HostKeyStatus};

/// Maximum size of a command's collected output.
const MAX_OUTPUT: usize = 8 * 1024 * 1024;
/// Maximum duration of a command (package installation can take a while).
const EXEC_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Where to connect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// Name or IP address.
    pub host: String,
    /// Port (usually 22).
    pub port: u16,
    /// User.
    pub user: String,
}

impl Target {
    /// Checks the details.
    pub fn check(&self) -> Result<()> {
        let h = self.host.trim();
        if h.is_empty()
            || h.len() > 253
            || !h
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        {
            return Err(invalid("host", "not a host name or IP address"));
        }
        if self.port == 0 {
            return Err(invalid("port", "port 0"));
        }
        crate::shell::check_user(&self.user).map_err(|_| invalid("user", "not a user name"))
    }

    /// Names for `known_hosts` (`host` or `[host]:port`, plus the IP address).
    pub fn known_names(&self, peer: Option<SocketAddr>) -> Vec<String> {
        let host = self
            .host
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']');
        let mut v = vec![hostkey::host_name(host, self.port)];
        if let Some(p) = peer {
            let ip = p.ip().to_string();
            if ip != host {
                v.push(hostkey::host_name(&ip, self.port));
            }
        }
        v
    }
}

/// Authentication.
#[derive(Debug, Clone)]
pub enum Login {
    /// Key from the ssh-agent.
    Agent,
    /// Key file (optionally with a passphrase).
    KeyFile {
        /// Path of the private key.
        path: PathBuf,
        /// Passphrase.
        passphrase: Option<Secret>,
    },
    /// Password.
    Password(Secret),
}

impl Login {
    /// Authenticated with a key (relevant for hardening).
    pub fn is_key(&self) -> bool {
        !matches!(self, Self::Password(_))
    }

    /// Contained secret (for redaction).
    pub fn secret(&self) -> Option<&Secret> {
        match self {
            Self::Password(s) => Some(s),
            Self::KeyFile { passphrase, .. } => passphrase.as_ref(),
            Self::Agent => None,
        }
    }
}

#[derive(Debug, Clone)]
struct Client {
    seen: Arc<Mutex<Option<PublicKey>>>,
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        let k = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(c) => PublicKey::new(c.public_key().clone(), ""),
        };
        if let Ok(mut s) = self.seen.lock() {
            *s = Some(k);
        }
        // Only the key exchange is accepted here. Authentication (and thus
        // sending credentials) happens only after `Pending::login`, i.e. after the
        // fingerprint has been checked or confirmed.
        Ok(true)
    }
}

fn config() -> Arc<client::Config> {
    Arc::new(client::Config {
        inactivity_timeout: Some(Duration::from_secs(20 * 60)),
        keepalive_interval: Some(Duration::from_secs(15)),
        keepalive_max: 4,
        nodelay: true,
        ..client::Config::default()
    })
}

/// Connected, host key known, not yet authenticated.
pub struct Pending {
    handle: Handle<Client>,
    /// Presented host key.
    pub host_key: HostKey,
    /// Address of the server.
    pub peer: SocketAddr,
    /// Target.
    pub target: Target,
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pending")
            .field("target", &self.target)
            .field("host_key", &self.host_key)
            .finish_non_exhaustive()
    }
}

/// Establishes the connection (TCP, key exchange) and returns the host key.
pub async fn open(target: &Target, timeout: Duration) -> Result<Pending> {
    target.check()?;
    let host = target
        .host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned();
    let fail = |detail: String| ProvisionError::Connect {
        host: target.host.clone(),
        port: target.port,
        detail,
    };
    let addrs: Vec<SocketAddr> = tokio::time::timeout(
        timeout,
        tokio::net::lookup_host((host.as_str(), target.port)),
    )
    .await
    .map_err(|_| fail("name lookup timed out".into()))?
    .map_err(|e| fail(format!("name lookup: {e}")))?
    .collect();
    let mut last = String::from("no address");
    for addr in addrs {
        let stream = match tokio::time::timeout(timeout, tokio::net::TcpStream::connect(addr)).await
        {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => {
                last = e.to_string();
                continue;
            }
            Err(_) => {
                last = "connection timed out".into();
                continue;
            }
        };
        let seen = Arc::new(Mutex::new(None));
        let handler = Client { seen: seen.clone() };
        let handle =
            tokio::time::timeout(timeout, client::connect_stream(config(), stream, handler))
                .await
                .map_err(|_| fail("SSH handshake timed out".into()))?
                .map_err(|e| fail(format!("SSH handshake: {e}")))?;
        let key = seen
            .lock()
            .ok()
            .and_then(|s| s.clone())
            .ok_or_else(|| ProvisionError::Ssh("no host key".into()))?;
        return Ok(Pending {
            handle,
            host_key: HostKey::from_key(&key),
            peer: addr,
            target: target.clone(),
        });
    }
    Err(fail(last))
}

fn methods(r: &AuthResult) -> String {
    match r {
        AuthResult::Success => String::new(),
        AuthResult::Failure {
            remaining_methods, ..
        } => {
            let v: Vec<String> = remaining_methods
                .iter()
                .map(|m| String::from(<&str>::from(m)))
                .collect();
            v.join(", ")
        }
    }
}

impl Pending {
    /// Authenticates. Only call this if the host key is known or confirmed.
    pub async fn login(mut self, login: &Login) -> Result<Session> {
        let user = self.target.user.clone();
        let refused = |r: &AuthResult| ProvisionError::AuthFailed {
            user: user.clone(),
            methods: methods(r),
        };
        let ssh = |e: russh::Error| ProvisionError::Ssh(e.to_string());
        match login {
            Login::Password(pw) => {
                let r = self
                    .handle
                    .authenticate_password(user.clone(), pw.expose())
                    .await
                    .map_err(ssh)?;
                if !r.success() {
                    return Err(refused(&r));
                }
            }
            Login::KeyFile { path, passphrase } => {
                let shown = path.display().to_string();
                let key = russh::keys::load_secret_key(
                    path,
                    passphrase
                        .as_ref()
                        .filter(|p| !p.is_empty())
                        .map(Secret::expose),
                )
                .map_err(|e| match e {
                    russh::keys::Error::KeyIsEncrypted => ProvisionError::KeyPassphrase {
                        path: shown.clone(),
                    },
                    other => ProvisionError::KeyFile {
                        path: shown.clone(),
                        detail: other.to_string(),
                    },
                })?;
                let alg = self
                    .handle
                    .best_supported_rsa_hash()
                    .await
                    .map_err(ssh)?
                    .flatten();
                let r = self
                    .handle
                    .authenticate_publickey(
                        user.clone(),
                        PrivateKeyWithHashAlg::new(Arc::new(key), alg),
                    )
                    .await
                    .map_err(ssh)?;
                if !r.success() {
                    return Err(refused(&r));
                }
            }
            Login::Agent => self.agent_login(&user).await?,
        }
        Ok(Session {
            handle: self.handle,
            host_key: self.host_key,
            peer: self.peer,
            target: self.target,
            key_login: login.is_key(),
        })
    }

    #[cfg(unix)]
    async fn agent_login(&mut self, user: &str) -> Result<()> {
        use russh::keys::agent::AgentIdentity;
        let mut agent = russh::keys::agent::client::AgentClient::connect_env()
            .await
            .map_err(|e| ProvisionError::Agent(e.to_string()))?;
        let ids = agent
            .request_identities()
            .await
            .map_err(|e| ProvisionError::Agent(e.to_string()))?;
        if ids.is_empty() {
            return Err(ProvisionError::Agent("the agent holds no keys".into()));
        }
        let alg = self
            .handle
            .best_supported_rsa_hash()
            .await
            .map_err(|e| ProvisionError::Ssh(e.to_string()))?
            .flatten();
        let mut last = String::new();
        for id in ids {
            let AgentIdentity::PublicKey { key, .. } = id else {
                continue;
            };
            match self
                .handle
                .authenticate_publickey_with(user.to_owned(), key, alg, &mut agent)
                .await
            {
                Ok(r) if r.success() => return Ok(()),
                Ok(r) => last = methods(&r),
                Err(e) => last = e.to_string(),
            }
        }
        Err(ProvisionError::AuthFailed {
            user: user.to_owned(),
            methods: last,
        })
    }

    #[cfg(not(unix))]
    async fn agent_login(&mut self, _user: &str) -> Result<()> {
        Err(ProvisionError::Agent(
            "ssh-agent is only supported on Linux and macOS".into(),
        ))
    }

    /// Aborts without authenticating.
    pub async fn close(self) {
        let _ = self
            .handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
    }
}

/// Authenticated connection.
pub struct Session {
    handle: Handle<Client>,
    /// Host key.
    pub host_key: HostKey,
    /// Address of the server.
    pub peer: SocketAddr,
    /// Target.
    pub target: Target,
    /// Authenticated with a key.
    pub key_login: bool,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("target", &self.target)
            .field("peer", &self.peer)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Closes the connection.
    pub async fn close(self) {
        let _ = self
            .handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
    }

    /// Is the connection still open?
    pub fn is_open(&self) -> bool {
        !self.handle.is_closed()
    }

    async fn run(&mut self, command: &str, stdin: &[u8]) -> Result<Output> {
        let ssh = |e: russh::Error| ProvisionError::Ssh(e.to_string());
        let mut ch = self.handle.channel_open_session().await.map_err(ssh)?;
        ch.exec(true, command).await.map_err(ssh)?;
        if !stdin.is_empty() {
            ch.data(stdin).await.map_err(ssh)?;
        }
        ch.eof().await.map_err(ssh)?;
        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut status = None;
        while let Some(msg) = ch.wait().await {
            match msg {
                ChannelMsg::Data { data } => {
                    if out.len() < MAX_OUTPUT {
                        out.extend_from_slice(&data);
                    }
                }
                ChannelMsg::ExtendedData { data, ext: 1 } => {
                    if err.len() < MAX_OUTPUT {
                        err.extend_from_slice(&data);
                    }
                }
                ChannelMsg::ExitStatus { exit_status } => {
                    status = Some(i32::try_from(exit_status).unwrap_or(-1));
                }
                ChannelMsg::ExitSignal { .. } => status = status.or(Some(-1)),
                ChannelMsg::Close => break,
                _ => {}
            }
        }
        Ok(Output {
            status: status.unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out).into_owned(),
            stderr: String::from_utf8_lossy(&err).into_owned(),
        })
    }
}

impl Remote for Session {
    async fn exec(&mut self, command: &str, stdin: &[u8]) -> Result<Output> {
        match tokio::time::timeout(EXEC_TIMEOUT, self.run(command, stdin)).await {
            Ok(r) => r,
            Err(_) => Err(ProvisionError::Timeout {
                what: command.chars().take(60).collect(),
                secs: EXEC_TIMEOUT.as_secs(),
            }),
        }
    }
}

/// Checks that another authentication with the same method works (before disabling
/// password or root login) and that the server has the same host key.
pub async fn probe_login(target: &Target, expected: &HostKey, login: &Login) -> Result<()> {
    let p = open(target, Duration::from_secs(15)).await?;
    if p.host_key.openssh != expected.openssh {
        let presented = p.host_key.fingerprint.clone();
        p.close().await;
        return Err(ProvisionError::HostKeyChanged {
            host: target.host.clone(),
            file: "this session".into(),
            line: 0,
            known: expected.fingerprint.clone(),
            presented,
        });
    }
    let s = p.login(login).await?;
    s.close().await;
    Ok(())
}
