//! # fsip-protocol
//!
//! Data models of the Federated Store Interface Protocol (FSIP, draft 2027-01).
//!
//! * All files and messages from the protocol part as `serde` types.
//! * Unknown fields are ignored, unknown enum values end up in
//!   `Unknown(..)` ([`open_enum!`]), unknown blocks/steps in
//!   [`OpenTagged::Unknown`] (spec §1).
//! * Hash types [`Sha256Hash`] (`sha256:<hex>`), [`KeyId`] (plain hex),
//!   [`ServerId`].
//! * `payloadType` constants ([`envelope::payload_type`]) and the mapping
//!   file kind → role ([`PayloadKind::role`]).
//! * Version negotiation ([`version::negotiate`], [`version::check_compatibility`]).
//!
//! This crate verifies **no** signatures; that is what `fsip-trust` is for. It does
//! contain structural rules that JSON Schema cannot express (`validate_structure`).
//!
//! ```
//! use fsip_protocol::{Timestamp, Sha256Hash};
//! let ts: Timestamp = serde_json::from_str(r#"{"version": 3, "expires": "2027-01-01T00:00:00Z",
//!     "snapshot": {"hash": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
//!                  "version": 3}, "x-company-field": 1}"#).unwrap();
//! assert_eq!(ts.version, 3);
//! assert_eq!(ts.snapshot.hash, Sha256Hash::from_bytes([0; 32]));
//! ```
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod blocks;
pub mod catalog;
pub mod cloud_saves;
pub mod common;
pub mod components;
pub mod content;
pub mod device;
pub mod entitlements;
pub mod enums;
pub mod envelope;
pub mod error;
pub mod feedback;
pub mod hash;
pub mod item;
pub mod jcs;
pub mod layout;
pub mod limits;
pub mod link;
pub mod manifest;
pub mod markets;
pub mod misc;
pub mod news;
pub mod notices;
mod open_enum;
pub mod orders;
pub mod page;
pub mod problem;
pub mod relations;
pub mod releases;
pub mod root;
pub mod server_manifest;
pub mod snapshot;
pub mod spaces;
pub mod tagged;
pub mod text;
pub mod time;
pub mod timestamp;
pub mod user_text;
pub mod version;

pub use blocks::{Blocks, DescriptionBlock, KnownBlock};
pub use catalog::{CatalogPart, Category, EntrySummary, Facet};
pub use cloud_saves::{SlotList, SlotManifest};
pub use common::{
    Cnf, FileRef, Filter, FilterTerm, ItemId, OneOrMany, PlatformTarget, Price, Seller,
};
pub use content::{Feed, SearchIndex, SearchRequest, SearchResponse, Strings};
pub use entitlements::{
    ContentKeyEntry, Entitlement, EntitlementsHead, EntitlementsItems, KeysFile,
};
pub use enums::*;
pub use envelope::{Envelope, EnvelopeSignature, PayloadKind, RoleName, payload_type};
pub use error::{ProtocolError, from_json_limited};
pub use hash::{HashParseError, KeyId, ServerId, Sha256Hash};
pub use item::{AgeRating, Item, RatingBadge, badge_allowed, check_badge_png};
pub use layout::{KnownLayoutBlock, Layout, LayoutBlock, RepeatBlock};
pub use manifest::{
    Chunk, InstallStep, KnownEntry, KnownStep, LaunchEntry, LicenseWrappedKey, ManifestEntry,
    ManifestPart, PartRef, ReleaseManifest,
};
pub use misc::{Attestation, BundleIndex, ChunkGrantRequest, ChunkGrantResponse, Health, Session};
pub use orders::{Offer, Order, OrderCreateRequest, OrderCreateResponse, OrderSummary};
pub use problem::{EventData, Problem};
pub use releases::{Release, ReleaseList, ReleaseTarget};
pub use root::{Delegation, PublicKeyEntry, RoleKeys, Roles, Root};
pub use server_manifest::{Delivery, Endpoints, Legal, ServerManifest};
pub use snapshot::{ChangesResponse, DeltaRef, FileMap, Snapshot, SnapshotDelta, SnapshotNode};
pub use tagged::{KnownTags, OpenTagged};
pub use text::LocalizedText;
pub use time::UtcTime;
pub use timestamp::Timestamp;
