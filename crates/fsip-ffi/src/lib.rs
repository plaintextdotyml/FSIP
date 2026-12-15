//! # fsip-ffi – `libfsip`
//!
//! Stable C ABI over the FSIP core (header `include/fsip.h`, generated with cbindgen).
//! There is **one** implementation of the security logic – the Rust crates; this
//! library only translates types and errors. The only crate with `unsafe`; every
//! use is justified. Rules and versioning: `docs/c-api.md`.
//!
//! * Every function returns an [`FsipStatus`]; text and stable name of the thread's
//!   last error: `fsip_last_error()`, `fsip_last_error_code()`.
//! * Inputs: pointer + length or NUL-terminated UTF-8; read only during the call.
//! * Outputs belong to the caller: [`FsipBuffer`] → `fsip_buffer_free(&buf)`,
//!   `char*` → `fsip_string_free(&s)`, handles → `fsip_<type>_free(&h)`. Free
//!   functions set the pointer to NULL. On errors, outputs are empty/NULL.
//! * Panics are caught at every exported function (`FSIP_STATUS_ERR_INTERNAL`).
//! * No global state except the thread-local last error.
#![deny(unsafe_op_in_unsafe_fn)]
#![allow(clippy::missing_safety_doc)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod client;
pub mod common;
pub(crate) mod handle;
pub mod mem;
pub mod publish;
pub mod server;
pub mod status;

pub use client::*;
pub use common::*;
pub use mem::FsipBuffer;
pub use publish::*;
pub use server::*;
pub use status::FsipStatus;
