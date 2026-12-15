//! Commands and flags.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::lang::Lang;
use crate::setup::SetupArgs;

/// FSIP server: one program for single servers, multiple instances and Kubernetes.
#[derive(Debug, Parser)]
#[command(name = "fsip-serverd", version, about, long_about = None)]
pub struct Cli {
    /// Configuration file (otherwise `FSIP_SERVERD_CONFIG`; without either, environment variables only).
    #[arg(short, long, global = true, env = "FSIP_SERVERD_CONFIG")]
    pub config: Option<PathBuf>,
    /// Output language (otherwise from `LANG`).
    #[arg(long, global = true, value_enum)]
    pub lang: Option<Lang>,
    /// Command (default: `run`).
    #[command(subcommand)]
    pub cmd: Option<Cmd>,
}

/// Commands.
#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// Start the server (default).
    Run,
    /// Setup wizard: write the configuration, set up the service.
    Setup(Box<SetupArgs>),
    /// Check configuration, keys, store, ports and certificate.
    Check,
    /// Add new keys to an older version's configuration file (with backup,
    /// without changing existing values). `--check`: exit code 10 if something is missing.
    ConfigUpgrade {
        /// Check only.
        #[arg(long)]
        check: bool,
    },
    /// Is the server running? Ready? Service status.
    Status {
        /// Address of the server or ops port (default from the configuration).
        #[arg(long)]
        url: Option<String>,
    },
    /// Precompress the store's JSON files (`.br`, `.zst`); run after every `fsip publish`.
    Precompress {
        /// Directory (default: `static_dir` of the configuration).
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Upload the output of `fsip publish` to the object storage from `[blobs]`.
    #[cfg(feature = "s3")]
    Upload {
        /// Output directory of `fsip publish`.
        dir: PathBuf,
    },
    /// Administration on the server: admin keys, pairing codes for FSIP Studio,
    /// online keys, audit log, emergency rollback.
    Admin {
        /// Action.
        #[command(subcommand)]
        action: crate::admincmd::AdminAction,
    },
    /// Manage the operating system service.
    Service {
        /// Action.
        #[command(subcommand)]
        action: ServiceAction,
    },
    /// Called by the Windows Service Control Manager (do not use directly).
    #[command(hide = true)]
    WindowsService,
}

/// Actions for `service`.
#[derive(Debug, Subcommand)]
pub enum ServiceAction {
    /// Only show the service file.
    Show,
    /// Install and start the service (needs administrator rights).
    Install,
    /// Stop and remove the service (needs administrator rights).
    Uninstall,
}
