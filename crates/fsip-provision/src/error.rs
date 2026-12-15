//! Errors with a stable code (for texts in the UI) and values.

/// Error during setup.
#[derive(Debug, thiserror::Error)]
pub enum ProvisionError {
    /// Server unreachable.
    #[error("cannot reach {host}:{port}: {detail}")]
    Connect {
        /// Address.
        host: String,
        /// Port.
        port: u16,
        /// Cause.
        detail: String,
    },
    /// SSH protocol error or connection dropped.
    #[error("SSH: {0}")]
    Ssh(String),
    /// Host key differs from the known one.
    #[error("host key of {host} differs from {file}:{line} (known {known}, presented {presented})")]
    HostKeyChanged {
        /// Address.
        host: String,
        /// File with the known entry.
        file: String,
        /// Line.
        line: usize,
        /// Known fingerprint.
        known: String,
        /// Presented fingerprint.
        presented: String,
    },
    /// Fingerprint not confirmed.
    #[error("the host key was not confirmed")]
    HostKeyNotConfirmed,
    /// Authentication rejected.
    #[error("sign-in as {user} refused (server offers: {methods})")]
    AuthFailed {
        /// User.
        user: String,
        /// Methods offered by the server.
        methods: String,
    },
    /// Key file unreadable.
    #[error("SSH key {path}: {detail}")]
    KeyFile {
        /// Path.
        path: String,
        /// Cause.
        detail: String,
    },
    /// Key file needs a passphrase.
    #[error("SSH key {path} is protected by a passphrase")]
    KeyPassphrase {
        /// Path.
        path: String,
    },
    /// ssh-agent unavailable or without keys.
    #[error("ssh-agent: {0}")]
    Agent(String),
    /// sudo password wrong or missing.
    #[error("sudo asked for a password that was missing or wrong")]
    SudoPassword,
    /// User may not use sudo.
    #[error("user {user} may not use sudo: {detail}")]
    SudoDenied {
        /// User.
        user: String,
        /// Output.
        detail: String,
    },
    /// A step failed.
    #[error("step {step} failed (exit {code}): {detail}")]
    Step {
        /// Step.
        step: String,
        /// Exit code.
        code: i32,
        /// Last lines of the error output.
        detail: String,
    },
    /// Timeout.
    #[error("no answer within {secs} s: {what}")]
    Timeout {
        /// Was.
        what: String,
        /// Seconds.
        secs: u64,
    },
    /// Survey output not understood.
    #[error("survey: {0}")]
    Survey(String),
    /// No program for the architecture.
    #[error("no fsip-serverd program for {arch}")]
    NoArtifact {
        /// Architecture.
        arch: String,
    },
    /// Checksum on the server does not match.
    #[error("checksum on the server is {got}, expected {expected}")]
    Integrity {
        /// Expected.
        expected: String,
        /// Computed on the server.
        got: String,
    },
    /// Something stands in the way of the setup.
    #[error("cannot continue: {0}")]
    Blocked(String),
    /// Local file.
    #[error("{path}: {detail}")]
    Io {
        /// Path.
        path: String,
        /// Cause.
        detail: String,
    },
    /// Invalid input.
    #[error("{field}: {detail}")]
    Invalid {
        /// Field.
        field: &'static str,
        /// Cause.
        detail: String,
    },
}

/// Result.
pub type Result<T> = std::result::Result<T, ProvisionError>;

impl ProvisionError {
    /// Stable code (`setup_<code>` in the UI).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Connect { .. } => "connect",
            Self::Ssh(_) => "ssh",
            Self::HostKeyChanged { .. } => "host_key_changed",
            Self::HostKeyNotConfirmed => "host_key_not_confirmed",
            Self::AuthFailed { .. } => "auth",
            Self::KeyFile { .. } => "key_file",
            Self::KeyPassphrase { .. } => "key_passphrase",
            Self::Agent(_) => "agent",
            Self::SudoPassword => "sudo_password",
            Self::SudoDenied { .. } => "sudo_denied",
            Self::Step { .. } => "step",
            Self::Timeout { .. } => "timeout",
            Self::Survey(_) => "survey",
            Self::NoArtifact { .. } => "no_artifact",
            Self::Integrity { .. } => "integrity",
            Self::Blocked(_) => "blocked",
            Self::Io { .. } => "io",
            Self::Invalid { .. } => "invalid",
        }
    }

    /// Values for the text.
    pub fn params(&self) -> Vec<(&'static str, String)> {
        match self {
            Self::Connect { host, port, .. } => {
                vec![("host", host.clone()), ("port", port.to_string())]
            }
            Self::HostKeyChanged {
                host,
                file,
                line,
                known,
                presented,
            } => vec![
                ("host", host.clone()),
                ("file", file.clone()),
                ("line", line.to_string()),
                ("known", known.clone()),
                ("presented", presented.clone()),
            ],
            Self::AuthFailed { user, methods } => {
                vec![("user", user.clone()), ("methods", methods.clone())]
            }
            Self::KeyFile { path, .. } | Self::KeyPassphrase { path } => {
                vec![("path", path.clone())]
            }
            Self::SudoDenied { user, .. } => vec![("user", user.clone())],
            Self::Step { step, code, .. } => {
                vec![("step", step.clone()), ("exit", code.to_string())]
            }
            Self::Timeout { what, secs } => {
                vec![("what", what.clone()), ("secs", secs.to_string())]
            }
            Self::NoArtifact { arch } => vec![("arch", arch.clone())],
            Self::Integrity { expected, got } => {
                vec![("expected", expected.clone()), ("got", got.clone())]
            }
            Self::Invalid { field, .. } => vec![("field", (*field).to_owned())],
            Self::Io { path, .. } => vec![("path", path.clone())],
            _ => Vec::new(),
        }
    }
}

/// Invalid input.
pub fn invalid(field: &'static str, detail: impl Into<String>) -> ProvisionError {
    ProvisionError::Invalid {
        field,
        detail: detail.into(),
    }
}
