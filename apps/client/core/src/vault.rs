//! Account data encrypted in the local database (decision 7, appendix B2, client guide §2.13).
//!
//! - Per (server, account) a random 256-bit data key in the operating system's
//!   key store (`{server}/konto:<hash>/dek`), local only.
//! - Every record: AES-256-GCM, 12-byte random nonce, associated data
//!   `fsip db v1|<server-id>|<scope>|<name-id>`; stored as
//!   `enc:v1:` + Base64(nonce ‖ ciphertext ‖ tag).
//! - Row names in the account scope: hex(HMAC-SHA-256(K_name, name)) with
//!   K_name = HKDF-SHA-256(data key, info = `fsip db name v1`).
//! - Without a persistent key store, account data stays only in memory.
//! - Sign-out, revocation, account switch: delete the key first, then the rows,
//!   then truncate the WAL (`secure_delete=ON`).
//!
//! Trust state, library, public cache and settings stay
//! unencrypted so installed content stays usable without signing in.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use hmac::{Hmac, Mac};
use rand_core::RngCore;
use sha2::Sha256;
use zeroize::Zeroizing;

use std::collections::HashMap;
use std::sync::Mutex;

use fsip_protocol::ServerId;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::account::PersonalAccount;
use crate::core::ClientCore;
use crate::error::{ClientError, Result};
use crate::net::Transport;
use crate::scope::CacheScope;
use crate::servers::ServerRecord;

/// Prefix of encrypted records.
pub const PREFIX: &str = "enc:v1:";

/// Data key (256 bits).
pub type Dek = Zeroizing<[u8; 32]>;

/// Decryption error (wrong key, record in another place, copy
/// after sign-out).
fn bad() -> ClientError {
    ClientError::Db("encrypted record cannot be read".into())
}

/// Associated data of a record.
pub fn aad(server: &str, scope: &str, name_id: &str) -> String {
    format!("fsip db v1|{server}|{scope}|{name_id}")
}

/// New random data key.
pub fn new_dek() -> Dek {
    let mut k = Zeroizing::new([0u8; 32]);
    rand_core::OsRng.fill_bytes(k.as_mut());
    k
}

/// Key as text for the key store.
pub fn dek_to_text(k: &Dek) -> Zeroizing<String> {
    Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(k.as_ref()))
}

/// Key from the key store.
pub fn dek_from_text(s: &str) -> Result<Dek> {
    let raw = Zeroizing::new(
        base64::engine::general_purpose::STANDARD
            .decode(s.trim())
            .map_err(|_| bad())?,
    );
    let arr: [u8; 32] = raw.as_slice().try_into().map_err(|_| bad())?;
    Ok(Zeroizing::new(arr))
}

/// Encrypts a record.
pub fn seal(k: &Dek, aad: &str, plain: &[u8]) -> Result<String> {
    let cipher = Aes256Gcm::new_from_slice(k.as_ref()).map_err(|_| bad())?;
    let mut nonce = [0u8; 12];
    rand_core::OsRng.fill_bytes(&mut nonce);
    let ct = cipher
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: plain,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| bad())?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&ct);
    Ok(format!(
        "{PREFIX}{}",
        base64::engine::general_purpose::STANDARD.encode(out)
    ))
}

/// Decrypts a record; fails with another key or other associated data.
pub fn open(k: &Dek, aad: &str, sealed: &str) -> Result<Zeroizing<Vec<u8>>> {
    let b64 = sealed.strip_prefix(PREFIX).ok_or_else(bad)?;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|_| bad())?;
    if raw.len() < 12 + 16 {
        return Err(bad());
    }
    let (nonce, ct) = raw.split_at(12);
    let nonce: [u8; 12] = nonce.try_into().map_err(|_| bad())?;
    let cipher = Aes256Gcm::new_from_slice(k.as_ref()).map_err(|_| bad())?;
    cipher
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: ct,
                aad: aad.as_bytes(),
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| bad())
}

/// ID of a row name in the account scope (no plaintext in the database).
pub fn name_id(k: &Dek, name: &str) -> Result<String> {
    let hk = hkdf::Hkdf::<Sha256>::new(None, k.as_ref());
    let mut kn = Zeroizing::new([0u8; 32]);
    hk.expand(b"fsip db name v1", kn.as_mut())
        .map_err(|_| bad())?;
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(kn.as_ref()).map_err(|_| bad())?;
    mac.update(name.as_bytes());
    Ok(hex_of(&mac.finalize().into_bytes()))
}

fn hex_of(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Is the record encrypted?
pub fn is_sealed(s: &str) -> bool {
    s.starts_with(PREFIX)
}

/// Key of a volatile row: (server, scope, name).
type VolatileKey = (ServerId, String, String);

/// Account data without a persistent key store: memory only.
#[derive(Debug, Default)]
pub struct Volatile {
    accounts: Mutex<HashMap<ServerId, PersonalAccount>>,
    cache: Mutex<HashMap<VolatileKey, (String, String)>>,
    hidden: Mutex<HashMap<ServerId, crate::hidden::HiddenVault>>,
    grants: Mutex<HashMap<ServerId, (String, i64)>>,
    nonces: Mutex<HashMap<ServerId, String>>,
}

impl Volatile {
    /// Device data without a persistent key store.
    pub(crate) fn hidden(&self, id: &ServerId) -> Option<crate::hidden::HiddenVault> {
        self.hidden.lock().ok()?.get(id).cloned()
    }

    pub(crate) fn set_hidden(&self, id: &ServerId, v: Option<crate::hidden::HiddenVault>) {
        if let Ok(mut m) = self.hidden.lock() {
            match v {
                Some(v) => m.insert(*id, v),
                None => m.remove(id),
            };
        }
    }

    /// Token for `{realms}` (mode `grant`), memory only, never logged.
    pub(crate) fn grant(&self, id: &ServerId, now: i64) -> Option<String> {
        let m = self.grants.lock().ok()?;
        m.get(id)
            .filter(|(_, exp)| *exp > now + 30)
            .map(|(q, _)| q.clone())
    }

    pub(crate) fn set_grant(&self, id: &ServerId, v: Option<(String, i64)>) {
        if let Ok(mut m) = self.grants.lock() {
            match v {
                Some(v) => m.insert(*id, v),
                None => m.remove(id),
            };
        }
    }

    /// Last `DPoP-Nonce` from `{device}`.
    pub(crate) fn device_nonce(&self, id: &ServerId) -> Option<String> {
        self.nonces.lock().ok()?.get(id).cloned()
    }

    pub(crate) fn set_device_nonce(&self, id: &ServerId, n: Option<String>) {
        if let Ok(mut m) = self.nonces.lock() {
            match n {
                Some(n) => m.insert(*id, n),
                None => m.remove(id),
            };
        }
    }

    /// Forget everything of a server.
    pub fn forget(&self, id: &ServerId) {
        if let Ok(mut m) = self.accounts.lock() {
            m.remove(id);
        }
        if let Ok(mut m) = self.cache.lock() {
            m.retain(|(s, _, _), _| s != id);
        }
        if let Ok(mut m) = self.grants.lock() {
            m.remove(id);
        }
    }
}

/// Record of an account scope in the cache (encrypted): hash and content.
#[derive(serde::Serialize, serde::Deserialize)]
struct CacheEntry {
    hash: String,
    value: serde_json::Value,
}

const ACCOUNT_NAME: &str = "account";

impl<T: Transport> ClientCore<T> {
    /// Data key of an account; `create` creates it. `None` without a persistent
    /// key store (then memory only).
    fn dek(&self, id: &ServerId, scope: &CacheScope, create: bool) -> Result<Option<Dek>> {
        if !self.os.secrets.persistent() {
            return Ok(None);
        }
        let name = fsip_auth::store::keys::dek(&id.to_string(), scope.as_str());
        if let Some(v) = self.os.secrets.get(&name)? {
            return dek_from_text(&v).map(Some);
        }
        if !create {
            return Ok(None);
        }
        let k = new_dek();
        // Remember the name first so sign-out reliably finds the key.
        self.db.remember_secret(id, scope, &name)?;
        self.os.secrets.set(&name, &dek_to_text(&k))?;
        Ok(Some(k))
    }

    /// Server record with decrypted account data.
    pub(crate) fn load_server(&self, id: &ServerId) -> Result<Option<ServerRecord>> {
        let Some(mut rec) = self.db.server::<ServerRecord>(id)? else {
            return Ok(None);
        };
        self.hydrate(&mut rec);
        Ok(Some(rec))
    }

    /// All servers with decrypted account data.
    pub(crate) fn load_servers(&self) -> Result<Vec<ServerRecord>> {
        let mut v = self.db.servers::<ServerRecord>()?;
        for r in &mut v {
            self.hydrate(r);
        }
        Ok(v)
    }

    fn hydrate(&self, rec: &mut ServerRecord) {
        let id = rec.server_id;
        let personal = match (&rec.account.sealed, &rec.account.scope) {
            (Some(sealed), Some(scope)) => CacheScope::from_stored(scope).and_then(|sc| {
                let k = self.dek(&id, &sc, false).ok().flatten()?;
                let plain =
                    open(&k, &aad(&id.to_string(), sc.as_str(), ACCOUNT_NAME), sealed).ok()?;
                serde_json::from_slice::<PersonalAccount>(&plain).ok()
            }),
            _ => self
                .volatile
                .accounts
                .lock()
                .ok()
                .and_then(|m| m.get(&id).cloned()),
        };
        if let Some(p) = personal {
            p.apply(&mut rec.account);
        }
    }

    /// Stores a server record; personal fields only encrypted. The
    /// device data (`hidden_sealed`) stays as it is in the database: only
    /// [`ClientCore::save_hidden`] changes it (an older record in memory never overwrites it).
    pub(crate) fn save_record(&self, rec: &ServerRecord) -> Result<()> {
        let current = self
            .db
            .server::<ServerRecord>(&rec.server_id)?
            .and_then(|r| r.hidden_sealed);
        self.save_record_hidden(rec, current)
    }

    /// Like [`Self::save_record`], with new device data.
    pub(crate) fn save_record_hidden(
        &self,
        rec: &ServerRecord,
        hidden: Option<String>,
    ) -> Result<()> {
        let mut stored = rec.clone();
        stored.hidden_sealed = hidden;
        let personal = PersonalAccount::of(&rec.account);
        let scope = Self::account_scope(rec);
        stored.account.scope = scope.as_ref().map(|s| s.as_str().to_owned());
        stored.account.sealed = None;
        if let Ok(mut m) = self.volatile.accounts.lock() {
            m.remove(&rec.server_id);
        }
        if !personal.is_empty() {
            let key = match &scope {
                Some(sc) => self.dek(&rec.server_id, sc, true)?,
                None => None,
            };
            match (key, &scope) {
                (Some(k), Some(sc)) => {
                    let json = Zeroizing::new(serde_json::to_vec(&personal)?);
                    stored.account.sealed = Some(seal(
                        &k,
                        &aad(&rec.server_id.to_string(), sc.as_str(), ACCOUNT_NAME),
                        &json,
                    )?);
                }
                _ => {
                    if let Ok(mut m) = self.volatile.accounts.lock() {
                        m.insert(rec.server_id, personal);
                    }
                }
            }
        }
        self.db.put_server(&rec.server_id, &rec.origin, &stored)
    }

    /// Entry of an account scope (decrypted, hash verified).
    pub(crate) fn account_cached<V: DeserializeOwned>(
        &self,
        id: &ServerId,
        scope: &CacheScope,
        name: &str,
        hash: &str,
    ) -> Result<Option<V>> {
        let Some(k) = self.dek(id, scope, false)? else {
            let m = self.volatile.cache.lock().map_err(|_| bad())?;
            return match m.get(&(*id, scope.as_str().to_owned(), name.to_owned())) {
                Some((h, v)) if h == hash => Ok(Some(serde_json::from_str(v)?)),
                _ => Ok(None),
            };
        };
        let nid = name_id(&k, name)?;
        let Some(raw) = self.db.cached_raw(id, scope, &nid)? else {
            return Ok(None);
        };
        let Ok(plain) = open(&k, &aad(&id.to_string(), scope.as_str(), &nid), &raw) else {
            return Ok(None);
        };
        let e: CacheEntry = serde_json::from_slice(&plain)?;
        if e.hash != hash {
            return Ok(None);
        }
        Ok(Some(serde_json::from_value(e.value)?))
    }

    /// Stores an entry in the account scope (encrypted, name as HMAC).
    pub(crate) fn put_account_cache<V: Serialize>(
        &self,
        id: &ServerId,
        scope: &CacheScope,
        name: &str,
        hash: &str,
        v: &V,
    ) -> Result<()> {
        match self.dek(id, scope, true)? {
            Some(k) => {
                let nid = name_id(&k, name)?;
                let entry = CacheEntry {
                    hash: hash.to_owned(),
                    value: serde_json::to_value(v)?,
                };
                let plain = Zeroizing::new(serde_json::to_vec(&entry)?);
                let sealed = seal(&k, &aad(&id.to_string(), scope.as_str(), &nid), &plain)?;
                self.db.put_cache_raw(id, scope, &nid, &sealed)
            }
            None => {
                let mut m = self.volatile.cache.lock().map_err(|_| bad())?;
                m.insert(
                    (*id, scope.as_str().to_owned(), name.to_owned()),
                    (hash.to_owned(), serde_json::to_string(v)?),
                );
                Ok(())
            }
        }
    }

    /// Migration of older databases: plaintext account data in the server record is
    /// encrypted when a key store and a known account exist, otherwise
    /// deleted (it is reloaded after sign-in). Unencrypted rows
    /// of the account scopes are deleted.
    pub fn migrate_account_data(&self) -> Result<usize> {
        let mut changed = 0;
        for (sid, origin, raw) in self.db.server_rows()? {
            let mut v: serde_json::Value = serde_json::from_str(&raw)?;
            let acc = v.get("account");
            let plaintext = acc.is_some_and(|a| {
                [
                    "display_name",
                    "sub",
                    "groups",
                    "session_expires",
                    "entitlements",
                ]
                .iter()
                .any(|k| a.get(*k).is_some_and(|x| !x.is_null()))
            });
            if !plaintext {
                continue;
            }
            let Ok(id) = sid.parse::<ServerId>() else {
                continue;
            };
            let sealable = self
                .db
                .server::<ServerRecord>(&id)
                .ok()
                .flatten()
                .filter(|r| {
                    self.os.secrets.persistent()
                        && r.account.state_name() == "signed_in"
                        && r.account.sub.is_some()
                });
            match sealable {
                Some(rec) => self.save_record(&rec)?,
                None => {
                    // Remove personal fields, leave the rest unchanged.
                    if let Some(a) = v.get_mut("account").and_then(|a| a.as_object_mut()) {
                        for k in [
                            "display_name",
                            "sub",
                            "groups",
                            "session_expires",
                            "entitlements",
                        ] {
                            a.remove(k);
                        }
                    }
                    self.db.put_server(&id, &origin, &v)?;
                }
            }
            changed += 1;
        }
        for (server, scope, name, _hash, payload) in self.db.personal_rows()? {
            if !is_sealed(&payload) {
                self.db.delete_cache_row(&server, &scope, &name)?;
                changed += 1;
            }
        }
        if changed > 0 {
            self.db.checkpoint()?;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_readable_only_in_its_place() {
        let k = new_dek();
        let a = aad("sha256:aa", "konto:1", "n1");
        let s = seal(&k, &a, b"geheim").unwrap();
        assert!(is_sealed(&s));
        assert!(!s.contains("geheim"));
        assert_eq!(open(&k, &a, &s).unwrap().as_slice(), b"geheim");
        // Copied into another row (other name, scope or server) → fails.
        assert!(open(&k, &aad("sha256:aa", "konto:1", "n2"), &s).is_err());
        assert!(open(&k, &aad("sha256:aa", "konto:2", "n1"), &s).is_err());
        assert!(open(&k, &aad("sha256:bb", "konto:1", "n1"), &s).is_err());
        // No longer readable after losing the key (sign-out).
        assert!(open(&new_dek(), &a, &s).is_err());
        // Two records with the same content look different (random nonce).
        assert_ne!(s, seal(&k, &a, b"geheim").unwrap());
    }

    #[test]
    fn names_as_hmac() {
        let k = new_dek();
        let n = name_id(&k, "entitlements/items").unwrap();
        assert_eq!(n.len(), 64);
        assert_eq!(n, name_id(&k, "entitlements/items").unwrap());
        assert_ne!(n, name_id(&new_dek(), "entitlements/items").unwrap());
        let t = dek_to_text(&k);
        assert_eq!(dek_from_text(&t).unwrap().as_ref(), k.as_ref());
    }
}
