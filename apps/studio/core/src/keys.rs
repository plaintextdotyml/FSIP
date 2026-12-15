//! Keys: overview, rotation, publisher delegations, admin keys and
//! devices, audit log (with a stored head against a replaced chain).

use fsip_admin::proto::{AdminKeyInfo, AuditEntry, PairingCodeRequest, PairingCodeResponse, Role};
use fsip_cli::commands::{delegate, keys};
use fsip_cli::keystore::KeyFile;
use serde::Serialize;

use crate::Studio;
use crate::error::{Result, StudioError, invalid};

/// A key of a role.
#[derive(Debug, Clone, Serialize)]
pub struct KeyRow {
    /// Role.
    pub role: String,
    /// Key ID.
    pub key_id: String,
    /// Threshold of the role.
    pub threshold: u32,
    /// Stored on this computer.
    pub local: bool,
    /// Belongs to the server (online key).
    pub server: bool,
}

/// Overview.
#[derive(Debug, Clone, Serialize)]
pub struct KeysOverview {
    /// Root version.
    pub root_version: u64,
    /// Expiry.
    pub root_expires: String,
    /// Keys.
    pub keys: Vec<KeyRow>,
    /// Delegations (name, keys, content).
    pub delegations: Vec<DelegationRow>,
}

/// Delegation.
#[derive(Debug, Clone, Serialize)]
pub struct DelegationRow {
    /// Name.
    pub name: String,
    /// Key IDs.
    pub keys: Vec<String>,
    /// Content.
    pub items: Vec<String>,
}

/// Audit log.
#[derive(Debug, Clone, Serialize)]
pub struct AuditView {
    /// Entries, newest first.
    pub entries: Vec<AuditEntry>,
    /// Chain verified (including the stored head).
    pub intact: bool,
    /// Reason, if not.
    pub problem: Option<String>,
}

impl Studio {
    /// Key overview.
    pub async fn keys(&self) -> Result<KeysOverview> {
        let online: Vec<String> = match self.client().await {
            Ok(c) => c
                .info()
                .await
                .map(|i| i.online.into_iter().map(|k| k.key_id).collect())
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        self.with(|o| {
            let (n, _, root) = o.p.latest_root()?;
            let r = &root.roles;
            let mut rows = Vec::new();
            let mut roles = vec![
                ("root", &r.root),
                ("targets", &r.targets),
                ("snapshot", &r.snapshot),
                ("timestamp", &r.timestamp),
            ];
            if let Some(e) = &r.entitlements {
                roles.push(("entitlements", e));
            }
            for (role, rk) in roles {
                for id in &rk.keyids {
                    let local = if role == "root" {
                        (1..=64).any(|i| {
                            fsip_cli::fsutil::read_json::<KeyFile>(&o.p.root_key_path(i))
                                .is_ok_and(|f| f.key_id == *id)
                        })
                    } else {
                        fsip_cli::fsutil::read_json::<KeyFile>(&o.p.key_path(role))
                            .is_ok_and(|f| f.key_id == *id)
                    };
                    rows.push(KeyRow {
                        role: role.into(),
                        key_id: id.to_string(),
                        threshold: rk.threshold,
                        local,
                        server: online.contains(&id.to_string()),
                    });
                }
            }
            Ok(KeysOverview {
                root_version: n,
                root_expires: root.expires.to_string(),
                keys: rows,
                delegations: root
                    .delegations
                    .iter()
                    .map(|d| DelegationRow {
                        name: d.name.clone(),
                        keys: d.keyids.iter().map(ToString::to_string).collect(),
                        items: d.items.iter().map(ToString::to_string).collect(),
                    })
                    .collect(),
            })
        })
        .await
    }

    /// Rotates the keys of a role (new root version; needs root keys).
    pub async fn rotate(&self, role: &str) -> Result<u64> {
        let (p, pass, _, _) = self.snapshot().await?;
        let role = role.to_owned();
        tokio::task::spawn_blocking(move || {
            let r = keys::rotate(
                &p,
                &role,
                &mut fsip_cli::keystore::Passphrases::fixed(&pass),
            )?;
            Ok(r.root_version)
        })
        .await
        .map_err(|e| StudioError::new("io", e.to_string()))?
    }

    /// Delegation to a publisher key.
    pub async fn add_delegation(&self, name: &str, key: &str, items: Vec<String>) -> Result<u64> {
        self.with(|o| {
            let entry = delegate::parse_public_key(key.trim())
                .map_err(|e| crate::StudioError::from(e).with("field", "key"))?;
            let items = items
                .iter()
                .map(|i| fsip_cli::project::parse_item_id(i.trim()))
                .collect::<fsip_cli::Result<Vec<_>>>()?;
            if name.trim().is_empty() || items.is_empty() {
                return Err(invalid("name and items required").with("field", "name"));
            }
            let spec = delegate::DelegationSpec {
                name: name.trim().to_owned(),
                keys: vec![entry],
                items,
                threshold: 1,
            };
            Ok(delegate::add(&o.p, &spec, &mut o.pw())?)
        })
        .await
    }

    /// Remove a delegation.
    pub async fn remove_delegation(&self, name: &str) -> Result<u64> {
        self.with(|o| Ok(delegate::remove(&o.p, name, &mut o.pw())?))
            .await
    }

    /// Admin keys on the server.
    pub async fn admin_keys(&self) -> Result<Vec<AdminKeyInfo>> {
        Ok(self.client().await?.keys().await?)
    }

    /// Remove an admin key.
    pub async fn remove_admin_key(&self, key_id: &str) -> Result<()> {
        Ok(self.client().await?.remove_key(key_id).await?)
    }

    /// Pairing code for another device.
    pub async fn pairing_code(
        &self,
        role: &str,
        items: Vec<String>,
        minutes: u32,
    ) -> Result<PairingCodeResponse> {
        let role = Role::parse(role).ok_or_else(|| invalid("role").with("field", "role"))?;
        Ok(self
            .client()
            .await?
            .pairing_code(&PairingCodeRequest {
                role,
                items,
                minutes,
            })
            .await?)
    }

    /// Audit log with verification of the chain against the stored head.
    pub async fn audit(&self) -> Result<AuditView> {
        let c = self.client().await?;
        let mut all = Vec::new();
        let mut after = 0;
        loop {
            let page = c.audit(after, 1000).await?;
            let Some(l) = page.entries.last() else { break };
            after = l.seq;
            let n = page.entries.len();
            all.extend(page.entries);
            if n < 1000 {
                break;
            }
        }
        let anchor = self.with(|o| Ok(o.meta.audit_head.clone())).await?;
        let verdict = fsip_admin::audit::verify_chain(&all, anchor.as_ref());
        if verdict.is_ok() {
            if let Some(l) = all.last() {
                let head = fsip_admin::proto::AuditHead {
                    seq: l.seq,
                    hash: l.hash.clone(),
                };
                self.with(|o| {
                    o.meta.audit_head = Some(head);
                    o.save_meta()
                })
                .await?;
            }
        }
        all.reverse();
        Ok(AuditView {
            entries: all,
            intact: verdict.is_ok(),
            problem: verdict.err().map(|e| e.to_string()),
        })
    }
}
