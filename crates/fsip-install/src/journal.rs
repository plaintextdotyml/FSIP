//! Journal of executed steps (spec §7: "The client remembers every executed
//! step and undoes it on uninstall.").
//!
//! Undo actions are **typed**: the journal never contains free-form commands.
//! A tampered journal can at most remove our own `fsip-` objects.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{InstallError, IoContext, Result};

/// An undo action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "undo", rename_all = "snake_case")]
pub enum Undo {
    /// Delete a file the step created.
    RemoveFile {
        /// Path.
        path: PathBuf,
    },
    /// Linux: `update-desktop-database` for a folder.
    RefreshDesktopDb {
        /// Folder.
        dir: PathBuf,
    },
    /// Linux: `update-mime-database` for a folder.
    RefreshMimeDb {
        /// Folder.
        dir: PathBuf,
    },
    /// Linux: reset the default application of a MIME type.
    RestoreMimeDefault {
        /// MIME-Typ.
        mime: String,
        /// Previous entry (desktop file), if any.
        previous: Option<String>,
    },
    /// Windows: delete a registry value.
    RegDeleteValue {
        /// `HKCU`/`HKLM`.
        hive: String,
        /// Key.
        key: String,
        /// Value name (`None` = default value).
        name: Option<String>,
    },
    /// Windows: delete a registry key with its contents (only self-created ones).
    RegDeleteKey {
        /// `HKCU`/`HKLM`.
        hive: String,
        /// Key.
        key: String,
    },
    /// macOS: `launchctl unsetenv`.
    UnsetLaunchEnv {
        /// Name.
        name: String,
    },
    /// Remove a service (admin).
    RemoveService {
        /// Own name with the `fsip-` prefix.
        name: String,
    },
    /// Remove a firewall rule (admin).
    RemoveFirewallRule {
        /// Own name with the `fsip-` prefix (macOS: program path).
        name: String,
        /// Program (macOS).
        program: Option<PathBuf>,
    },
    /// Remove a driver (admin).
    RemoveDriver {
        /// Own name with the `fsip-` prefix.
        name: String,
    },
}

impl Undo {
    /// Does undoing need admin rights?
    pub fn needs_admin(&self) -> bool {
        match self {
            Self::RemoveService { .. }
            | Self::RemoveFirewallRule { .. }
            | Self::RemoveDriver { .. } => true,
            Self::RegDeleteValue { hive, .. } | Self::RegDeleteKey { hive, .. } => hive == "HKLM",
            _ => false,
        }
    }
}

/// An executed step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    /// Position in `install_steps`.
    pub index: usize,
    /// Step.
    pub step: String,
    /// Executed via the admin helper.
    pub admin: bool,
    /// To be executed in reverse order.
    pub undo: Vec<Undo>,
}

/// Journal of an installed release, stored as JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    /// Item.
    pub item: String,
    /// `seq` of the release whose steps were executed.
    pub seq: u64,
    /// Entries in execution order.
    pub entries: Vec<JournalEntry>,
}

impl Journal {
    /// Empty journal.
    pub fn new(item: &str, seq: u64) -> Self {
        Self {
            item: item.to_owned(),
            seq,
            entries: Vec::new(),
        }
    }

    /// Loads a journal; if the file is missing, it is empty.
    pub fn load(path: &Path) -> Result<Option<Self>> {
        match fs::read(path) {
            Ok(b) => serde_json::from_slice(&b)
                .map(Some)
                .map_err(|e| InstallError::Journal(e.to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(InstallError::io(format!("read {}", path.display()), e)),
        }
    }

    /// Saves atomically (temporary file + rename).
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).ctx(|| format!("create {}", parent.display()))?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)
            .ctx(|| format!("write {}", tmp.display()))?;
        fs::rename(&tmp, path).ctx(|| format!("replace {}", path.display()))
    }

    /// Removes the file.
    pub fn delete(path: &Path) -> Result<()> {
        match fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(InstallError::io(format!("delete {}", path.display()), e))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("j/journal.json");
        assert!(Journal::load(&p).unwrap().is_none());
        let mut j = Journal::new("de.x", 3);
        j.entries.push(JournalEntry {
            index: 0,
            step: "shortcut".into(),
            admin: false,
            undo: vec![Undo::RemoveFile { path: "/a".into() }],
        });
        j.save(&p).unwrap();
        assert_eq!(Journal::load(&p).unwrap().unwrap(), j);
        Journal::delete(&p).unwrap();
        Journal::delete(&p).unwrap();
        // An unknown undo kind (e.g. a free-form command) is an error.
        fs::write(
            &p,
            br#"{"item":"x","seq":1,"entries":[{"index":0,"step":"s","admin":false,
            "undo":[{"undo":"run","cmd":"rm -rf /"}]}]}"#,
        )
        .unwrap();
        assert!(Journal::load(&p).is_err());
    }
}
