//! `fsip keys`: list and rotate keys (new root version, spec §4).
//!
//! A rotation creates `root/{n+1}.json`, signed by the threshold of the old and
//! the new root (for online roles these are the same root keys). Afterwards
//! `fsip publish` signs everything affected with the new key. Clients first fetch
//! the new root (spec §4 step 1) and then verify with the new keys;
//! there is no outage. When rotating `targets`, all release
//! manifests are re-signed as well (content and `seq` stay the same).

use std::path::Path;

use fsip_protocol::{Envelope, KeyId, PayloadKind, ReleaseList, RoleKeys, Root, UtcTime};
use fsip_trust::KeyPair;
use fsip_trust::sign::sign_json;

use crate::error::{CliError, IoContext, Result};
use crate::fsutil;
use crate::keystore::{KeyFile, Passphrases, SaveKeyFile};
use crate::project::{ONLINE_ROLES, Project};

/// Result of a rotation.
#[derive(Debug, Clone)]
pub struct RotateReport {
    /// Role.
    pub role: String,
    /// Replaced keys.
    pub old: Vec<KeyId>,
    /// New keys.
    pub new: Vec<KeyId>,
    /// Neue Root-Version.
    pub root_version: u64,
}

fn role_mut<'a>(root: &'a mut Root, role: &str) -> Result<&'a mut RoleKeys> {
    Ok(match role {
        "root" => &mut root.roles.root,
        "targets" => &mut root.roles.targets,
        "snapshot" => &mut root.roles.snapshot,
        "timestamp" => &mut root.roles.timestamp,
        "entitlements" => root
            .roles
            .entitlements
            .as_mut()
            .ok_or_else(|| CliError::Usage("root has no entitlements role".into()))?,
        other => {
            return Err(CliError::Usage(format!(
                "unknown role {other} (root, {})",
                ONLINE_ROLES.join(", ")
            )));
        }
    })
}

/// Keep only keys still in use in `keys`.
fn prune_keys(root: &mut Root) {
    let mut used: Vec<KeyId> = Vec::new();
    let r = &root.roles;
    for rk in [&r.root, &r.targets, &r.snapshot, &r.timestamp]
        .into_iter()
        .chain(r.entitlements.as_ref())
    {
        used.extend(rk.keyids.iter().copied());
    }
    for d in &root.delegations {
        used.extend(d.keyids.iter().copied());
    }
    root.keys.retain(|k, _| used.contains(k));
}

fn retire(p: &Project, from: &Path, role: &str, id: &KeyId) -> Result<()> {
    let dir = p.retired_dir();
    fsutil::ensure_dir(&dir)?;
    let hex = id.to_string();
    let to = dir.join(format!("{role}-{}.key.json", hex.get(..16).unwrap_or(&hex)));
    std::fs::rename(from, &to).at(from)
}

/// Rotates the keys of a role.
pub fn rotate(p: &Project, role: &str, pw: &mut Passphrases) -> Result<RotateReport> {
    let (n, _, old_root) = p.latest_root()?;
    let old_root_keys = p.root_keys(pw)?;
    if old_root_keys.len() < old_root.roles.root.threshold as usize {
        return Err(CliError::Key(format!(
            "only {} of {} required root keys present",
            old_root_keys.len(),
            old_root.roles.root.threshold
        )));
    }
    let mut root = old_root.clone();
    root.version = n + 1;
    root.expires =
        UtcTime::now_system().plus_seconds(i64::from(p.config.root.expires_days) * 86_400);
    let old_ids = role_mut(&mut root, role)?.keyids.clone();
    let count = old_ids.len().max(1);
    let new_keys: Vec<KeyPair> = (0..count).map(|_| KeyPair::generate()).collect();
    {
        let rk = role_mut(&mut root, role)?;
        rk.keyids = new_keys.iter().map(KeyPair::key_id).collect();
    }
    for k in &new_keys {
        root.keys.insert(k.key_id(), k.public_entry());
    }
    prune_keys(&mut root);

    // Signatures: old root threshold and (for a root rotation) the new one.
    let mut signers: Vec<&KeyPair> = old_root_keys.iter().collect();
    if role == "root" {
        signers.extend(new_keys.iter());
    }
    let signed = sign_json(PayloadKind::Root, &root, &signers)?;
    // First verify like a client, then write.
    let trusted = fsip_trust::TrustedRoot::from_stored(
        &fsip_protocol::Envelope::from_slice(&fsutil::read(&p.root_path(n))?)?.payload_bytes()?,
        p.server_id()?,
    )?;
    trusted.update(&signed.file)?;

    // Key files: create new ones, retire old ones.
    let kdf = p.config.keys.kdf;
    let pass = pw.get(role, false)?;
    if role == "root" {
        let mut idx = 1;
        for (i, old) in old_root_keys.iter().enumerate() {
            let path = p.root_key_path(i + 1);
            if path.exists() {
                retire(p, &path, "root", &old.key_id())?;
            }
        }
        for k in &new_keys {
            KeyFile::seal("root", k, &pass, kdf)?.save(&p.root_key_path(idx))?;
            idx += 1;
        }
    } else {
        let path = p.key_path(role);
        let new = new_keys
            .first()
            .ok_or_else(|| CliError::Key("no new key".into()))?;
        let file = KeyFile::seal(role, new, &pass, kdf)?;
        if path.exists() {
            if let Some(old) = old_ids.first() {
                retire(p, &path, role, old)?;
            }
        }
        file.save(&path)?;
    }
    fsutil::write_atomic(&p.root_path(n + 1), &signed.file)?;
    if role == "targets" {
        if let Some(k) = new_keys.first() {
            resign_manifests(p, k, &old_ids)?;
        }
    }
    Ok(RotateReport {
        role: role.to_owned(),
        old: old_ids,
        new: new_keys.iter().map(KeyPair::key_id).collect(),
        root_version: n + 1,
    })
}

/// Re-signs all release manifest heads with the new `targets` key
/// (content unchanged) and enters the new hashes into the release lists.
/// Publisher signatures (delegation) are kept; only those of the
/// replaced `targets` keys are replaced.
fn resign_manifests(p: &Project, key: &KeyPair, old_targets: &[KeyId]) -> Result<usize> {
    let mut count = 0;
    for id in p.item_ids()? {
        let path = p.releases_path(&id);
        let Some(mut list) = fsutil::read_json_opt::<ReleaseList>(&path)? else {
            continue;
        };
        for t in list.releases.iter_mut().flat_map(|r| r.targets.iter_mut()) {
            let bytes = fsutil::read(&p.manifest_path(&t.manifest))?;
            let mut env = Envelope::from_slice(&bytes)?;
            let old: Vec<String> = old_targets.iter().map(ToString::to_string).collect();
            env.signatures.retain(|s| !old.contains(&s.keyid));
            fsip_trust::dsse::add_signature(&mut env, key)?;
            let file = env.to_vec()?;
            t.manifest = fsip_protocol::Sha256Hash::of(&file);
            fsutil::write_if_missing(&p.manifest_path(&t.manifest), &file)?;
            count += 1;
        }
        fsutil::write_json_pretty(&path, &list)?;
    }
    Ok(count)
}

/// Overview: roles, key IDs, available key files, root expiry.
pub fn list(p: &Project) -> Result<String> {
    let (n, _, root) = p.latest_root()?;
    let mut s = format!(
        "Server ID {}\nRoot v{n}, valid until {}, origins {}\n",
        p.server_id()?,
        root.expires,
        root.origins.join(", ")
    );
    let r = &root.roles;
    let mut rows: Vec<(&str, &RoleKeys)> = vec![
        ("root", &r.root),
        ("targets", &r.targets),
        ("snapshot", &r.snapshot),
        ("timestamp", &r.timestamp),
    ];
    if let Some(e) = &r.entitlements {
        rows.push(("entitlements", e));
    }
    for (role, rk) in rows {
        for id in &rk.keyids {
            let local = if role == "root" {
                (1..=64).any(|i| {
                    fsutil::read_json::<KeyFile>(&p.root_key_path(i)).is_ok_and(|f| f.key_id == *id)
                })
            } else {
                fsutil::read_json::<KeyFile>(&p.key_path(role)).is_ok_and(|f| f.key_id == *id)
            };
            s.push_str(&format!(
                "  {role:<13} {id}  (threshold {}){}\n",
                rk.threshold,
                if local { "" } else { "  [not on this machine]" }
            ));
        }
    }
    Ok(s)
}

/// Adds a foreign public key to an online role
/// (spec §14: the server's online key for `timestamp` or `snapshot`; the threshold
/// stays). New root version, signed by the root threshold. If the key is
/// already in the role, nothing happens (`None`).
pub fn add_role_key(
    p: &Project,
    role: &str,
    key: &fsip_protocol::PublicKeyEntry,
    pw: &mut Passphrases,
) -> Result<Option<u64>> {
    if !matches!(role, "timestamp" | "snapshot") {
        return Err(CliError::Usage(format!(
            "only online roles (timestamp, snapshot) may get a server key, not {role}"
        )));
    }
    let id =
        fsip_trust::PublicKey::from_entry(&KeyId::from_public_key(&public_bytes(key)?), key)?.id();
    change_root(p, pw, |root| {
        let rk = role_mut(root, role)?;
        if rk.keyids.contains(&id) {
            return Ok(false);
        }
        rk.keyids.push(id);
        root.keys.insert(id, key.clone());
        Ok(true)
    })
}

/// Removes a key from an online role (e.g. server replaced). The
/// last key of a role stays.
pub fn remove_role_key(
    p: &Project,
    role: &str,
    id: &KeyId,
    pw: &mut Passphrases,
) -> Result<Option<u64>> {
    change_root(p, pw, |root| {
        let rk = role_mut(root, role)?;
        if !rk.keyids.contains(id) {
            return Ok(false);
        }
        if rk.keyids.len() <= rk.threshold as usize {
            return Err(CliError::Usage(format!(
                "role {role} would then have too few keys for its threshold"
            )));
        }
        rk.keyids.retain(|k| k != id);
        prune_keys(root);
        Ok(true)
    })
}

fn public_bytes(key: &fsip_protocol::PublicKeyEntry) -> Result<[u8; 32]> {
    use base64::Engine;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(key.public.as_bytes())
        .map_err(|_| CliError::Key("public key: not Base64".into()))?;
    raw.try_into()
        .map_err(|_| CliError::Key("public key: not 32 bytes".into()))
}

/// New root version with one change; signed by the available root keys
/// (threshold of the old = new root) and verified like a client before it is written.
fn change_root(
    p: &Project,
    pw: &mut Passphrases,
    change: impl FnOnce(&mut Root) -> Result<bool>,
) -> Result<Option<u64>> {
    let (n, _, old_root) = p.latest_root()?;
    let mut root = old_root.clone();
    if !change(&mut root)? {
        return Ok(None);
    }
    let keys = p.root_keys(pw)?;
    if keys.len() < old_root.roles.root.threshold as usize {
        return Err(CliError::Key(format!(
            "only {} of {} required root keys present",
            keys.len(),
            old_root.roles.root.threshold
        )));
    }
    root.version = n + 1;
    root.expires =
        UtcTime::now_system().plus_seconds(i64::from(p.config.root.expires_days) * 86_400);
    let signers: Vec<&KeyPair> = keys.iter().collect();
    let signed = sign_json(PayloadKind::Root, &root, &signers)?;
    let trusted = fsip_trust::TrustedRoot::from_stored(
        &Envelope::from_slice(&fsutil::read(&p.root_path(n))?)?.payload_bytes()?,
        p.server_id()?,
    )?;
    trusted.update(&signed.file)?;
    fsutil::write_atomic(&p.root_path(n + 1), &signed.file)?;
    Ok(Some(n + 1))
}
