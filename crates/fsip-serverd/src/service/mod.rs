//! Operating system service: systemd (Linux), launchd (macOS), Windows service.
//!
//! The service files are generated as text (testable everywhere); installation happens
//! only on the matching system and only on explicit request.

pub mod launchd;
pub mod systemd;
pub mod windows;
#[cfg(windows)]
pub mod windows_runtime;

use std::path::{Path, PathBuf};
use std::process::Command;

/// Name of the service.
pub const NAME: &str = "fsip-serverd";
/// Label of the launchd service.
pub const LAUNCHD_LABEL: &str = "org.fsip.serverd";

/// Kind of service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Kind {
    /// Linux systemd.
    Systemd,
    /// macOS launchd.
    Launchd,
    /// Windows service.
    Windows,
}

impl Kind {
    /// Matching the running system.
    pub fn current() -> Option<Self> {
        if cfg!(target_os = "linux") {
            Some(Self::Systemd)
        } else if cfg!(target_os = "macos") {
            Some(Self::Launchd)
        } else if cfg!(windows) {
            Some(Self::Windows)
        } else {
            None
        }
    }

    /// Location of the service file (Windows: no file).
    pub fn unit_path(self) -> Option<PathBuf> {
        match self {
            Self::Systemd => Some(PathBuf::from(format!("/etc/systemd/system/{NAME}.service"))),
            Self::Launchd => Some(PathBuf::from(format!(
                "/Library/LaunchDaemons/{LAUNCHD_LABEL}.plist"
            ))),
            Self::Windows => None,
        }
    }
}

/// What the service needs.
#[derive(Debug, Clone)]
pub struct Spec {
    /// Program.
    pub binary: PathBuf,
    /// Configuration file.
    pub config: PathBuf,
    /// Data directory (writable: database, ACME).
    pub data_dir: PathBuf,
    /// Read-only (store directory, configuration, keys).
    pub read_paths: Vec<PathBuf>,
    /// Writable besides the data directory (store directory, if FSIP Studio
    /// writes into it via `admin@1`).
    pub write_paths: Vec<PathBuf>,
    /// User the service runs as.
    pub user: String,
    /// Needs a port below 1024.
    pub low_port: bool,
    /// File with environment variables (e.g. the passphrase), optional.
    pub env_file: Option<PathBuf>,
    /// Seconds the system waits when stopping.
    pub stop_timeout_secs: u64,
}

/// Error during setup.
#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    /// Wrong system.
    #[error("{0:?} services can only be set up on the matching operating system")]
    WrongOs(Kind),
    /// Write.
    #[error("{path}: {err} (run with administrator rights, e.g. sudo)")]
    Io {
        /// Path.
        path: PathBuf,
        /// Error.
        err: std::io::Error,
    },
    /// Command failed.
    #[error("`{cmd}` failed: {out}")]
    Command {
        /// Command.
        cmd: String,
        /// Output.
        out: String,
    },
}

/// Service file as text (Windows: the `sc.exe` commands).
pub fn render(kind: Kind, spec: &Spec) -> String {
    match kind {
        Kind::Systemd => systemd::unit(spec),
        Kind::Launchd => launchd::plist(spec),
        Kind::Windows => windows::script(spec),
    }
}

pub(crate) fn sh(cmd: &str, args: &[&str]) -> Result<String, ServiceError> {
    let out = Command::new(cmd)
        .args(args)
        .output()
        .map_err(|e| ServiceError::Command {
            cmd: format!("{cmd} {}", args.join(" ")),
            out: e.to_string(),
        })?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if out.status.success() {
        Ok(text)
    } else {
        Err(ServiceError::Command {
            cmd: format!("{cmd} {}", args.join(" ")),
            out: text.trim().to_owned(),
        })
    }
}

pub(crate) fn write(path: &Path, text: &str) -> Result<(), ServiceError> {
    std::fs::write(path, text).map_err(|err| ServiceError::Io {
        path: path.to_owned(),
        err,
    })
}

/// Sets up the service and starts it. Returns the executed steps.
pub fn install(kind: Kind, spec: &Spec) -> Result<Vec<String>, ServiceError> {
    if Kind::current() != Some(kind) {
        return Err(ServiceError::WrongOs(kind));
    }
    match kind {
        Kind::Systemd => systemd::install(spec),
        Kind::Launchd => launchd::install(spec),
        Kind::Windows => windows::install(spec),
    }
}

/// Stops and removes the service.
pub fn uninstall(kind: Kind) -> Result<Vec<String>, ServiceError> {
    if Kind::current() != Some(kind) {
        return Err(ServiceError::WrongOs(kind));
    }
    match kind {
        Kind::Systemd => systemd::uninstall(),
        Kind::Launchd => launchd::uninstall(),
        Kind::Windows => windows::uninstall(),
    }
}

/// Service description from an existing configuration (`service install`).
pub fn spec_from_config(
    cfg: &fsip_server::daemon::DaemonConfig,
    config_path: &Path,
    user: &str,
) -> Spec {
    let config = std::fs::canonicalize(config_path).unwrap_or_else(|_| config_path.to_owned());
    let data_dir = Path::new(&cfg.database)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("/var/lib/fsip"), Path::to_path_buf);
    let mut read_paths: Vec<PathBuf> = cfg.static_dir.iter().cloned().collect();
    if let Some(d) = config.parent() {
        read_paths.push(d.to_path_buf());
    }
    let write_paths = match (&cfg.static_dir, cfg.admin.enabled) {
        (Some(d), true) if !d.starts_with(&data_dir) => vec![d.clone()],
        _ => Vec::new(),
    };
    Spec {
        binary: std::env::current_exe().unwrap_or_else(|_| PathBuf::from(NAME)),
        write_paths,
        env_file: config.parent().map(|d| d.join("fsip-serverd.env")),
        config,
        data_dir,
        read_paths,
        user: user.to_owned(),
        low_port: cfg.listen.port() < 1024
            || cfg.tls.redirect_http.is_some_and(|a| a.port() < 1024),
        stop_timeout_secs: cfg.shutdown.drain_secs + cfg.shutdown.grace_secs + 10,
    }
}
