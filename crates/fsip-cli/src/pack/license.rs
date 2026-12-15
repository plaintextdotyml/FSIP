//! `license_wrapped_keys` for selling without a backend (spec §8).

use std::collections::BTreeSet;

use fsip_delivery::license::{derive_license_kek, wrap_content_key_random};
use fsip_protocol::{ItemId, LicenseWrappedKey, ServerId};

use crate::error::Result;
use crate::secrets::ContentKeys;

/// Wraps every used content key for every license key.
/// Order: per license all `key_id`s (sorted).
pub fn wrap_for_licenses(
    server_id: &ServerId,
    item: &ItemId,
    licenses: &[String],
    key_ids: &BTreeSet<String>,
    keys: &ContentKeys,
) -> Result<Vec<LicenseWrappedKey>> {
    let mut out = Vec::with_capacity(licenses.len() * key_ids.len());
    for lic in licenses {
        let kek = derive_license_kek(lic, server_id, item)?;
        for id in key_ids {
            out.push(wrap_content_key_random(&kek, id, &keys.get(id)?)?);
        }
    }
    Ok(out)
}
