//! End-to-end tests of the FSIP reference implementation (tests only, no API).
//!
//! - `tests/layout.rs`: `fsip publish` produces exactly the directory that
//!   `fsip-serverd` serves; keys come via `fsip keys export`.
//! - `tests/e2e.rs`: packaging tool → server → client core incl. sign-in,
//!   entitlements, content keys, update with chunk reuse, attacks.
