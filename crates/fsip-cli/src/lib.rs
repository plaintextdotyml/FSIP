//! # fsip-cli
//!
//! Packaging tool `fsip` for static FSIP servers (server guide, path "static with
//! fsip-pack"): create a project, add items and releases, publish as a static
//! folder, renew the timestamp, rotate keys, verify like a client,
//! build offline bundles and serve them locally.
//!
//! The commands can be used as library functions (`commands::*`, [`publish`],
//! [`inspect`], [`serve`]); `main.rs` is only the command line.
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod access;
pub mod chunker;
pub mod commands;
pub mod components;
pub mod config;
pub mod error;
pub mod feedback;
pub mod fsutil;
pub mod inspect;
pub mod keystore;
pub mod look;
pub mod markdown;
pub mod news;
pub mod origin;
pub mod pack;
pub mod project;
pub mod publish;
pub mod push;
pub mod secrets;
pub mod serve;
pub mod zip;

pub use error::{CliError, Result};
