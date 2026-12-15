//! `fsip keys export`: provide keys for `fsip-serverd`.
//!
//! - Role keys (e.g. `entitlements`): resealed with their own passphrase
//!   (format `fsip-key-v1`, scope `export`) or as a plaintext seed (hex) for
//!   a secret store.
//! - Content keys of an item: `fsip-content-keys-v1`, sealed or plaintext.
//!
//! Output files get permissions 0600 and are never overwritten.

use std::path::Path;

use fsip_protocol::ItemId;
use zeroize::Zeroizing;

use crate::error::{CliError, Result};
use crate::fsutil;
use crate::keystore::{ContentKeyFile, ExportedKey, KeyFile, Passphrases, SaveKeyFile};
use crate::project::{ONLINE_ROLES, Project};
use crate::secrets::{self, ContentKeys};

/// Passphrase scope of the export file (`FSIP_PASSPHRASE_EXPORT`).
pub const EXPORT_SCOPE: &str = "export";

/// Form of the export file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportForm {
    /// Sealed with the passphrase from scope [`EXPORT_SCOPE`].
    Sealed,
    /// Plaintext (secret store, Docker secret).
    Plain,
}

fn refuse_existing(out: &Path) -> Result<()> {
    if out.exists() {
        return Err(CliError::Usage(format!(
            "{} already exists (not overwritten)",
            out.display()
        )));
    }
    Ok(())
}

fn write_secret(out: &Path, bytes: &[u8]) -> Result<()> {
    fsutil::write_atomic(out, bytes)?;
    fsutil::restrict_permissions(out)
}

/// Exports the key of an online role (not `root`).
pub fn role_key(
    p: &Project,
    role: &str,
    out: &Path,
    form: ExportForm,
    pw: &mut Passphrases,
) -> Result<fsip_protocol::KeyId> {
    if !ONLINE_ROLES.contains(&role) {
        return Err(CliError::Usage(format!(
            "export only for {} (root keys stay offline)",
            ONLINE_ROLES.join(", ")
        )));
    }
    refuse_existing(out)?;
    let kp = p.role_key(role, pw)?;
    match form {
        ExportForm::Plain => {
            let hex = Zeroizing::new(format!("{}\n", hex_encode(kp.secret_bytes().as_ref())));
            write_secret(out, hex.as_bytes())?;
        }
        ExportForm::Sealed => {
            let pass = pw.get(EXPORT_SCOPE, true)?;
            KeyFile::seal(role, &kp, &pass, p.config.keys.kdf)?.save(out)?;
        }
    }
    Ok(kp.key_id())
}

/// Exports all content keys (epochs) of an item.
pub fn content_keys(
    p: &Project,
    item: &ItemId,
    out: &Path,
    form: ExportForm,
    pw: &mut Passphrases,
) -> Result<usize> {
    refuse_existing(out)?;
    let keys: ContentKeys = secrets::load(p, item, "content-keys", pw)?;
    if keys.epochs.is_empty() {
        return Err(CliError::Usage(format!(
            "{item} has no content keys (no release with --protected)"
        )));
    }
    let list: Vec<ExportedKey> = keys
        .epochs
        .iter()
        .map(|(id, k)| ExportedKey {
            key_id: id.clone(),
            key: k.clone(),
            release_at: None,
        })
        .collect();
    let file = match form {
        ExportForm::Plain => ContentKeyFile::plain(item.clone(), list.clone()),
        ExportForm::Sealed => {
            let pass = pw.get(EXPORT_SCOPE, true)?;
            ContentKeyFile::seal(item.clone(), &list, &pass, p.config.keys.kdf)?
        }
    };
    write_secret(out, &Zeroizing::new(file.to_json()?))?;
    Ok(list.len())
}

fn hex_encode(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
