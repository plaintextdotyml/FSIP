//! # fsip-client-core
//!
//! Core service of the FSIP reference client (client guide). The UI (Tauri) only gets
//! data from [`dto`], never tokens or keys (client guide §1).
//!
//! | Module | Task |
//! | --- | --- |
//! | [`net`] | fetches only via policy-checked transports (HTTPS, zone rule, DNS check) |
//! | [`db`] | SQLite: servers, library (server ID + item ID), cache of verified files |
//! | [`connection`] | "store only while connected": fresh timestamp on open, connection status |
//! | [`servers`] | adding (first contact, TOFU "unconfirmed"), ping via `fsip.json` + timestamp |
//! | [`sync`] | timestamp → snapshot (tree/delta) → catalog, product pages, release lists |
//! | [`view`], [`product`], [`country`] | layout blocks incl. `repeat`/`strings`, product page, age ratings (profile DE) |
//! | [`ratings`] | age badges: neutral text badge, the server's label image, descriptors (USK codes) |
//! | [`install`], [`library`], [`process`] | install, updates, switch-over after process exit, rollback, repair, uninstall |
//! | [`downloads`] | queue across all servers: priority, parallelism, pause/resume, retries, limits |
//! | [`access`] | end of a right (spec §8): state "Access ended", uninstall offer, removal by policy |
//! | [`space`] | free space before downloads |
//! | [`color`], [`prefs`] | accent colors per server (WCAG contrast), UI settings |
//! | [`files`] | open files with the default app (path and type checks), show folders |
//! | [`account`] | sign-in/registration, session, entitlements, content keys |
//! | [`news`], [`notify`] | news feeds (section, block, post), notifications (classes, budgets, bell) |
//! | [`hidden`] | `members` area (`realms@1`), access areas (`spaces@1`), per-device rights (`device@1`) |
//! | [`links`] | FSIP links as an open intent (queue, preview, add), redeeming codes |
//! | [`vault`] | account data encrypted (AES-256-GCM, key per server and account in the key store) |
//! | [`events`] | server-sent events with fallback to polling (only for the entered store) |
//! | [`background`] | contact classes per server, background polling, entitlement head at most every 24 h |
//! | [`core`] | facade [`core::ClientCore`] |
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod access;
pub mod account;
pub mod background;
pub mod clock;
pub mod color;
pub mod commerce;
pub mod community;
pub mod connection;
pub mod core;
pub mod country;
pub mod db;
pub mod downloads;
pub mod dto;
pub mod error;
pub mod events;
pub mod feedback;
pub mod files;
pub mod hidden;
pub mod install;
pub mod legal;
pub mod library;
pub mod links;
pub mod locale;
pub mod look;
pub mod net;
pub mod news;
pub mod notify;
pub mod pages;
pub mod platform;
pub mod prefs;
pub mod process;
pub mod product;
pub mod ratings;
pub mod scope;
pub mod servers;
pub mod space;
pub mod sync;
#[cfg(feature = "testkit")]
pub mod testkit;
pub mod text;
pub mod vault;
pub mod view;

pub use crate::core::{ClientConfig, ClientCore};
pub use error::{ClientError, Result};
