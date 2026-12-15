//! User and system folders, overridable for tests.

use std::path::PathBuf;

/// Folders that user steps write to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserDirs {
    /// Home folder.
    pub home: PathBuf,
    /// Linux: `$XDG_DATA_HOME` (Standard `~/.local/share`).
    pub data_home: PathBuf,
    /// Linux: `$XDG_CONFIG_HOME` (Standard `~/.config`).
    pub config_home: PathBuf,
    /// Desktop, if known.
    pub desktop: Option<PathBuf>,
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

impl UserDirs {
    /// From the current user's environment.
    pub fn from_env() -> Option<Self> {
        let home = env_path("HOME").or_else(|| env_path("USERPROFILE"))?;
        if cfg!(windows) {
            // Windows: LOCALAPPDATA for data, APPDATA (roaming) for the Start menu/settings.
            return Some(Self::under_home(
                home.clone(),
                env_path("LOCALAPPDATA"),
                env_path("APPDATA"),
            ));
        }
        Some(Self::under_home(
            home.clone(),
            env_path("XDG_DATA_HOME"),
            env_path("XDG_CONFIG_HOME"),
        ))
    }

    /// All folders below a home folder (tests).
    pub fn under_home(
        home: PathBuf,
        data_home: Option<PathBuf>,
        config_home: Option<PathBuf>,
    ) -> Self {
        Self {
            data_home: data_home.unwrap_or_else(|| home.join(".local/share")),
            config_home: config_home.unwrap_or_else(|| home.join(".config")),
            desktop: Some(home.join("Desktop")),
            home,
        }
    }
}
