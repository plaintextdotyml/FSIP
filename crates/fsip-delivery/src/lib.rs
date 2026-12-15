//! # fsip-delivery
//!
//! Delivery in FSIP (spec §6, §7, §8, client guide §3):
//!
//! * Snapshot tree: [`tree::bucket_path`], [`tree::lookup`], [`tree::diff_trees`],
//!   delta chains up to 32 ([`tree::apply_delta_chain`], [`tree::sync_via_deltas`]).
//! * Chunks: [`chunk::decode_chunk`] (hash before decoding, zstd with a limit,
//!   AES-256-GCM with nonce = `plain_hash[0..12]`, `plain_hash`), [`chunk::encode_chunk`].
//! * License keys without a backend: [`license`] (HKDF as in spec §8).
//! * Path rules: [`paths::SafeRelPath`], [`paths::check_symlink_target`].
//! * Manifest parts and install plan: [`parts`].
//! * Reuse of existing chunks by `plain_hash`: [`local::LocalChunks`].
//! * Assembly, staging, atomic switch-over, repair: [`assemble`], [`staging`], [`repair`].
//! * Network via the [`fetch::Fetcher`] trait; [`fetch::MemoryFetcher`] for tests,
//!   `http::ReqwestFetcher` with feature `http`.
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod assemble;
pub mod chunk;
pub mod error;
pub mod fetch;
#[cfg(feature = "http")]
pub mod http;
pub mod keys;
pub mod license;
pub mod local;
pub mod parts;
pub mod paths;
pub mod repair;
pub mod staging;
pub mod tree;

pub use assemble::{AssembleReport, ChunkSource, ChunkStats, assemble_release, repair_file};
pub use chunk::{decode_chunk, encode_chunk};
pub use error::{DeliveryError, Result};
pub use fetch::{Conditional, FetchError, Fetcher, MemoryFetcher, ServerLocations};
pub use keys::{ContentKey, ContentKeyring};
pub use local::LocalChunks;
pub use parts::{InstallPlan, load_parts, verify_part};
pub use paths::{PathError, SafeRelPath};
pub use staging::Staging;
pub use tree::{BuiltTree, SnapshotDiff, SyncOutcome, build_tree, diff_files};
