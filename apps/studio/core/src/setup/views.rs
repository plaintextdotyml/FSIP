//! UI requests and responses. Secrets only come in as
//! [`Secret`] and never go out (no `Serialize` fields with them).

use std::net::IpAddr;

use fsip_provision::assess::{Issue, WebChoice, WebSummary};
use fsip_provision::dns::DnsCheck;
use fsip_provision::plan::{Choices, Plan, Purpose};
use fsip_provision::run::{StepResult, UndoResult};
use fsip_provision::secret::Secret;
use fsip_provision::ssh::HostKeyStatus;
use fsip_provision::survey::{Firewall, Installed};
use serde::{Deserialize, Serialize};

use crate::error::StudioError;
use crate::server::ServerView;

/// How to sign in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    /// ssh-agent.
    Agent,
    /// Key file.
    Key,
    /// Password.
    Password,
}

/// "Connect": address, user, sign-in.
#[derive(Debug, Clone, Deserialize)]
pub struct ConnectRequest {
    /// Server address.
    pub host: String,
    /// SSH-Port.
    #[serde(default = "ssh_port")]
    pub port: u16,
    /// User.
    pub user: String,
    /// Sign-in.
    pub auth: AuthKind,
    /// Key file (with [`AuthKind::Key`]).
    #[serde(default)]
    pub key_path: String,
    /// Passphrase of the key file.
    #[serde(default)]
    pub key_passphrase: Option<Secret>,
    /// Password (with [`AuthKind::Password`]).
    #[serde(default)]
    pub password: Option<Secret>,
    /// sudo password (if not root).
    #[serde(default)]
    pub sudo_password: Option<Secret>,
    /// Purpose (set up, update, remove).
    pub purpose: Purpose,
}

fn ssh_port() -> u16 {
    22
}

/// Host key to check.
#[derive(Debug, Clone, Serialize)]
pub struct HostKeyView {
    /// Address.
    pub host: String,
    /// Port.
    pub port: u16,
    /// User.
    pub user: String,
    /// Algorithm.
    pub algorithm: String,
    /// `SHA256:…`.
    pub fingerprint: String,
    /// Known, unknown (confirm), mismatched (stop).
    pub status: HostKeyStatus,
    /// Address the server answered at.
    pub peer: String,
}

/// Optional hardening: what can be offered.
#[derive(Debug, Clone, Default, Serialize)]
pub struct HardenOptions {
    /// ufw is installed.
    pub firewall: bool,
    /// Ports that would no longer be reachable from outside afterwards (`5432 (postgres)`).
    pub firewall_blocks: Vec<String>,
    /// SSH-Port.
    pub ssh_port: u16,
    /// apt present.
    pub auto_updates: bool,
    /// Automatic updates are already on.
    pub auto_updates_on: bool,
    /// Key-based session and sshd reads `sshd_config.d`.
    pub no_password_login: bool,
    /// Password login is currently allowed.
    pub password_login_on: bool,
    /// Another user with sudo exists and sshd reads `sshd_config.d`.
    pub no_root_login: bool,
    /// Users with sudo.
    pub sudo_users: Vec<String>,
}

/// Bundled program.
#[derive(Debug, Clone, Serialize)]
pub struct ProgramView {
    /// Version.
    pub version: String,
    /// Architecture.
    pub arch: String,
    /// `musl` or `gnu`.
    pub libc: String,
    /// Size.
    pub size: u64,
    /// SHA-256.
    pub sha256: String,
}

/// Survey result, prepared for display.
#[derive(Debug, Clone, Serialize)]
pub struct SurveyView {
    /// Operating system (`Ubuntu 24.04.1 LTS`).
    pub os: String,
    /// Architecture.
    pub arch: String,
    /// Host name.
    pub hostname: String,
    /// Total memory (MB).
    pub memory_mb: u64,
    /// Available (MB).
    pub memory_free_mb: u64,
    /// Free space for program and data (MB).
    pub disk_free_mb: Option<u64>,
    /// systemd present.
    pub systemd: bool,
    /// Running web servers with their domains.
    pub web: Vec<WebSummary>,
    /// Path to HTTPS.
    pub web_choice: Option<WebChoice>,
    /// Firewall.
    pub firewall: Firewall,
    /// SELinux.
    pub selinux: Option<String>,
    /// Already installed FSIP.
    pub installed: Option<Installed>,
    /// Messages.
    pub issues: Vec<Issue>,
    /// Something prevents the setup.
    pub blocked: bool,
    /// Domain suggestion.
    pub suggested_domain: String,
    /// Program that would be uploaded.
    pub program: Option<ProgramView>,
    /// Hardening.
    pub harden: HardenOptions,
    /// Signed-in user.
    pub user: String,
    /// `root` or `sudo`.
    pub privilege: String,
    /// Server addresses (for the DNS record).
    pub addresses: Vec<IpAddr>,
    /// certbot is missing (nginx/Apache) and can be installed.
    pub certbot_missing: bool,
    /// What the session is for.
    pub purpose: Purpose,
}

/// "Show plan": inputs.
#[derive(Debug, Clone, Deserialize)]
pub struct PlanRequest {
    /// Inputs.
    pub choices: Choices,
    /// Name of this computer (for the admin key on the server).
    #[serde(default)]
    pub device: String,
}

/// Result of a run.
#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    /// Everything worked.
    pub ok: bool,
    /// Purpose.
    pub purpose: Purpose,
    /// Steps.
    pub steps: Vec<StepResult>,
    /// Rollback.
    pub undo: Vec<UndoResult>,
    /// Rolled back.
    pub rolled_back: bool,
    /// Error.
    pub error: Option<StudioError>,
    /// Public address.
    pub public_url: String,
    /// Admin API address.
    pub admin_url: String,
    /// Server ID of the store.
    pub server_id: String,
    /// Log file on this computer.
    pub log_path: String,
    /// Configuration locations.
    pub locations: Vec<String>,
    /// Connection via `admin@1` (after setup).
    pub server: Option<ServerView>,
    /// Domain.
    pub domain: String,
    /// Web server entry.
    pub web: Option<WebChoice>,
    /// After an update: reasons to publish the store again (`access`:
    /// access areas or `members`, `feedback`: texts, `profiles`: new profiles in the
    /// server manifest). Empty = nothing to do.
    pub republish: Vec<String>,
}

/// "Server status" via `admin@1`.
#[derive(Debug, Clone, Serialize)]
pub struct StatusView {
    /// Admin API address.
    pub url: String,
    /// Runtime details.
    pub status: fsip_admin::proto::RuntimeStatus,
    /// Server details.
    pub info: fsip_admin::proto::Info,
    /// Version bundled with FSIP Studio (for "Update server program").
    pub bundled_version: Option<String>,
}

/// Plan for the UI.
pub type PlanView = Plan;

/// Result of the DNS check.
pub type DnsView = DnsCheck;
