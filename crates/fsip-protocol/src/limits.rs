//! Fixed limits from the spec.

/// 1 MiB.
pub const MIB: usize = 1024 * 1024;

/// Maximum size of a snapshot node (spec §6).
pub const MAX_SNAPSHOT_NODE_BYTES: usize = MIB;
/// Maximum length of a delta chain (spec §6).
pub const MAX_DELTA_CHAIN: usize = 32;
/// Maximum size of a manifest head and part (spec §7).
pub const MAX_MANIFEST_BYTES: usize = 16 * MIB;
/// Maximum size of an unpacked chunk (spec §7).
pub const MAX_CHUNK_PLAIN_BYTES: u64 = 16 * MIB as u64;
/// Maximum number of manifest parts (spec §7, one bucket per first hash byte).
pub const MAX_MANIFEST_PARTS: usize = 256;
/// Allowed clock deviation for the secured time (spec §4).
pub const CLOCK_TOLERANCE_SECONDS: i64 = 5 * 60;
/// Default for `bundle_max_age_days` (spec §7).
pub const DEFAULT_BUNDLE_MAX_AGE_DAYS: u32 = 90;
/// Warning period before `targets`/`root` expire, for operators (appendix B3).
pub const EXPIRY_WARNING_DAYS: u32 = 14;
/// Reasonable upper limit for other metadata files (assumption, not in the spec).
pub const DEFAULT_METADATA_LIMIT: usize = 16 * MIB;
