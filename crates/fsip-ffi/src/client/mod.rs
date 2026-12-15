//! Client side: discovery, chain of trust, snapshot, install plan,
//! chunks, licenses, sign-in, policy. Network I/O stays with the caller
//! (bytes in, bytes out) or runs through a callback fetcher.

pub(crate) mod auth;
pub(crate) mod discovery;
pub(crate) mod fetcher;
pub(crate) mod inspect;
pub(crate) mod keyring;
pub(crate) mod policy;
pub(crate) mod release;
pub(crate) mod snapshot;
pub(crate) mod trust;
pub(crate) mod verifier;

pub use auth::*;
pub use discovery::*;
pub use fetcher::*;
pub use inspect::*;
pub use keyring::*;
pub use policy::*;
pub use release::*;
pub use snapshot::*;
pub use trust::*;
pub use verifier::*;
