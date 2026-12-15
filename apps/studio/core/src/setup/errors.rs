//! Wizard errors as [`StudioError`] with code `setup_<…>` (texts
//! `err.setup_<…>` and `.fix` in the UI).

use fsip_provision::ProvisionError;

use crate::error::StudioError;

/// Wizard codes (part of [`crate::error::CODES`]).
pub const SETUP_CODES: [&str; 20] = [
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
];

fn code(e: &ProvisionError) -> &'static str {
    match e {
        ProvisionError::Connect { .. } => "setup_connect",
        ProvisionError::Ssh(_) => "setup_ssh",
        ProvisionError::HostKeyChanged { .. } => "setup_host_key_changed",
        ProvisionError::HostKeyNotConfirmed => "setup_host_key_not_confirmed",
        ProvisionError::AuthFailed { .. } => "setup_auth",
        ProvisionError::KeyFile { .. } => "setup_key_file",
        ProvisionError::KeyPassphrase { .. } => "setup_key_passphrase",
        ProvisionError::Agent(_) => "setup_agent",
        ProvisionError::SudoPassword => "setup_sudo_password",
        ProvisionError::SudoDenied { .. } => "setup_sudo_denied",
        ProvisionError::Step { .. } => "setup_step",
        ProvisionError::Timeout { .. } => "setup_timeout",
        ProvisionError::Survey(_) => "setup_survey",
        ProvisionError::NoArtifact { .. } => "setup_no_artifact",
        ProvisionError::Integrity { .. } => "setup_integrity",
        ProvisionError::Blocked(_) => "setup_blocked",
        ProvisionError::Io { .. } => "setup_io",
        ProvisionError::Invalid { .. } => "setup_invalid",
    }
}

impl From<ProvisionError> for StudioError {
    fn from(e: ProvisionError) -> Self {
        let mut s = StudioError::new(code(&e), e.to_string());
        for (k, v) in e.params() {
            s = s.with(k, v);
        }
        s
    }
}

/// No wizard open (or already finished).
pub fn no_session() -> StudioError {
    StudioError::new("setup_no_session", "no server setup is in progress")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_is_known() {
        let samples = [
            ProvisionError::Ssh("x".into()),
            ProvisionError::HostKeyNotConfirmed,
            ProvisionError::SudoPassword,
            ProvisionError::Blocked("x".into()),
            fsip_provision::error::invalid("domain", "x"),
        ];
        for e in samples {
            let s = StudioError::from(e);
            assert!(SETUP_CODES.contains(&s.code), "{}", s.code);
            assert!(crate::error::CODES.contains(&s.code), "{}", s.code);
        }
        let s = StudioError::from(fsip_provision::error::invalid("domain", "x"));
        assert_eq!(s.params["field"], "domain");
    }
}
