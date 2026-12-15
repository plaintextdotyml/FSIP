//! `fsip license`: issue license keys for selling without a backend (spec §8).
//!
//! New licenses are added to all protected manifests of the item
//! (`license_wrapped_keys` rewrapped, head re-signed, release list
//! updated). Then run `fsip publish`.

use std::collections::BTreeSet;

use fsip_protocol::{Envelope, ItemId, PayloadKind, ReleaseList, ReleaseManifest};
use fsip_trust::sign::sign_json;

use crate::error::{CliError, Result, json_err};
use crate::fsutil;
use crate::keystore::Passphrases;
use crate::pack::license::wrap_for_licenses;
use crate::project::Project;
use crate::secrets::{self, ContentKeys, Licenses};

/// Adds license keys (`given` or `count` newly generated) and returns the new ones.
pub fn add(
    p: &Project,
    item: &ItemId,
    count: usize,
    given: &[String],
    publisher_keys: &[std::path::PathBuf],
    pw: &mut Passphrases,
) -> Result<Vec<String>> {
    if !p.item_path(item).exists() {
        return Err(CliError::Usage(format!(
            "{item} unknown: run `fsip add` first"
        )));
    }
    let mut lic: Licenses = secrets::load(p, item, "licenses", pw)?;
    let mut new: Vec<String> = given.to_vec();
    new.extend((0..count).map(|_| Licenses::generate()));
    if new.is_empty() {
        return Err(CliError::Usage("pass --count or --key".into()));
    }
    for k in &new {
        if fsip_delivery::license::normalize_license_key(k).is_empty() {
            return Err(CliError::Usage("empty license key".into()));
        }
    }
    // Delegated items: check the publisher key before any change.
    let publisher = crate::commands::release::publisher_signers(p, item, publisher_keys, pw)?;
    lic.keys.extend(new.iter().cloned());
    secrets::save(p, item, "licenses", &lic, pw)?;
    rewrap(p, item, &lic, &publisher, pw)?;
    Ok(new)
}

/// List of license keys.
pub fn list(p: &Project, item: &ItemId, pw: &mut Passphrases) -> Result<Vec<String>> {
    Ok(secrets::load::<Licenses>(p, item, "licenses", pw)?.keys)
}

/// Rewraps the content keys of all protected manifests.
fn rewrap(
    p: &Project,
    item: &ItemId,
    lic: &Licenses,
    publisher: &[fsip_trust::KeyPair],
    pw: &mut Passphrases,
) -> Result<usize> {
    let Some(mut list) = fsutil::read_json_opt::<ReleaseList>(&p.releases_path(item))? else {
        return Ok(0);
    };
    let keys: ContentKeys = secrets::load(p, item, "content-keys", pw)?;
    let server_id = p.server_id()?;
    let mut targets_key = None;
    let mut changed = 0;
    for r in &mut list.releases {
        for t in &mut r.targets {
            let bytes = fsutil::read(&p.manifest_path(&t.manifest))?;
            let payload = Envelope::from_slice(&bytes)?.payload_bytes()?;
            let mut head: ReleaseManifest =
                serde_json::from_slice(&payload).map_err(json_err("Manifest"))?;
            let Some(old) = &head.license_wrapped_keys else {
                continue;
            };
            let ids: BTreeSet<String> = old.iter().map(|w| w.key_id.clone()).collect();
            head.license_wrapped_keys =
                Some(wrap_for_licenses(&server_id, item, &lic.keys, &ids, &keys)?);
            let key = match &targets_key {
                Some(k) => k,
                None => targets_key.insert(p.role_key("targets", pw)?),
            };
            let mut signers = vec![key];
            signers.extend(publisher.iter());
            let signed = sign_json(PayloadKind::Manifest, &head, &signers)?;
            t.manifest = signed.file_hash();
            fsutil::write_if_missing(&p.manifest_path(&t.manifest), &signed.file)?;
            changed += 1;
        }
    }
    if changed > 0 {
        fsutil::write_json_pretty(&p.releases_path(item), &list)?;
    }
    Ok(changed)
}
