//! Errors for the UI: stable `code` (text `err.<code>` and `err.<code>.fix`
//! in `ui/i18n/en.js`), English `message` as fallback and "Technical details",
//! `params` for the text.

use std::collections::BTreeMap;

use serde::Serialize;

/// Studio error.
#[derive(Debug, Clone, Serialize, thiserror::Error)]
#[error("{code}: {message}")]
pub struct StudioError {
    /// Stable code.
    pub code: &'static str,
    /// English message (fallback, details).
    pub message: String,
    /// Values for the text.
    pub params: BTreeMap<String, String>,
}

/// All codes (for checking the texts).
pub const CODES: [&str; 47] = [
    "no_project",
    "locked",
    "passphrase",
    "invalid",
    "exists",
    "io",
    "io_not_found",
    "io_permission",
    "io_full",
    "folder_not_found",
    "not_found",
    "no_server",
    "server",
    "server_auth",
    "server_id_mismatch",
    "root_keys_missing",
    "rejected",
    "busy",
    "setup_connect",
    "setup_ssh",
    "setup_host_key_changed",
    "setup_host_key_not_confirmed",
    "setup_auth",
    "setup_key_file",
    "setup_key_passphrase",
    "setup_agent",
    "setup_sudo_password",
    "setup_sudo_denied",
    "setup_step",
    "setup_timeout",
    "setup_survey",
    "setup_no_artifact",
    "setup_integrity",
    "setup_blocked",
    "setup_io",
    "setup_invalid",
    "setup_no_session",
    "setup_verify",
    "build_dmg",
    "build_installer",
    "build_archive",
    "build_archive_unsafe",
    "build_archive_too_large",
    "high_risk_locked",
    "profiles",
    "needs_server",
    "duties_required",
];

impl StudioError {
    /// New error.
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            params: BTreeMap::new(),
        }
    }

    /// With a value for the text.
    pub fn with(mut self, k: &str, v: impl Into<String>) -> Self {
        self.params.insert(k.to_owned(), v.into());
        self
    }
}

/// Result.
pub type Result<T> = std::result::Result<T, StudioError>;

impl From<fsip_cli::CliError> for StudioError {
    fn from(e: fsip_cli::CliError) -> Self {
        use fsip_cli::CliError as C;
        match &e {
            C::Key(m)
                if m.contains("passphrase")
                    || m.contains("Passphrase")
                    || m.contains("decrypt") =>
            {
                Self::new("passphrase", e.to_string())
            }
            C::Key(m) if m.contains("root key") => Self::new("root_keys_missing", e.to_string()),
            C::Io { path, source } => crate::paths::io_error(source, Some(path)),
            C::IoPlain(source) => crate::paths::io_error(source, None),
            C::Usage(_) | C::Consistency(_) => Self::new("invalid", e.to_string()),
            C::NotAProject(p) => {
                Self::new("not_found", e.to_string()).with("path", p.display().to_string())
            }
            C::Admin(a) => Self::from(clone_client(a)),
            _ => Self::new("invalid", e.to_string()),
        }
    }
}

fn clone_client(e: &fsip_admin::client::ClientError) -> fsip_admin::client::ClientError {
    use fsip_admin::client::ClientError as E;
    match e {
        E::Http(m) => E::Http(m.clone()),
        E::Status {
            status,
            code,
            detail,
        } => E::Status {
            status: *status,
            code: code.clone(),
            detail: detail.clone(),
        },
        E::Io { path, err } => E::Protocol(format!("{}: {err}", path.display())),
        E::Protocol(m) => E::Protocol(m.clone()),
    }
}

impl From<fsip_admin::client::ClientError> for StudioError {
    fn from(e: fsip_admin::client::ClientError) -> Self {
        use fsip_admin::client::ClientError as E;
        match &e {
            E::Status { status: 401, .. } => Self::new("server_auth", e.to_string()),
            E::Status {
                status: 409, code, ..
            } if code == "publish_in_progress" => Self::new("busy", e.to_string()),
            E::Status {
                status,
                code,
                detail,
            } if *status < 500 => Self::new("rejected", e.to_string())
                .with("code", code.clone())
                .with("detail", detail.clone()),
            E::Status { .. } | E::Http(_) => Self::new("server", e.to_string()),
            _ => Self::new("server", e.to_string()),
        }
    }
}

impl From<std::io::Error> for StudioError {
    fn from(e: std::io::Error) -> Self {
        crate::paths::io_error(&e, None)
    }
}

impl From<fsip_protocol::ProtocolError> for StudioError {
    fn from(e: fsip_protocol::ProtocolError) -> Self {
        Self::new("invalid", e.to_string())
    }
}

impl From<fsip_keyfile::KeyfileError> for StudioError {
    fn from(e: fsip_keyfile::KeyfileError) -> Self {
        Self::new("passphrase", e.to_string())
    }
}

/// Invalid input.
pub fn invalid(m: impl Into<String>) -> StudioError {
    StudioError::new("invalid", m)
}
