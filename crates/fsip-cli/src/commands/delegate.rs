//! `fsip delegate`: delegate items to publisher keys (spec §4).
//!
//! A delegation lives in the root: for the named items, release
//! manifests MUST additionally be signed by the publisher. A hacked server (or
//! a stolen `targets` key) therefore cannot inject foreign builds.
//! Every change creates a new root version, signed by the root threshold.

use std::path::Path;

use base64::Engine as _;
use fsip_protocol::{Delegation, ItemId, KeyId, PayloadKind, PublicKeyEntry, Root, UtcTime};
use fsip_trust::KeyPair;
use fsip_trust::sign::sign_json;

use crate::error::{CliError, Result};
use crate::fsutil;
use crate::keystore::{KeyFile, Passphrases, SaveKeyFile};
use crate::project::Project;

/// Passphrase scope for publisher keys (`FSIP_PASSPHRASE_PUBLISHER`).
pub const PUBLISHER_SCOPE: &str = "publisher";

/// Role name in publisher key files (AAD).
pub const PUBLISHER_ROLE: &str = "publisher";

/// Neue Delegation.
#[derive(Debug, Clone)]
pub struct DelegationSpec {
    /// Display name (unique).
    pub name: String,
    /// Public keys.
    pub keys: Vec<PublicKeyEntry>,
    /// Threshold.
    pub threshold: u32,
    /// Items.
    pub items: Vec<ItemId>,
}

/// Reads a public key: Base64 (32 bytes) or a file
/// (`fsip-key-v1` from `fsip delegate keygen`, or one line of Base64).
pub fn parse_public_key(input: &str) -> Result<PublicKeyEntry> {
    let path = Path::new(input);
    let text = if path.is_file() {
        String::from_utf8(fsutil::read(path)?)
            .map_err(|_| CliError::Usage(format!("{input}: not text")))?
    } else {
        input.to_owned()
    };
    let t = text.trim();
    let b64 = if t.starts_with('{') {
        KeyFile::from_slice(t.as_bytes())?.public
    } else {
        t.to_owned()
    };
    let raw: [u8; 32] = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| {
            CliError::Usage(format!("{input}: not an Ed25519 key (Base64, 32 bytes)"))
        })?;
    Ok(PublicKeyEntry::ed25519(&raw))
}

/// Creates a publisher key (sealed, scope `publisher`).
/// Returns the key ID and the public key (Base64).
pub fn keygen(
    out: &Path,
    kdf: crate::keystore::KdfParams,
    pw: &mut Passphrases,
) -> Result<(KeyId, String)> {
    if out.exists() {
        return Err(CliError::Usage(format!(
            "{} already exists (not overwritten)",
            out.display()
        )));
    }
    let kp = KeyPair::generate();
    let file = KeyFile::seal(PUBLISHER_ROLE, &kp, &pw.get(PUBLISHER_SCOPE, true)?, kdf)?;
    file.save(out)?;
    Ok((kp.key_id(), file.public))
}

/// Opens a publisher key.
pub fn open_publisher_key(path: &Path, pw: &mut Passphrases) -> Result<KeyPair> {
    let f = KeyFile::from_slice(&fsutil::read(path)?)?;
    f.expect_role(PUBLISHER_ROLE)?;
    Ok(f.open(&pw.get(PUBLISHER_SCOPE, false)?)?)
}

/// Writes a new root version per `change` (checked like a client).
fn new_root(
    p: &Project,
    pw: &mut Passphrases,
    change: impl FnOnce(&mut Root) -> Result<()>,
) -> Result<u64> {
    let (n, old_bytes, old_root) = p.latest_root()?;
    let root_keys = p.root_keys(pw)?;
    if root_keys.len() < old_root.roles.root.threshold as usize {
        return Err(CliError::Key(format!(
            "only {} of {} required root keys present",
            root_keys.len(),
            old_root.roles.root.threshold
        )));
    }
    let mut root = old_root;
    change(&mut root)?;
    root.version = n + 1;
    root.expires =
        UtcTime::now_system().plus_seconds(i64::from(p.config.root.expires_days) * 86_400);
    let used: Vec<KeyId> = {
        let r = &root.roles;
        [&r.root, &r.targets, &r.snapshot, &r.timestamp]
            .into_iter()
            .chain(r.entitlements.as_ref())
            .flat_map(|rk| rk.keyids.iter().copied())
            .chain(
                root.delegations
                    .iter()
                    .flat_map(|d| d.keyids.iter().copied()),
            )
            .collect()
    };
    root.keys.retain(|k, _| used.contains(k));
    root.validate_structure()?;
    let signers: Vec<&KeyPair> = root_keys.iter().collect();
    let signed = sign_json(PayloadKind::Root, &root, &signers)?;
    let trusted = fsip_trust::TrustedRoot::from_stored(
        &fsip_protocol::Envelope::from_slice(&old_bytes)?.payload_bytes()?,
        p.server_id()?,
    )?;
    trusted.update(&signed.file)?;
    fsutil::write_atomic(&p.root_path(n + 1), &signed.file)?;
    Ok(n + 1)
}

/// Creates a delegation. An item may be in only one delegation.
pub fn add(p: &Project, spec: &DelegationSpec, pw: &mut Passphrases) -> Result<u64> {
    if spec.items.is_empty() || spec.keys.is_empty() {
        return Err(CliError::Usage("pass --items and --key".into()));
    }
    if spec.threshold == 0 || spec.threshold as usize > spec.keys.len() {
        return Err(CliError::Usage("--threshold: 1 … number of keys".into()));
    }
    new_root(p, pw, |root| {
        if root.delegations.iter().any(|d| d.name == spec.name) {
            return Err(CliError::Usage(format!(
                "delegation {} already exists",
                spec.name
            )));
        }
        for item in &spec.items {
            if let Some(d) = root.delegation_for(item) {
                return Err(CliError::Usage(format!(
                    "{item} is already delegated to {}",
                    d.name
                )));
            }
        }
        let mut ids = Vec::new();
        for k in &spec.keys {
            let id = KeyId::from_public_key(&k.raw_ed25519()?);
            root.keys.insert(id, k.clone());
            ids.push(id);
        }
        root.delegations.push(Delegation {
            name: spec.name.clone(),
            keyids: ids,
            threshold: spec.threshold,
            items: spec.items.clone(),
        });
        Ok(())
    })
}

/// Removes a delegation.
pub fn remove(p: &Project, name: &str, pw: &mut Passphrases) -> Result<u64> {
    new_root(p, pw, |root| {
        let before = root.delegations.len();
        root.delegations.retain(|d| d.name != name);
        if root.delegations.len() == before {
            return Err(CliError::Usage(format!("no delegation {name}")));
        }
        Ok(())
    })
}

/// Overview.
pub fn list(p: &Project) -> Result<String> {
    let (n, _, root) = p.latest_root()?;
    if root.delegations.is_empty() {
        return Ok(format!("Root v{n}: no delegations\n"));
    }
    let mut s = format!("Root v{n}\n");
    for d in &root.delegations {
        s.push_str(&format!(
            "  {}: {} of {} keys ({}) for {}\n",
            d.name,
            d.threshold,
            d.keyids.len(),
            d.keyids
                .iter()
                .map(|k| k.to_string().chars().take(16).collect::<String>())
                .collect::<Vec<_>>()
                .join(", "),
            d.items
                .iter()
                .map(ItemId::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(s)
}

/// Delegation covering an item (current root).
pub fn delegation_for(p: &Project, item: &ItemId) -> Result<Option<Delegation>> {
    let (_, _, root) = p.latest_root()?;
    Ok(root.delegation_for(item).cloned())
}

/// Checks that the publisher keys reach the delegation's threshold.
pub fn check_publisher_keys(d: &Delegation, keys: &[KeyPair]) -> Result<()> {
    let have = keys
        .iter()
        .filter(|k| d.keyids.contains(&k.key_id()))
        .count();
    if have < d.threshold as usize {
        return Err(CliError::Key(format!(
            "delegation {} requires {} publisher signature(s), {} matching keys given (--publisher-key)",
            d.name, d.threshold, have
        )));
    }
    if let Some(k) = keys.iter().find(|k| !d.keyids.contains(&k.key_id())) {
        return Err(CliError::Key(format!(
            "key {} does not belong to delegation {}",
            k.key_id(),
            d.name
        )));
    }
    Ok(())
}
