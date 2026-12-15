//! Index of an item's already created chunks: `plain_hash` → description.
//!
//! This way unchanged pieces keep their hash and `key_id` on an update (spec §7
//! "Key epochs") and are neither stored nor downloaded again.

use std::collections::BTreeMap;

use fsip_protocol::{Chunk, Sha256Hash};
use serde::{Deserialize, Serialize};

/// Index per item (`items/<id>/chunks.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkIndex {
    /// Unencrypted chunks.
    #[serde(default)]
    pub plain: BTreeMap<Sha256Hash, Chunk>,
    /// Encrypted chunks (protected releases).
    #[serde(default)]
    pub protected: BTreeMap<Sha256Hash, Chunk>,
}

impl ChunkIndex {
    /// Matching table.
    pub fn table(&self, protected: bool) -> &BTreeMap<Sha256Hash, Chunk> {
        if protected {
            &self.protected
        } else {
            &self.plain
        }
    }

    /// Matching table for modification.
    pub fn table_mut(&mut self, protected: bool) -> &mut BTreeMap<Sha256Hash, Chunk> {
        if protected {
            &mut self.protected
        } else {
            &mut self.plain
        }
    }
}
