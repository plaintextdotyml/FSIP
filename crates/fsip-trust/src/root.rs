//! Root chain (spec §4): first contact and update `root/{n+1}`.

use fsip_protocol::{
    Delegation, Envelope, ItemId, PayloadKind, RoleName, Root, ServerId, Sha256Hash, UtcTime,
    payload_type,
};

use crate::dsse::{KeySet, check_payload_type};
use crate::error::{Result, TrustError};
use crate::keys::PublicKey;
use crate::origins::origin_allowed;

/// Verified root with the server ID it belongs to.
#[derive(Debug, Clone)]
pub struct TrustedRoot {
    root: Root,
    payload: Vec<u8>,
    server_id: ServerId,
}

impl TrustedRoot {
    /// First contact (spec §4): fetch and verify `root/1.json`.
    ///
    /// * `payloadType` is `root`,
    /// * the SHA-256 of the **payload** is the expected server ID (from `fsip.json`
    ///   or an independent source),
    /// * `version == 1`, structural rules satisfied,
    /// * signed by its own root threshold.
    pub fn bootstrap(root1_file: &[u8], expected: &ServerId) -> Result<Self> {
        let env = Envelope::from_slice(root1_file)?;
        check_payload_type(&env, payload_type::ROOT)?;
        let payload = env.payload_bytes()?;
        let actual = ServerId::from_root1_payload(&payload);
        if actual != *expected {
            return Err(TrustError::ServerIdMismatch {
                expected: *expected,
                actual,
            });
        }
        let root = parse_root(&payload)?;
        if root.version != 1 {
            return Err(TrustError::RootVersion {
                expected: 1,
                found: root.version,
            });
        }
        role_keys(&root, RoleName::Root)?.verify_threshold(&env)?;
        Ok(Self {
            root,
            payload,
            server_id: actual,
        })
    }

    /// Loads a previously verified root from local storage (without re-checking
    /// signatures; the store is trusted, appendix B2).
    pub fn from_stored(payload: &[u8], server_id: ServerId) -> Result<Self> {
        let root = parse_root(payload)?;
        Ok(Self {
            root,
            payload: payload.to_vec(),
            server_id,
        })
    }

    /// Verifies `root/{n+1}.json` (spec §4): `version` exactly +1, signed by the threshold
    /// of the previous **and** the new root. Returns the new root; `self`
    /// stays unchanged (last verified state).
    pub fn update(&self, next_file: &[u8]) -> Result<Self> {
        let env = Envelope::from_slice(next_file)?;
        check_payload_type(&env, payload_type::ROOT)?;
        role_keys(&self.root, RoleName::Root)?.verify_threshold(&env)?;
        let payload = env.payload_bytes()?;
        let next = parse_root(&payload)?;
        let expected = self.root.version.saturating_add(1);
        if next.version != expected {
            return Err(TrustError::RootVersion {
                expected,
                found: next.version,
            });
        }
        role_keys(&next, RoleName::Root)?.verify_threshold(&env)?;
        Ok(Self {
            root: next,
            payload,
            server_id: self.server_id,
        })
    }

    /// Applies several versions in order (until the server returns 404/403).
    pub fn update_chain<'a>(&self, files: impl IntoIterator<Item = &'a [u8]>) -> Result<Self> {
        let mut cur = self.clone();
        for f in files {
            cur = cur.update(f)?;
        }
        Ok(cur)
    }

    /// Checks expiry. Only a new version fixes an expired `root`.
    pub fn ensure_not_expired(&self, now: UtcTime) -> Result<()> {
        if now >= self.root.expires {
            return Err(TrustError::Expired {
                what: "root",
                expires: self.root.expires,
                now,
            });
        }
        Ok(())
    }

    /// Die Root.
    pub fn root(&self) -> &Root {
        &self.root
    }

    /// Payload bytes (for storage).
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Payload hash.
    pub fn payload_hash(&self) -> Sha256Hash {
        Sha256Hash::of(&self.payload)
    }

    /// Server-ID.
    pub fn server_id(&self) -> ServerId {
        self.server_id
    }

    /// Version.
    pub fn version(&self) -> u64 {
        self.root.version
    }

    /// Keys of a role.
    pub fn role(&self, role: RoleName) -> Result<KeySet> {
        role_keys(&self.root, role)
    }

    /// Keys for a file kind (via [`PayloadKind::role`]).
    pub fn role_for(&self, kind: PayloadKind) -> Result<KeySet> {
        let role = kind.role().ok_or_else(|| TrustError::PayloadType {
            expected: "file with role".into(),
            found: kind.media_type().into(),
        })?;
        self.role(role)
    }

    /// Delegation and its keys for an item.
    pub fn delegation_for(&self, item: &ItemId) -> Result<Option<(&Delegation, KeySet)>> {
        match self.root.delegation_for(item) {
            None => Ok(None),
            Some(d) => {
                let keys = d
                    .keyids
                    .iter()
                    .map(|id| lookup_key(&self.root, id))
                    .collect::<Result<Vec<_>>>()?;
                Ok(Some((
                    d,
                    KeySet::new(format!("delegation {}", d.name), keys, d.threshold)?,
                )))
            }
        }
    }

    /// Is the address listed in `origins` (spec §4)? `port` is `None` for the default port.
    pub fn check_origin(&self, host: &str, port: Option<u16>) -> Result<()> {
        if origin_allowed(&self.root.origins, host, port) {
            Ok(())
        } else {
            let shown = match port {
                Some(p) => format!("{host}:{p}"),
                None => host.to_owned(),
            };
            Err(TrustError::OriginNotAllowed(shown))
        }
    }
}

fn parse_root(payload: &[u8]) -> Result<Root> {
    let root: Root = serde_json::from_slice(payload).map_err(fsip_protocol::ProtocolError::from)?;
    root.validate_structure()?;
    Ok(root)
}

fn lookup_key(root: &Root, id: &fsip_protocol::KeyId) -> Result<PublicKey> {
    let entry = root
        .keys
        .get(id)
        .ok_or_else(|| TrustError::InvalidKey(format!("key {id} missing in keys")))?;
    PublicKey::from_entry(id, entry)
}

fn role_keys(root: &Root, role: RoleName) -> Result<KeySet> {
    let r = root.roles.get(role).ok_or(TrustError::RoleMissing(role))?;
    let keys = r
        .keyids
        .iter()
        .map(|id| lookup_key(root, id))
        .collect::<Result<Vec<_>>>()?;
    KeySet::new(role.as_str(), keys, r.threshold)
}
