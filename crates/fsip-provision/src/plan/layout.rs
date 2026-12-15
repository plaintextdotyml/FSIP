//! Where FSIP goes on the server.

use serde::{Deserialize, Serialize};

/// Paths and names on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    /// Program.
    pub bin: String,
    /// Configuration folder.
    pub etc: String,
    /// Configuration file.
    pub config: String,
    /// Data folder (database, online keys, ACME).
    pub data: String,
    /// Store folder (FSIP Studio writes into it via `admin@1`).
    pub store: String,
    /// systemd-Unit.
    pub unit: String,
    /// Service name.
    pub service: String,
    /// Service user.
    pub user: String,
    /// Path of the administration on the main port.
    pub admin_path: String,
    /// Additional file for sshd (hardening).
    pub sshd_dropin: String,
    /// Setting for automatic updates (apt).
    pub apt_auto: String,
}

impl Default for Layout {
    fn default() -> Self {
        Self::standard()
    }
}

impl Layout {
    /// The usual locations on Linux.
    pub fn standard() -> Self {
        Self {
            bin: "/usr/local/bin/fsip-serverd".into(),
            etc: "/etc/fsip".into(),
            config: "/etc/fsip/fsip-serverd.toml".into(),
            data: "/var/lib/fsip".into(),
            store: "/var/lib/fsip/public".into(),
            unit: "/etc/systemd/system/fsip-serverd.service".into(),
            service: "fsip-serverd".into(),
            user: "fsip".into(),
            admin_path: "/fsip-admin".into(),
            sshd_dropin: "/etc/ssh/sshd_config.d/00-fsip-hardening.conf".into(),
            apt_auto: "/etc/apt/apt.conf.d/20auto-upgrades".into(),
        }
    }

    /// All file paths below `root` (for tests with a simulated system).
    pub fn under(root: &str) -> Self {
        let r = root.trim_end_matches('/');
        let s = Self::standard();
        Self {
            bin: format!("{r}{}", s.bin),
            etc: format!("{r}{}", s.etc),
            config: format!("{r}{}", s.config),
            data: format!("{r}{}", s.data),
            store: format!("{r}{}", s.store),
            unit: format!("{r}{}", s.unit),
            sshd_dropin: format!("{r}{}", s.sshd_dropin),
            apt_auto: format!("{r}{}", s.apt_auto),
            ..s
        }
    }

    /// Checks all paths.
    pub fn check(&self) -> crate::Result<()> {
        use crate::shell::check_path;
        for (f, p) in [
            ("bin", &self.bin),
            ("etc", &self.etc),
            ("config", &self.config),
            ("data", &self.data),
            ("store", &self.store),
            ("unit", &self.unit),
            ("sshd_dropin", &self.sshd_dropin),
            ("apt_auto", &self.apt_auto),
        ] {
            check_path(f, p)?;
        }
        crate::shell::check_user(&self.user)?;
        crate::shell::check_user(&self.service)
    }
}
