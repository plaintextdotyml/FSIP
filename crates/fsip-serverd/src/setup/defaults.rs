//! Usual locations per operating system.

use std::path::PathBuf;

/// Suggested paths.
#[derive(Debug, Clone)]
pub struct Places {
    /// Configuration file.
    pub config: PathBuf,
    /// Data directory.
    pub data: PathBuf,
    /// Store directory (output of `fsip publish`).
    pub store: PathBuf,
    /// Program for the service.
    pub binary: PathBuf,
}

fn is_admin() -> bool {
    #[cfg(unix)]
    {
        std::env::var("USER").is_ok_and(|u| u == "root")
            || std::process::Command::new("id")
                .arg("-u")
                .output()
                .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Suggestions: system locations for administrators, otherwise a folder in the working directory.
pub fn places() -> Places {
    let binary = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("fsip-serverd"));
    if cfg!(windows) {
        let base = std::env::var_os("ProgramData")
            .map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from)
            .join("FSIP");
        return Places {
            config: base.join("fsip-serverd.toml"),
            data: base.join("data"),
            store: base.join("public"),
            binary,
        };
    }
    if !is_admin() {
        let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let base = here.join("fsip-server");
        return Places {
            config: base.join("fsip-serverd.toml"),
            data: base.join("data"),
            store: base.join("public"),
            binary,
        };
    }
    if cfg!(target_os = "macos") {
        Places {
            config: "/usr/local/etc/fsip/fsip-serverd.toml".into(),
            data: "/usr/local/var/fsip".into(),
            store: "/usr/local/var/fsip-public".into(),
            binary,
        }
    } else {
        Places {
            config: "/etc/fsip/fsip-serverd.toml".into(),
            data: "/var/lib/fsip".into(),
            store: "/srv/fsip/public".into(),
            binary,
        }
    }
}
