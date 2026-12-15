//! State of the `admin@1` module (spec §14): admin keys, pairing codes,
//! audit log (hash chain), locks, emergency permissions and fetch counters.
//!
//! Like all storage traits, synchronous and object-safe. Every implementation MUST
//! execute `take_pairing`, `audit_append`, `try_lock` and `take_flag` atomically;
//! with multiple instances the shared storage decides, not the instance.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use fsip_admin::proto::{AdminKeyInfo, AuditEntry, AuditHead, Role};
use serde::{Deserialize, Serialize};

use super::{StoreError, StoreResult};

/// An issued, not yet used pairing code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingPairing {
    /// Role of the new key.
    pub role: Role,
    /// Items (role `publisher`).
    pub items: Vec<String>,
    /// Expiry (Unix seconds).
    pub expires: i64,
    /// Issued by (key ID or `local`).
    pub created_by: String,
}

/// Result of [`AdminStore::remove_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveKey {
    /// Removed.
    Removed,
    /// Unknown.
    NotFound,
    /// Last `owner`; stays.
    LastOwner,
}

/// Storage of the `admin@1` module.
pub trait AdminStore: Send + Sync {
    /// Persistent instance ID of the server (generated randomly on the first call; all
    /// instances get the same one).
    fn instance(&self) -> StoreResult<String>;
    /// All admin keys.
    fn keys(&self) -> StoreResult<Vec<AdminKeyInfo>>;
    /// One admin key.
    fn key(&self, key_id: &str) -> StoreResult<Option<AdminKeyInfo>>;
    /// Creates or changes a key.
    fn put_key(&self, k: &AdminKeyInfo) -> StoreResult<()>;
    /// Removes a key (never the last `owner`).
    fn remove_key(&self, key_id: &str) -> StoreResult<RemoveKey>;
    /// Remembers a pairing code (only its hash).
    fn put_pairing(&self, code_hash: &str, p: &PendingPairing) -> StoreResult<()>;
    /// Consumes a pairing code atomically; expired or unknown: `None`.
    fn take_pairing(&self, code_hash: &str, now: i64) -> StoreResult<Option<PendingPairing>>;
    /// Appends an entry to the audit log (sets `seq`, `prev`, `hash` atomically).
    fn audit_append(&self, e: AuditEntry) -> StoreResult<AuditEntry>;
    /// Entries with `seq > after`, ascending, at most `limit`.
    fn audit_list(&self, after: u64, limit: usize) -> StoreResult<Vec<AuditEntry>>;
    /// Last entry.
    fn audit_head(&self) -> StoreResult<Option<AuditHead>>;
    /// Lock `name` for `holder` until `now + ttl`; `false` if someone else holds it.
    fn try_lock(&self, name: &str, holder: &str, now: i64, ttl: i64) -> StoreResult<bool>;
    /// Releases one's own lock.
    fn unlock(&self, name: &str, holder: &str) -> StoreResult<()>;
    /// Sets a permission (e.g. emergency rollback) until `until`.
    fn set_flag(&self, name: &str, value: &str, until: i64) -> StoreResult<()>;
    /// Consumes a valid permission atomically.
    fn take_flag(&self, name: &str, now: i64) -> StoreResult<Option<String>>;
    /// Increments a counter.
    fn count(&self, key: &str, n: u64) -> StoreResult<()>;
    /// Counters with a prefix.
    fn counters(&self, prefix: &str) -> StoreResult<Vec<(String, u64)>>;
}

/// Checks and seals an entry after the given head (for implementations).
pub fn seal_entry(e: AuditEntry, head: Option<&AuditHead>) -> StoreResult<AuditEntry> {
    fsip_admin::audit::seal(e, head).map_err(|err| StoreError::Corrupt(err.to_string()))
}

/// Random ID (16 bytes, hex).
pub fn random_instance() -> String {
    let mut b = [0u8; 16];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    hex::encode(b)
}

/// Counts the `owner`s in a list without `except`.
pub fn other_owners(keys: &[AdminKeyInfo], except: &str) -> usize {
    keys.iter()
        .filter(|k| k.role == Role::Owner && k.key_id != except)
        .count()
}

#[derive(Debug, Default)]
struct MemInner {
    instance: Option<String>,
    keys: BTreeMap<String, AdminKeyInfo>,
    pairings: BTreeMap<String, PendingPairing>,
    audit: Vec<AuditEntry>,
    locks: BTreeMap<String, (String, i64)>,
    flags: BTreeMap<String, (String, i64)>,
    counters: BTreeMap<String, u64>,
}

/// In-memory [`AdminStore`] (tests).
#[derive(Debug, Default)]
pub struct MemoryAdminStore(Mutex<MemInner>);

impl MemoryAdminStore {
    fn lock(&self) -> StoreResult<MutexGuard<'_, MemInner>> {
        self.0
            .lock()
            .map_err(|_| StoreError::Backend("lock poisoned".into()))
    }

    /// Only for attack tests: access to the audit log to simulate tampering.
    #[doc(hidden)]
    pub fn tamper_audit(&self, f: impl FnOnce(&mut Vec<AuditEntry>)) -> StoreResult<()> {
        f(&mut self.lock()?.audit);
        Ok(())
    }
}

impl AdminStore for MemoryAdminStore {
    fn instance(&self) -> StoreResult<String> {
        Ok(self
            .lock()?
            .instance
            .get_or_insert_with(random_instance)
            .clone())
    }

    fn keys(&self) -> StoreResult<Vec<AdminKeyInfo>> {
        Ok(self.lock()?.keys.values().cloned().collect())
    }

    fn key(&self, key_id: &str) -> StoreResult<Option<AdminKeyInfo>> {
        Ok(self.lock()?.keys.get(key_id).cloned())
    }

    fn put_key(&self, k: &AdminKeyInfo) -> StoreResult<()> {
        self.lock()?.keys.insert(k.key_id.clone(), k.clone());
        Ok(())
    }

    fn remove_key(&self, key_id: &str) -> StoreResult<RemoveKey> {
        let mut g = self.lock()?;
        let Some(k) = g.keys.get(key_id) else {
            return Ok(RemoveKey::NotFound);
        };
        let all: Vec<AdminKeyInfo> = g.keys.values().cloned().collect();
        if k.role == Role::Owner && other_owners(&all, key_id) == 0 {
            return Ok(RemoveKey::LastOwner);
        }
        g.keys.remove(key_id);
        Ok(RemoveKey::Removed)
    }

    fn put_pairing(&self, code_hash: &str, p: &PendingPairing) -> StoreResult<()> {
        self.lock()?
            .pairings
            .insert(code_hash.to_owned(), p.clone());
        Ok(())
    }

    fn take_pairing(&self, code_hash: &str, now: i64) -> StoreResult<Option<PendingPairing>> {
        let mut g = self.lock()?;
        g.pairings.retain(|_, p| p.expires > now);
        Ok(g.pairings.remove(code_hash))
    }

    fn audit_append(&self, e: AuditEntry) -> StoreResult<AuditEntry> {
        let mut g = self.lock()?;
        let head = g.audit.last().map(|l| AuditHead {
            seq: l.seq,
            hash: l.hash.clone(),
        });
        let e = seal_entry(e, head.as_ref())?;
        g.audit.push(e.clone());
        Ok(e)
    }

    fn audit_list(&self, after: u64, limit: usize) -> StoreResult<Vec<AuditEntry>> {
        Ok(self
            .lock()?
            .audit
            .iter()
            .filter(|e| e.seq > after)
            .take(limit)
            .cloned()
            .collect())
    }

    fn audit_head(&self) -> StoreResult<Option<AuditHead>> {
        Ok(self.lock()?.audit.last().map(|l| AuditHead {
            seq: l.seq,
            hash: l.hash.clone(),
        }))
    }

    fn try_lock(&self, name: &str, holder: &str, now: i64, ttl: i64) -> StoreResult<bool> {
        let mut g = self.lock()?;
        match g.locks.get(name) {
            Some((h, until)) if h != holder && *until > now => Ok(false),
            _ => {
                g.locks
                    .insert(name.to_owned(), (holder.to_owned(), now + ttl));
                Ok(true)
            }
        }
    }

    fn unlock(&self, name: &str, holder: &str) -> StoreResult<()> {
        let mut g = self.lock()?;
        if g.locks.get(name).is_some_and(|(h, _)| h == holder) {
            g.locks.remove(name);
        }
        Ok(())
    }

    fn set_flag(&self, name: &str, value: &str, until: i64) -> StoreResult<()> {
        self.lock()?
            .flags
            .insert(name.to_owned(), (value.to_owned(), until));
        Ok(())
    }

    fn take_flag(&self, name: &str, now: i64) -> StoreResult<Option<String>> {
        let mut g = self.lock()?;
        Ok(match g.flags.remove(name) {
            Some((v, until)) if until > now => Some(v),
            _ => None,
        })
    }

    fn count(&self, key: &str, n: u64) -> StoreResult<()> {
        *self.lock()?.counters.entry(key.to_owned()).or_default() += n;
        Ok(())
    }

    fn counters(&self, prefix: &str) -> StoreResult<Vec<(String, u64)>> {
        Ok(self
            .lock()?
            .counters
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.clone(), *v))
            .collect())
    }
}

/// Behavior tests for every implementation.
#[cfg(test)]
pub(crate) fn contract(s: &dyn AdminStore) {
    use fsip_admin::proto::AuditResult;
    let i1 = s.instance().unwrap();
    assert_eq!(i1, s.instance().unwrap());
    let key = |id: &str, role: Role| AdminKeyInfo {
        key_id: id.into(),
        public: "p".into(),
        name: id.into(),
        role,
        items: vec![],
        added: "2027-01-01T00:00:00Z".into(),
        added_by: "local".into(),
    };
    s.put_key(&key("a", Role::Owner)).unwrap();
    s.put_key(&key("b", Role::Support)).unwrap();
    assert_eq!(s.keys().unwrap().len(), 2);
    assert_eq!(s.remove_key("a").unwrap(), RemoveKey::LastOwner);
    assert_eq!(s.remove_key("x").unwrap(), RemoveKey::NotFound);
    assert_eq!(s.remove_key("b").unwrap(), RemoveKey::Removed);
    assert!(s.key("b").unwrap().is_none());
    let p = PendingPairing {
        role: Role::Owner,
        items: vec![],
        expires: 100,
        created_by: "local".into(),
    };
    s.put_pairing("h1", &p).unwrap();
    s.put_pairing(
        "h2",
        &PendingPairing {
            expires: 40,
            ..p.clone()
        },
    )
    .unwrap();
    assert!(s.take_pairing("h2", 50).unwrap().is_none(), "expired");
    assert_eq!(s.take_pairing("h1", 50).unwrap(), Some(p));
    assert!(s.take_pairing("h1", 50).unwrap().is_none(), "only once");
    for i in 0..3 {
        let e = s
            .audit_append(AuditEntry {
                seq: 0,
                time: "t".into(),
                key_id: "a".into(),
                role: "owner".into(),
                action: format!("x{i}"),
                target: String::new(),
                result: AuditResult::Ok,
                detail: String::new(),
                ip: String::new(),
                prev: String::new(),
                hash: String::new(),
            })
            .unwrap();
        assert_eq!(e.seq, i + 1);
    }
    let all = s.audit_list(0, 100).unwrap();
    fsip_admin::audit::verify_chain(&all, None).unwrap();
    assert_eq!(s.audit_list(2, 100).unwrap().len(), 1);
    assert_eq!(s.audit_head().unwrap().unwrap().seq, 3);
    assert!(s.try_lock("publish", "i1", 10, 60).unwrap());
    assert!(!s.try_lock("publish", "i2", 20, 60).unwrap());
    assert!(s.try_lock("publish", "i2", 80, 60).unwrap(), "expired");
    s.unlock("publish", "i1").unwrap();
    assert!(
        !s.try_lock("publish", "i1", 81, 60).unwrap(),
        "foreign lock stays"
    );
    s.unlock("publish", "i2").unwrap();
    assert!(s.try_lock("publish", "i1", 82, 60).unwrap());
    s.set_flag("rollback", "reason", 100).unwrap();
    assert!(s.take_flag("rollback", 200).unwrap().is_none());
    s.set_flag("rollback", "reason", 100).unwrap();
    assert_eq!(
        s.take_flag("rollback", 50).unwrap().as_deref(),
        Some("reason")
    );
    assert!(s.take_flag("rollback", 50).unwrap().is_none());
    s.count("dl:x:2027-01-01", 2).unwrap();
    s.count("dl:x:2027-01-01", 1).unwrap();
    s.count("other", 1).unwrap();
    assert_eq!(
        s.counters("dl:").unwrap(),
        vec![("dl:x:2027-01-01".to_owned(), 3)]
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn in_memory_storage() {
        super::contract(&super::MemoryAdminStore::default());
    }
}
