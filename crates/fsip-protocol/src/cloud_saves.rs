//! Module `cloud_saves@1` (spec §11).

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::common::ItemId;
use crate::enums::{ChunkEncoding, SaveBase};
use crate::hash::Sha256Hash;
use crate::time::UtcTime;

/// Module ID.
pub const MODULE_CLOUD_SAVES_V1: &str = "cloud_saves@1";
/// Maximum size of a slot (256 MiB).
pub const MAX_SLOT_SIZE: u64 = 256 * 1024 * 1024;
/// Maximum number of files per slot.
pub const MAX_SLOT_FILES: usize = 1000;

/// Slot-Manifest.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotManifest {
    /// Always `cloud_saves@1`.
    pub module: String,
    /// Item.
    pub item: ItemId,
    /// Slot (1–64 characters from `A–Z a–z 0–9 . _ -`).
    pub slot: String,
    /// Time.
    pub updated: UtcTime,
    /// Device.
    pub device: Option<String>,
    /// Total size.
    pub size: u64,
    /// Files.
    pub files: Vec<SaveFile>,
}

/// File of a slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveFile {
    /// Base.
    pub base: SaveBase,
    /// Path.
    pub path: String,
    /// Size.
    pub size: u64,
    /// Chunks.
    pub chunks: Vec<SaveChunk>,
}

/// Chunk of a save game (`identity` or `zstd`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveChunk {
    /// Hash as transferred.
    pub hash: Sha256Hash,
    /// Hash unpacked.
    pub plain_hash: Sha256Hash,
    /// Size unpacked.
    pub size: u64,
    /// Size as transferred.
    pub stored_size: Option<u64>,
    /// Encoding.
    pub encoding: ChunkEncoding,
}

/// Is the slot name valid?
pub fn is_valid_slot_name(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Slot list `GET {me}/saves/{item}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotList {
    /// Slots.
    pub slots: Vec<SlotInfo>,
}

/// Entry of the slot list.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotInfo {
    /// Slot.
    pub slot: String,
    /// ETag.
    pub etag: String,
    /// Time.
    pub updated: UtcTime,
    /// Device.
    pub device: Option<String>,
    /// Size.
    pub size: u64,
}
