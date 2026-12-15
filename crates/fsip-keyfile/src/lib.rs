//! Common format for encrypted key files.
//!
//! `fsip` (packaging tool) stores signing and content keys this way, `fsip-serverd`
//! reads the same files. Scheme: Argon2id (passphrase → 32 bytes) and
//! AES-256-GCM; the associated data (AAD) binds every ciphertext to its purpose.
//!
//! | Type | File | Purpose |
//! | --- | --- | --- |
//! | [`Sealed`] | building block | sealed secret with `label` |
//! | [`KeyFile`] | `fsip-key-v1` | Ed25519 role key (`keys/<role>.key.json`, export) |
//! | [`ContentKeyFile`] | `fsip-content-keys-v1` | content keys of one item (export for the server) |
//! | [`read_seed`] | hex, Base64 or `fsip-key-v1` | read a 32-byte seed in any of these forms |

#![forbid(unsafe_code)]

mod content;
mod error;
mod role_key;
mod sealed;
mod seed;

pub use content::{CONTENT_KEYS_FORMAT, ContentKeyFile, ExportedKey};
pub use error::{KeyfileError, Result};
pub use role_key::{KEY_FORMAT, KeyFile};
pub use sealed::{KdfParams, Sealed};
pub use seed::{parse_seed32, read_seed};
