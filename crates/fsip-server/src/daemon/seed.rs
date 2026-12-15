//! Seed data (`seed_file`): offers, redeem codes, entitlements and content keys.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use fsip_protocol::{Entitlement, ItemId, UtcTime};
use serde::Deserialize;

use super::{ConfigError, invalid};
use crate::store::{OfferRecord, Sealed, StoredKey, Stores};

/// Seed data.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seed {
    /// Offers.
    #[serde(default)]
    pub offers: Vec<OfferRecord>,
    /// Redeem codes.
    #[serde(default)]
    pub redeem_codes: Vec<SeedCode>,
    /// Entitlements.
    #[serde(default)]
    pub entitlements: Vec<SeedEntitlement>,
    /// Content keys.
    #[serde(default)]
    pub content_keys: Vec<SeedKey>,
}

/// Code with an entitlement.
#[derive(Debug, Clone, Deserialize)]
#[allow(missing_docs)]
pub struct SeedCode {
    pub code: String,
    pub entitlement: Entitlement,
}

/// Entitlement of an account.
#[derive(Debug, Clone, Deserialize)]
#[allow(missing_docs)]
pub struct SeedEntitlement {
    pub sub: String,
    pub entitlement: Entitlement,
}

/// Content key (Base64, 32 bytes).
#[derive(Debug, Clone, Deserialize)]
#[allow(missing_docs)]
pub struct SeedKey {
    pub item: ItemId,
    pub key_id: String,
    pub key: String,
    #[serde(default)]
    pub release_at: Option<UtcTime>,
}

/// Loads seed data (offers, codes, entitlements, keys).
pub fn apply_seed(stores: &Stores, seed: Seed) -> Result<(), ConfigError> {
    for o in seed.offers {
        o.offer
            .validate_structure()
            .map_err(|e| invalid(e.to_string()))?;
        stores.offers.put(o)?;
    }
    // Start codes: one batch per code (redeemable once), stored only as a hash.
    for c in seed.redeem_codes {
        let norm = fsip_admin::pairing::normalize(&c.code);
        let json = serde_json::to_string(&c.entitlement).map_err(|e| invalid(e.to_string()))?;
        let id = crate::store::codes::legacy_id(&format!("{json}|{norm}"));
        let mut b = crate::store::codes::legacy_batch(&id, &c.entitlement, 1);
        b.label = "Seed".into();
        stores
            .redeem
            .add_batch(&b, &[crate::store::code_hash(&norm)])?;
    }
    for e in seed.entitlements {
        stores.entitlements.upsert(&e.sub, e.entitlement)?;
    }
    for k in seed.content_keys {
        let raw = zeroize::Zeroizing::new(
            STANDARD
                .decode(k.key.trim())
                .map_err(|_| invalid("content_keys.key"))?,
        );
        let arr: [u8; 32] = raw
            .as_slice()
            .try_into()
            .map_err(|_| invalid("content_keys.key must be 32 bytes"))?;
        stores.keys.put(
            &k.item,
            StoredKey {
                key_id: k.key_id,
                release_at: k.release_at,
                key: Sealed::new(arr),
            },
        )?;
    }
    Ok(())
}
