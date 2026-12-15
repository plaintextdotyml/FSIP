//! Publisher side: keys, signing, root/targets/snapshot/timestamp,
//! snapshot tree and deltas, chunks, release manifests, licenses.
//!
//! Every signing function first checks the file's structure against the rules
//! the client applies too – invalid data is never signed.

pub(crate) mod content;
pub(crate) mod keys;
pub(crate) mod meta;
pub(crate) mod sign;

pub use content::*;
pub use keys::*;
pub use meta::*;
pub use sign::*;
