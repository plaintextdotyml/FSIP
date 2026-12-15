//! Operating system keystore (appendix B2).
//!
//! Refresh tokens, DPoP keys and content keys live only here, never in
//! regular files. Without a Secret Service on Linux there is no persistent
//! sign-in: the client then uses [`MemoryStore`].

use std::collections::HashMap;
use std::sync::Mutex;

use zeroize::Zeroizing;

use crate::error::{AuthError, Result};

/// Storage for secrets.
pub trait SecretStore: Send + Sync {
    /// Reads a secret.
    fn get(&self, key: &str) -> Result<Option<Zeroizing<String>>>;
    /// Writes a secret.
    fn set(&self, key: &str, value: &str) -> Result<()>;
    /// Deletes a secret (missing is not an error).
    fn delete(&self, key: &str) -> Result<()>;
    /// Does the storage survive a restart?
    fn persistent(&self) -> bool;
}

/// In memory only (no persistent sign-in).
#[derive(Debug, Default)]
pub struct MemoryStore {
    map: Mutex<HashMap<String, Zeroizing<String>>>,
    /// Tests: behaves like a persistent operating system keystore.
    simulate_os: bool,
}

impl MemoryStore {
    /// For tests: reports itself as a persistent keystore (like Secret Service,
    /// Keychain or Credential Manager).
    pub fn simulating_os_store() -> Self {
        Self {
            map: Mutex::default(),
            simulate_os: true,
        }
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, key: &str) -> Result<Option<Zeroizing<String>>> {
        let m = self
            .map
            .lock()
            .map_err(|_| AuthError::Store("lock".into()))?;
        Ok(m.get(key).cloned())
    }
    fn set(&self, key: &str, value: &str) -> Result<()> {
        let mut m = self
            .map
            .lock()
            .map_err(|_| AuthError::Store("lock".into()))?;
        m.insert(key.to_owned(), Zeroizing::new(value.to_owned()));
        Ok(())
    }
    fn delete(&self, key: &str) -> Result<()> {
        let mut m = self
            .map
            .lock()
            .map_err(|_| AuthError::Store("lock".into()))?;
        m.remove(key);
        Ok(())
    }
    fn persistent(&self) -> bool {
        self.simulate_os
    }
}

/// Entry names per server and account.
pub mod keys {
    /// Refresh-Token.
    pub fn refresh(server: &str, account: &str) -> String {
        format!("{server}/{account}/refresh")
    }
    /// DPoP key (one per server and account, appendix B2).
    pub fn dpop(server: &str, account: &str) -> String {
        format!("{server}/{account}/dpop")
    }
    /// Content keys without an account (older versions; no longer read,
    /// only deleted).
    pub fn content_key(server: &str, item: &str, key_id: &str) -> String {
        format!("{server}/content/{item}/{key_id}")
    }
    /// Content keys of an account (from `{me}/keys`); `scope` is the account scope.
    pub fn account_content_key(server: &str, scope: &str, item: &str, key_id: &str) -> String {
        format!("{server}/{scope}/content/{item}/{key_id}")
    }
    /// Content keys unpacked from a license key (belong to the license, not
    /// to an account).
    pub fn license_content_key(server: &str, item: &str, key_id: &str) -> String {
        format!("{server}/license/{item}/{key_id}")
    }
    /// Device key (`device@1`): at most one per server, separate from DPoP keys.
    pub fn device(server: &str) -> String {
        format!("{server}/device/key")
    }

    /// Data key for device data (access areas, device entitlements); kept on sign-out.
    pub fn device_dek(server: &str) -> String {
        format!("{server}/device/dek")
    }

    /// Data key of an account for the local database (appendix B2, decision 7):
    /// local only, never synced; `scope` is the account scope.
    pub fn dek(server: &str, scope: &str) -> String {
        format!("{server}/{scope}/dek")
    }
    /// License key of an item (selling without a backend, spec §8): for new
    /// key epochs of later updates.
    pub fn license(server: &str, item: &str) -> String {
        format!("{server}/license/{item}")
    }
}

/// Operating system keystore (Windows Credential Manager,
/// macOS Keychain, Linux Secret Service).
#[cfg(all(
    feature = "os-keyring",
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
#[derive(Debug, Clone)]
pub struct KeyringStore {
    service: String,
}

#[cfg(all(
    feature = "os-keyring",
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
impl KeyringStore {
    /// New store under the service name (e.g. `org.fsip.client`).
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(&self.service, key).map_err(|e| AuthError::Store(e.to_string()))
    }

    /// Is the store usable? (Write, read and delete a probe entry.)
    pub fn probe(&self) -> bool {
        let key = "probe";
        self.set(key, "1").is_ok()
            && self
                .get(key)
                .ok()
                .flatten()
                .is_some_and(|v| v.as_str() == "1")
            && self.delete(key).is_ok()
    }
}

#[cfg(all(
    feature = "os-keyring",
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
impl SecretStore for KeyringStore {
    fn get(&self, key: &str) -> Result<Option<Zeroizing<String>>> {
        match self.entry(key)?.get_password() {
            Ok(v) => Ok(Some(Zeroizing::new(v))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(AuthError::Store(e.to_string())),
        }
    }
    fn set(&self, key: &str, value: &str) -> Result<()> {
        self.entry(key)?
            .set_password(value)
            .map_err(|e| AuthError::Store(e.to_string()))
    }
    fn delete(&self, key: &str) -> Result<()> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(AuthError::Store(e.to_string())),
        }
    }
    fn persistent(&self) -> bool {
        true
    }
}

/// Name of the keystore this build uses (`macos-keychain`,
/// `windows-credentials`, `secret-service`), or `None` if built without a
/// backing store (then memory only, never a `keyring` mock).
pub const fn native_backend() -> Option<&'static str> {
    if cfg!(not(feature = "os-keyring")) {
        None
    } else if cfg!(target_os = "macos") {
        Some("macos-keychain")
    } else if cfg!(target_os = "windows") {
        Some("windows-credentials")
    } else if cfg!(target_os = "linux") {
        Some("secret-service")
    } else {
        None
    }
}

/// The system keystore if usable; otherwise memory only (appendix B2).
pub fn os_store_or_memory(service: &str) -> Box<dyn SecretStore> {
    #[cfg(all(
        feature = "os-keyring",
        any(target_os = "linux", target_os = "windows", target_os = "macos")
    ))]
    {
        let k = KeyringStore::new(service);
        if k.probe() {
            return Box::new(k);
        }
    }
    let _ = service;
    Box::new(MemoryStore::default())
}
