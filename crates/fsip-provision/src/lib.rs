//! # fsip-provision
//!
//! Sets up a Linux server for FSIP via SSH: the basis of the "Set up a server"
//! wizard in FSIP Studio. No UI, no external `ssh` program.
//!
//! | Module | Purpose |
//! | --- | --- |
//! | [`ssh`] | connection (russh), host key check (SHA256 like OpenSSH, `known_hosts`), authentication via agent, key file or password |
//! | [`remote`] | commands on the server, with `sudo` (password only via stdin) |
//! | [`survey`] | read-only survey: system, ports, web servers and their domains, firewall, existing FSIP |
//! | [`assess`] | what speaks against a setup (port in use, no systemd, little space …) |
//! | [`dns`] | does the domain point to the server? Otherwise: which record is missing |
//! | [`plan`] | numbered list of all changes before anything is changed |
//! | [`run`] | execution step by step, idempotent, with a rollback journal |
//! | [`artifact`] | bundled `fsip-serverd` for the server's architecture, SHA-256 |
//!
//! **Security:** passwords live only as [`secret::Secret`] in memory (overwritten
//! on drop), go to `sudo` only via stdin and end up neither on
//! command lines nor in the log. A changed host key is a hard
//! stop: no credentials are sent before the fingerprint is confirmed.
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod artifact;
pub mod assess;
pub mod dns;
pub mod error;
pub mod plan;
pub mod remote;
pub mod run;
pub mod secret;
pub mod shell;
pub mod ssh;
pub mod survey;

pub use error::{ProvisionError, Result};
pub use secret::Secret;
