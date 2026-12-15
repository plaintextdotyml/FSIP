//! Audit log as a hash chain (spec §14): `hash = SHA-256("fsip-audit-v1\n" + prev + "\n"
//! + JCS(entry without hash))`; `prev` of the first entry is 64 zeros.

use sha2::{Digest, Sha256};

use crate::AdminError;
use crate::proto::{AuditEntry, AuditHead};

/// `prev` of the first entry.
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// Hash of an entry (the `hash` field is ignored).
pub fn entry_hash(e: &AuditEntry) -> Result<String, AdminError> {
    let mut v = serde_json::to_value(e).map_err(|err| AdminError::Audit(err.to_string()))?;
    if let Some(o) = v.as_object_mut() {
        o.remove("hash");
    }
    let canon =
        fsip_protocol::jcs::canonicalize(&v).map_err(|err| AdminError::Audit(err.to_string()))?;
    let mut h = Sha256::new();
    h.update(b"fsip-audit-v1\n");
    h.update(e.prev.as_bytes());
    h.update(b"\n");
    h.update(&canon);
    Ok(hex::encode(h.finalize()))
}

/// Sets `seq`, `prev` and `hash` for a new entry after `head`.
pub fn seal(mut e: AuditEntry, head: Option<&AuditHead>) -> Result<AuditEntry, AdminError> {
    e.seq = head.map_or(1, |h| h.seq + 1);
    e.prev = head.map_or_else(|| GENESIS.to_owned(), |h| h.hash.clone());
    e.hash = entry_hash(&e)?;
    Ok(e)
}

/// Checks a gapless sequence of entries. `anchor` is the last seen
/// head (e.g. stored in the tool): it must occur in the sequence or
/// immediately precede it; otherwise the chain was replaced.
pub fn verify_chain(entries: &[AuditEntry], anchor: Option<&AuditHead>) -> Result<(), AdminError> {
    let mut prev: Option<&AuditEntry> = None;
    for e in entries {
        if entry_hash(e)? != e.hash {
            return Err(AdminError::Audit(format!(
                "entry {}: hash does not match",
                e.seq
            )));
        }
        match prev {
            Some(p) if e.seq != p.seq + 1 || e.prev != p.hash => {
                return Err(AdminError::Audit(format!("entry {}: chain broken", e.seq)));
            }
            None if e.seq == 1 && e.prev != GENESIS => {
                return Err(AdminError::Audit("entry 1: wrong start".into()));
            }
            _ => {}
        }
        prev = Some(e);
    }
    if let (Some(a), Some(first)) = (anchor, entries.first()) {
        let covered = entries.iter().any(|e| e.seq == a.seq && e.hash == a.hash)
            || (first.seq == a.seq + 1 && first.prev == a.hash);
        let before = first.seq > a.seq + 1;
        if !covered && !before {
            return Err(AdminError::Audit(format!(
                "stored state {} missing from the chain (replaced or truncated)",
                a.seq
            )));
        }
    }
    if let (Some(a), Some(last)) = (anchor, entries.last()) {
        if last.seq < a.seq {
            return Err(AdminError::Audit(format!(
                "chain ends at {}, but {} was already seen",
                last.seq, a.seq
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::AuditResult;

    fn draft(action: &str) -> AuditEntry {
        AuditEntry {
            seq: 0,
            time: "2027-01-01T00:00:00Z".into(),
            key_id: "local".into(),
            role: "owner".into(),
            action: action.into(),
            target: String::new(),
            result: AuditResult::Ok,
            detail: String::new(),
            ip: "127.0.0.1".into(),
            prev: String::new(),
            hash: String::new(),
        }
    }

    fn chain(n: usize) -> Vec<AuditEntry> {
        let mut out: Vec<AuditEntry> = Vec::new();
        for i in 0..n {
            let head = out.last().map(|e| AuditHead {
                seq: e.seq,
                hash: e.hash.clone(),
            });
            out.push(seal(draft(&format!("a{i}")), head.as_ref()).unwrap());
        }
        out
    }

    #[test]
    fn chain_and_tampering() {
        let c = chain(5);
        verify_chain(&c, None).unwrap();
        let head = AuditHead {
            seq: 3,
            hash: c[2].hash.clone(),
        };
        verify_chain(&c, Some(&head)).unwrap();
        verify_chain(&c[3..], Some(&head)).unwrap();
        // Content changed.
        let mut bad = c.clone();
        bad[1].result = AuditResult::Denied;
        assert!(verify_chain(&bad, None).is_err());
        // Entry removed.
        let mut gap = c.clone();
        gap.remove(2);
        assert!(verify_chain(&gap, None).is_err());
        // A rebuilt chain no longer matches the stored head.
        let other = chain(5).into_iter().map(|mut e| {
            e.detail = "neu".into();
            e
        });
        let mut rebuilt: Vec<AuditEntry> = Vec::new();
        for e in other {
            let head = rebuilt.last().map(|x| AuditHead {
                seq: x.seq,
                hash: x.hash.clone(),
            });
            rebuilt.push(seal(e, head.as_ref()).unwrap());
        }
        verify_chain(&rebuilt, None).unwrap();
        assert!(verify_chain(&rebuilt, Some(&head)).is_err());
        // Truncated.
        assert!(verify_chain(&c[..2], Some(&head)).is_err());
    }
}
