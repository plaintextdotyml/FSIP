//! Startup checks: does what the server is supposed to sign match what it serves?
//!
//! Runs on construction with a static directory. A server whose
//! `entitlements` key is not in the root would sign heads that every
//! client rejects; this should show up at startup, not with the first customer.

use std::path::Path;

use fsip_protocol::{Envelope, Root, ServerId};
use fsip_trust::KeyPair;

/// Startup check errors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StartupError {
    /// File missing or unreadable.
    #[error("{0}")]
    Read(String),
    /// Server ID does not match `root/1.json`.
    #[error("server_id {configured} does not match root/1.json ({actual})")]
    ServerId {
        /// Configured.
        configured: String,
        /// From the file.
        actual: String,
    },
    /// Key not in the `entitlements` role of the newest root.
    #[error(
        "key {0} is not in the entitlements role of the root; heads would be \
         invalid for clients (fsip keys export --role entitlements)"
    )]
    EntitlementsKey(String),
}

fn payload_of(what: &str, bytes: &[u8]) -> Result<Vec<u8>, StartupError> {
    Envelope::from_slice(bytes)
        .and_then(|e| e.payload_bytes())
        .map_err(|e| StartupError::Read(format!("{what}: {e}")))
}

/// Checks the server ID and `entitlements` key against the root files
/// (`roots[0]` = `root/1.json`, ascending). Empty list: nothing to check.
pub fn check_roots(
    roots: &[Vec<u8>],
    server_id: &ServerId,
    entitlements_key: &KeyPair,
    check_entitlements: bool,
) -> Result<(), StartupError> {
    let (Some(first), Some(last)) = (roots.first(), roots.last()) else {
        // No published directory (e.g. only dynamic profiles).
        return Ok(());
    };
    let actual = ServerId::from_root1_payload(&payload_of("root/1.json", first)?);
    if actual != *server_id {
        return Err(StartupError::ServerId {
            configured: server_id.to_string(),
            actual: actual.to_string(),
        });
    }
    let n = roots.len();
    let root: Root = serde_json::from_slice(&payload_of("root", last)?)
        .map_err(|e| StartupError::Read(format!("root/{n}.json: {e}")))?;
    if check_entitlements {
        let id = entitlements_key.key_id();
        let listed = root
            .roles
            .entitlements
            .as_ref()
            .is_some_and(|r| r.keyids.contains(&id));
        if !listed {
            return Err(StartupError::EntitlementsKey(id.to_string()));
        }
    }
    Ok(())
}

/// Maximum number of root versions read.
const MAX_ROOTS: u64 = 10_000;

/// Like [`check_roots`], files from `<root_dir>/root/{n}.json`.
pub fn check_published_root(
    root_dir: &Path,
    server_id: &ServerId,
    entitlements_key: &KeyPair,
    check_entitlements: bool,
) -> Result<(), StartupError> {
    let mut roots = Vec::new();
    for n in 1..=MAX_ROOTS {
        let p = root_dir.join(format!("root/{n}.json"));
        match std::fs::read(&p) {
            Ok(b) => roots.push(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(StartupError::Read(format!("{}: {e}", p.display()))),
        }
    }
    check_roots(&roots, server_id, entitlements_key, check_entitlements)
}

/// Like [`check_roots`], files from a [`crate::blob::BlobStore`] under `pub_base`.
pub async fn check_blob_roots(
    store: &dyn crate::blob::BlobStore,
    pub_base: &str,
    server_id: &ServerId,
    entitlements_key: &KeyPair,
    check_entitlements: bool,
) -> Result<(), StartupError> {
    let mut roots = Vec::new();
    for n in 1..=MAX_ROOTS {
        let path = format!("{}/root/{n}.json", pub_base.trim_matches('/'));
        let p = crate::blob::BlobPath::parse(&path)
            .ok_or_else(|| StartupError::Read(format!("invalid path {path}")))?;
        match store.get(&p).await {
            Ok(Some(b)) => roots.push(b),
            Ok(None) => break,
            Err(e) => return Err(StartupError::Read(format!("{path}: {e}"))),
        }
    }
    check_roots(&roots, server_id, entitlements_key, check_entitlements)
}
