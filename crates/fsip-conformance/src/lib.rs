//! # fsip-conformance
//!
//! Checks third-party FSIP servers from the outside: what a library cannot
//! enforce (the honesty and diligence of the other side):
//!
//! * [`public`]: no account, just the address: trust chain down to every
//!   chunk (inspector), HTTPS, `{me}` without token, no HTML delivery,
//!   path rules, cache rules.
//! * [`server`]: the server-guide §3 checks with a test issuer (token binding, replay, `aud`,
//!   permissions, idempotency, price change, webhook, entitlements, SSE) from
//!   `fsip_server::conformance`.
//! * [`admin`]: administration module `admin@1` (spec §14) with an operator admin
//!   key: signature, replay, time, paths, hash, invalid state.
//! * Client conformance is open (see `docs/c-api.md`, "Conformance tests").
#![forbid(unsafe_code)]

pub mod admin;
pub mod public;
pub mod report;

pub use fsip_server::conformance::{CheckResult, Outcome};
pub use report::{Report, Section};

/// Server-guide §3 checks with a test issuer (reused from `fsip-server`).
pub mod server {
    pub use fsip_server::conformance::{ConformanceConfig, all_passed, run_all};
}
