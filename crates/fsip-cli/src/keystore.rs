//! Encrypted storage of secrets (signing keys, content and license keys).
//!
//! Scheme: Argon2id (passphrase → 32 bytes) and AES-256-GCM. The associated data
//! (AAD) binds the ciphertext to its purpose (`label`), so that e.g. a
//! timestamp key file cannot be passed off as a root key.
//! Passphrases come from environment variables (for scripts) or interactively.

use std::collections::BTreeMap;
use std::path::Path;

pub use fsip_keyfile::{ContentKeyFile, ExportedKey, KdfParams, KeyFile, Sealed};
use zeroize::Zeroizing;

use crate::error::{CliError, Result};
use crate::fsutil;

/// Environment variable with the passphrase for all keys.
pub const ENV_PASSPHRASE: &str = "FSIP_PASSPHRASE";

/// Storing a key file with permissions 0600.
pub trait SaveKeyFile {
    /// Writes the file with permissions 0600.
    fn save(&self, path: &Path) -> Result<()>;
}

impl SaveKeyFile for KeyFile {
    fn save(&self, path: &Path) -> Result<()> {
        fsutil::write_json_pretty(path, self)?;
        fsutil::restrict_permissions(path)
    }
}

/// Provides passphrases: `FSIP_PASSPHRASE_<ROLE>`, then `FSIP_PASSPHRASE`, then
/// interactively (only on a terminal). Remembers inputs for the duration of the command.
#[derive(Debug, Default)]
pub struct Passphrases {
    cache: BTreeMap<String, Zeroizing<String>>,
    interactive: bool,
    fixed: Option<Zeroizing<String>>,
}

impl Passphrases {
    /// New provider; `interactive` allows prompting on the terminal.
    pub fn new(interactive: bool) -> Self {
        Self {
            cache: BTreeMap::new(),
            interactive,
            fixed: None,
        }
    }

    /// One fixed passphrase for all scopes (scripts, tests, embedded use).
    pub fn fixed(passphrase: &str) -> Self {
        Self {
            cache: BTreeMap::new(),
            interactive: false,
            fixed: Some(Zeroizing::new(passphrase.to_owned())),
        }
    }

    /// Sets the passphrase for a scope (e.g. `export` in scripts and tests).
    pub fn with_scope(mut self, scope: &str, passphrase: &str) -> Self {
        self.cache
            .insert(scope.to_owned(), Zeroizing::new(passphrase.to_owned()));
        self
    }

    /// Name of the role-specific environment variable.
    pub fn env_name(scope: &str) -> String {
        let s: String = scope
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_uppercase()
                } else {
                    '_'
                }
            })
            .collect();
        format!("{ENV_PASSPHRASE}_{s}")
    }

    /// Passphrase for `scope` (role or `secrets`). `confirm` asks twice when creating.
    pub fn get(&mut self, scope: &str, confirm: bool) -> Result<Zeroizing<String>> {
        if let Some(p) = self.cache.get(scope).or(self.fixed.as_ref()) {
            return Ok(p.clone());
        }
        let found = std::env::var(Self::env_name(scope))
            .or_else(|_| std::env::var(ENV_PASSPHRASE))
            .ok()
            .map(Zeroizing::new);
        let p = match found {
            Some(p) => p,
            None if self.interactive => prompt(scope, confirm)?,
            None => {
                return Err(CliError::Key(format!(
                    "no passphrase for {scope}: set {} or {ENV_PASSPHRASE}",
                    Self::env_name(scope)
                )));
            }
        };
        if p.is_empty() {
            return Err(CliError::Key("empty passphrase".into()));
        }
        self.cache.insert(scope.to_owned(), p.clone());
        Ok(p)
    }
}

fn prompt(scope: &str, confirm: bool) -> Result<Zeroizing<String>> {
    let p = Zeroizing::new(rpassword::prompt_password(format!(
        "Passphrase for {scope}: "
    ))?);
    if confirm {
        let again = Zeroizing::new(rpassword::prompt_password("Repeat: ")?);
        if *again != *p {
            return Err(CliError::Key("passphrases do not match".into()));
        }
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_names() {
        assert_eq!(Passphrases::env_name("root"), "FSIP_PASSPHRASE_ROOT");
        assert_eq!(Passphrases::env_name("secrets"), "FSIP_PASSPHRASE_SECRETS");
    }
}
