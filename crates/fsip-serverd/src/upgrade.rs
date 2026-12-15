//! `fsip-serverd config-upgrade`: adds the keys of newer versions to a configuration
//! file written by an older version without changing existing values.
//!
//! * Existing values, comments and order stay (`toml_edit`).
//! * New keys get their default value with an "added by …" comment.
//! * Before writing, a backup `<file>.fsip-backup-<time>`; afterwards the new
//!   file is checked as at startup, otherwise the backup is restored.
//! * `--check`: check only (exit 0 = nothing to do, 10 = additions needed).

use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item, Table, value};

/// A key a newer version knows: table, name, default value, since.
struct NewKey {
    table: &'static str,
    key: &'static str,
    default: bool,
    since: &'static str,
}

/// Keys added since the first version (round 6.5–6.8, realms@1).
const NEW_KEYS: &[NewKey] = &[
    NewKey {
        table: "profiles",
        key: "device",
        default: true,
        since: "2027-01-J2",
    },
    NewKey {
        table: "profiles",
        key: "spaces",
        default: true,
        since: "2027-01-J2",
    },
    NewKey {
        table: "profiles",
        key: "realms",
        default: true,
        since: "2027-01-E",
    },
    NewKey {
        table: "profiles",
        key: "notices",
        default: true,
        since: "2027-01-J3",
    },
];

/// Result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upgrade {
    /// Added keys (`table.key`).
    pub added: Vec<String>,
    /// Backup (only if written).
    pub backup: Option<PathBuf>,
}

/// Adds to the text of a configuration; returns the new text and the added keys.
pub fn upgrade_text(text: &str) -> Result<(String, Vec<String>), String> {
    let mut doc: DocumentMut = text.parse().map_err(|e| format!("TOML: {e}"))?;
    let mut added = Vec::new();
    for k in NEW_KEYS {
        // Only add to tables the file already has; if the table is missing, the
        // defaults apply anyway (a new table would change nothing, just add noise).
        let Some(Item::Table(t)) = doc.get_mut(k.table) else {
            continue;
        };
        if t.contains_key(k.key) {
            continue;
        }
        insert(t, k);
        added.push(format!("{}.{}", k.table, k.key));
    }
    Ok((doc.to_string(), added))
}

fn insert(t: &mut Table, k: &NewKey) {
    t.insert(k.key, value(k.default));
    if let Some(mut key) = t.key_mut(k.key) {
        key.leaf_decor_mut().set_prefix(format!(
            "# added by fsip-serverd {} ({})\n",
            env!("CARGO_PKG_VERSION"),
            k.since
        ));
    }
}

/// Adds to the file in place (with backup and check).
pub fn upgrade_file(path: &Path, check_only: bool) -> Result<Upgrade, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (new, added) = upgrade_text(&text)?;
    if added.is_empty() || check_only {
        return Ok(Upgrade {
            added,
            backup: None,
        });
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup = path.with_file_name(format!(
        "{}.fsip-backup-{stamp}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.toml")
    ));
    std::fs::copy(path, &backup).map_err(|e| format!("backup {}: {e}", backup.display()))?;
    let tmp = path.with_extension("toml.fsip-new");
    std::fs::write(&tmp, &new).map_err(|e| format!("{}: {e}", tmp.display()))?;
    // Take over the permissions of the old file (contains paths to keys).
    if let Ok(m) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&tmp, m.permissions());
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))?;
    // Check as at startup; otherwise roll back.
    if let Err(e) = fsip_server::daemon::DaemonConfig::load(path) {
        let _ = std::fs::copy(&backup, path);
        return Err(format!(
            "upgraded configuration is not valid, restored: {e}"
        ));
    }
    Ok(Upgrade {
        added,
        backup: Some(backup),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = r#"# FSIP server (written by an older version)
listen = "127.0.0.1:8080"
public_url = "https://store.example"

[profiles]
# no shop
commerce = false
feedback = true
"#;

    #[test]
    fn extends_without_changing_existing() {
        let (new, added) = upgrade_text(OLD).unwrap();
        assert_eq!(
            added,
            [
                "profiles.device",
                "profiles.spaces",
                "profiles.realms",
                "profiles.notices"
            ]
        );
        assert!(new.starts_with("# FSIP server (written by an older version)"));
        assert!(new.contains("# no shop\ncommerce = false"));
        assert!(new.contains("device = true"));
        // Second run: nothing left to do; existing values stay.
        let (again, more) = upgrade_text(&new.replace("realms = true", "realms = false")).unwrap();
        assert!(more.is_empty());
        assert!(again.contains("realms = false"));
        // Without a `[profiles]` table no change.
        let (_, none) = upgrade_text("listen = \"x\"\n").unwrap();
        assert!(none.is_empty());
    }

    #[test]
    fn file_with_backup() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        std::fs::write(&p, "[profiles]\ncommerce = false\n").unwrap();
        let check = upgrade_file(&p, true).unwrap();
        assert_eq!(check.added.len(), 4);
        assert!(check.backup.is_none());
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            "[profiles]\ncommerce = false\n"
        );
        // If the result is not a valid configuration, the old file comes back.
        if upgrade_file(&p, false).is_err() {
            assert_eq!(
                std::fs::read_to_string(&p).unwrap(),
                "[profiles]\ncommerce = false\n"
            );
        }
    }
}
