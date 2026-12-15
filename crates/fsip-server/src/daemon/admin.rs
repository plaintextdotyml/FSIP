//! `[admin]`: administration interface `admin@1` (spec §14) for FSIP Studio and `fsip push`.
//!
//! ```toml
//! [admin]
//! enabled = true
//! listen = "127.0.0.1:8444"   # own port (recommended); without it: under `path` on the public port
//! # path = "/admin-7f3a"       # only without `listen`; never under /fsip/…
//! allow = ["10.0.0.0/8"]      # optional: only these addresses
//! timestamp_key_file = "/var/lib/fsip/timestamp.key.json"   # the server's online key
//! renew = true                # renew timestamp and area pointers itself (no cron job)
//! ```

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use fsip_trust::KeyPair;
use serde::Deserialize;

use super::{ConfigError, DaemonConfig, invalid, read};
use crate::admin::{Admin, AdminConfig, AdminState};
use crate::app::FsipServer;

/// `[admin]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminSection {
    /// Interface on.
    #[serde(default)]
    pub enabled: bool,
    /// Own port (recommended), e.g. `127.0.0.1:8444` or `0.0.0.0:8444`.
    pub listen: Option<SocketAddr>,
    /// Path on the public port if `listen` is missing (default `/fsip-admin`).
    pub path: Option<String>,
    /// Allowed address ranges (empty = all).
    #[serde(default)]
    pub allow: Vec<String>,
    /// Online key `timestamp` (`fsip-serverd admin keygen`).
    pub timestamp_key_file: Option<PathBuf>,
    /// Online key `snapshot` (optional, renewal only).
    pub snapshot_key_file: Option<PathBuf>,
    /// Renew the timestamp (and snapshot) automatically.
    #[serde(default = "yes")]
    pub renew: bool,
    /// Validity of a timestamp signed by the server in days (1–30, default 1).
    #[serde(default = "one")]
    pub timestamp_days: u32,
    /// Validity of a renewed snapshot root in days (2–60, default 7).
    #[serde(default = "seven")]
    pub snapshot_days: u32,
    /// Largest uploadable file in MiB (1–1024, default 64).
    #[serde(default = "sixty_four")]
    pub max_blob_mib: u64,
    /// mTLS on the admin port: only clients with a certificate from this authority (PEM). In addition
    /// to the signed requests; needs `listen` and `[tls]`.
    pub client_ca_file: Option<PathBuf>,
}

fn yes() -> bool {
    true
}
fn one() -> u32 {
    1
}
fn seven() -> u32 {
    7
}
fn sixty_four() -> u64 {
    64
}

/// Read and write access to the store's files for `admin@1`.
type AdminBlobs = (
    Arc<dyn crate::blob::BlobStore>,
    Arc<dyn crate::admin::BlobWriter>,
);

impl Default for AdminSection {
    fn default() -> Self {
        Self {
            enabled: false,
            listen: None,
            path: None,
            allow: Vec::new(),
            timestamp_key_file: None,
            snapshot_key_file: None,
            renew: true,
            timestamp_days: 1,
            snapshot_days: 7,
            max_blob_mib: 64,
            client_ca_file: None,
        }
    }
}

/// Where the interface is reachable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdminMount {
    /// Own port.
    Listen(SocketAddr),
    /// Path on the public port.
    Path(String),
}

impl AdminSection {
    /// Checks the details.
    pub fn validate(&self, cfg: &DaemonConfig) -> Result<(), ConfigError> {
        if !self.enabled {
            return Ok(());
        }
        if let Some(p) = &self.path {
            let ok = p.starts_with('/')
                && p.len() > 1
                && !p.ends_with('/')
                && p.split('/').skip(1).all(|s| {
                    !s.is_empty()
                        && s.chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                });
            if !ok {
                return Err(invalid(
                    "admin.path: e.g. \"/fsip-admin\" (only a–z, 0–9, -, _)",
                ));
            }
            for base in [
                &cfg.paths.public,
                &cfg.paths.me,
                &cfg.paths.chunks,
                &cfg.paths.webhook,
            ] {
                let b = base.trim_end_matches('/');
                if p == b || p.starts_with(&format!("{b}/")) || b.starts_with(&format!("{p}/")) {
                    return Err(invalid(format!(
                        "admin.path {p} must not be below or above {b} (spec §14)"
                    )));
                }
            }
            if p == "/.well-known" || p.starts_with("/.well-known/") {
                return Err(invalid("admin.path must not be below /.well-known"));
            }
        }
        if self.listen.is_some() && self.path.is_some() {
            return Err(invalid("admin: either listen (own port) or path"));
        }
        if self.listen.is_some_and(|l| l == cfg.listen) {
            return Err(invalid("admin.listen must be a different port than listen"));
        }
        if self.client_ca_file.is_some() && self.listen.is_none() {
            return Err(invalid(
                "admin.client_ca_file needs its own port (admin.listen)",
            ));
        }
        if !(1..=30).contains(&self.timestamp_days) || !(2..=60).contains(&self.snapshot_days) {
            return Err(invalid(
                "admin.timestamp_days 1–30, admin.snapshot_days 2–60",
            ));
        }
        if !(1..=1024).contains(&self.max_blob_mib) {
            return Err(invalid("admin.max_blob_mib 1–1024"));
        }
        if cfg.static_dir.is_none() && cfg.blobs.is_none() {
            return Err(invalid("[admin] needs static_dir or [blobs]"));
        }
        crate::proxy::TrustedProxies::parse(&self.allow)
            .map_err(|e| invalid(format!("admin.allow: {e}")))?;
        Ok(())
    }

    /// Location of the interface.
    pub fn mount(&self) -> AdminMount {
        match self.listen {
            Some(l) => AdminMount::Listen(l),
            None => AdminMount::Path(self.path.clone().unwrap_or_else(|| "/fsip-admin".into())),
        }
    }
}

/// Reads an online key (sealed with the server passphrase, or a hex seed).
pub fn read_online_key(
    path: &std::path::Path,
    role: &str,
    pass: Option<&str>,
) -> Result<KeyPair, ConfigError> {
    let raw = zeroize::Zeroizing::new(read(path)?);
    let seed = fsip_keyfile::read_seed(&raw, role, pass)
        .map_err(|e| invalid(format!("{}: {e}", path.display())))?;
    Ok(KeyPair::from_secret_bytes(&seed))
}

impl DaemonConfig {
    /// Builds the administration if `[admin] enabled = true`.
    pub fn admin_state(
        &self,
        server: &FsipServer,
        pass: Option<&str>,
    ) -> Result<Option<Admin>, ConfigError> {
        self.admin_state_with(server, pass, None)
    }

    /// Like [`Self::admin_state`], with runtime details of the program for
    /// `GET {admin}/status`.
    pub fn admin_state_with(
        &self,
        server: &FsipServer,
        pass: Option<&str>,
        runtime: Option<Arc<dyn crate::admin::RuntimeProbe>>,
    ) -> Result<Option<Admin>, ConfigError> {
        let a = &self.admin;
        if !a.enabled {
            return Ok(None);
        }
        a.validate(self)?;
        let mut cfg = AdminConfig::new(&self.paths.public, &self.paths.chunks);
        cfg.realms_dir = self.effective_profiles().realms.then(|| {
            fsip_protocol::server_manifest::DEFAULT_REALMS
                .trim_matches('/')
                .to_owned()
        });
        cfg.allow = crate::proxy::TrustedProxies::parse(&a.allow)
            .map_err(|e| invalid(format!("admin.allow: {e}")))?;
        cfg.timestamp_key = a
            .timestamp_key_file
            .as_deref()
            .map(|p| read_online_key(p, "timestamp", pass))
            .transpose()?;
        cfg.snapshot_key = a
            .snapshot_key_file
            .as_deref()
            .map(|p| read_online_key(p, "snapshot", pass))
            .transpose()?;
        cfg.renew = a.renew && cfg.timestamp_key.is_some();
        cfg.timestamp_secs = i64::from(a.timestamp_days) * 86_400;
        cfg.snapshot_secs = i64::from(a.snapshot_days) * 86_400;
        cfg.max_blob = a.max_blob_mib * 1024 * 1024;
        cfg.runtime = runtime;
        let abs = |p: &std::path::Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        cfg.store_dir = self.static_dir.as_deref().map(abs);
        cfg.data_dir = std::path::Path::new(&self.database)
            .parent()
            .filter(|_| !self.database.starts_with(':') && !self.database.contains("://"))
            .map(|p| {
                if p.as_os_str().is_empty() {
                    std::path::Path::new(".")
                } else {
                    p
                }
            })
            .map(abs);
        let (read, write) = self.admin_blobs()?;
        Ok(Some(AdminState::new(server.ctx.clone(), cfg, read, write)))
    }

    fn admin_blobs(&self) -> Result<AdminBlobs, ConfigError> {
        if let Some(dir) = &self.static_dir {
            return Ok(crate::admin::blobs::pair(Arc::new(
                crate::admin::DirBlobs::new(dir),
            )));
        }
        #[cfg(feature = "s3")]
        if let Some(b) = &self.blobs {
            return Ok(crate::admin::blobs::pair(b.build(&self.paths.chunks)?));
        }
        Err(invalid("[admin] needs static_dir or [blobs] (feature s3)"))
    }
}
