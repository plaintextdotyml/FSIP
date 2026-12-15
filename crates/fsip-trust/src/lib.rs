//! # fsip-trust
//!
//! FSIP chain of trust (spec §1, §4, §7, §8, §11):
//!
//! * DSSE with Ed25519: [`pae`], [`verify_envelope`], [`sign_envelope`], [`KeySet`].
//! * Root chain: [`TrustedRoot::bootstrap`] (first contact, server ID),
//!   [`TrustedRoot::update`] (`root/{n+1}`: version +1, old and new threshold).
//! * Role checks timestamp → snapshot → targets with monotonicity and expiry
//!   ([`verify`], [`ServerVerifier`]), delegations with `item`/`seq`/`target` binding,
//!   `origins`, `payloadType`.
//! * Secured time ([`secure_time`]) and TOFU store ([`tofu::TofuStore`]).
//! * Signing for the packaging tool and server ([`sign`], [`KeyPair`]).
//!
//! ```
//! use fsip_protocol::*;
//! use fsip_trust::{KeyPair, TrustedRoot, sign::{sign_json, server_id_of_root1}};
//! # use std::collections::BTreeMap;
//! let k = KeyPair::generate();
//! let role = RoleKeys { keyids: vec![k.key_id()], threshold: 1 };
//! let root = Root {
//!     version: 1,
//!     expires: "2030-01-01T00:00:00Z".parse().unwrap(),
//!     keys: BTreeMap::from([(k.key_id(), k.public_entry())]),
//!     roles: Roles { root: role.clone(), targets: role.clone(), snapshot: role.clone(),
//!                    timestamp: role, entitlements: None },
//!     delegations: vec![],
//!     origins: vec!["example.org".into()],
//! };
//! let signed = sign_json(PayloadKind::Root, &root, &[&k]).unwrap();
//! let trusted = TrustedRoot::bootstrap(&signed.file, &server_id_of_root1(&signed)).unwrap();
//! assert_eq!(trusted.version(), 1);
//! ```
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod dsse;
pub mod error;
pub mod keys;
pub mod origins;
pub mod root;
pub mod secure_time;
pub mod sign;
pub mod spaces;
pub mod state;
#[cfg(feature = "testkit")]
pub mod testkit;
pub mod tofu;
pub mod verifier;
pub mod verify;

pub use dsse::{KeySet, add_signature, check_payload_type, pae, sign_envelope, verify_envelope};
pub use error::{Result, TrustError};
pub use keys::{KeyPair, PublicKey};
pub use root::TrustedRoot;
pub use secure_time::{Clock, FixedClock, SecureNow, SystemClock, TimeState};
pub use state::ServerTrustState;
pub use tofu::{MemoryTofuStore, PinnedServer, TofuOutcome, TofuStore, tofu_check, tofu_replace};
pub use verifier::{ServerVerifier, VerifiedTimestamp};
pub use verify::{
    EntitlementBinding, ReleaseBinding, SnapshotScope, VerifiedManifest, verify_attestation,
    verify_entitlements_head, verify_keys_file, verify_realm_pointer, verify_release_manifest,
    verify_scoped_snapshot, verify_server_manifest, verify_snapshot, verify_space_keys,
    verify_space_pointer, verify_target, verify_timestamp,
};
