//! # fsip-install
//!
//! FSIP install vocabulary (spec §7, client guide §1, §3):
//!
//! * [`plan`]: checks the `install_steps` of a verified release manifest completely
//!   **before** the first step (unknown steps, block list incl. `PATHEXT`,
//!   `url_handler` = item ID, `env_var` prefix, registry paths, program paths in the
//!   install folder, ports) and separates user steps from admin steps.
//! * [`platform`]: executors per operating system behind the [`Platform`] trait
//!   ([`linux::LinuxPlatform`], [`windows::WindowsPlatform`], [`macos::MacPlatform`]).
//!   All executors call programs only without a shell via [`command::CommandRunner`] and
//!   are therefore testable on any system; [`platform::native`] picks one via `cfg`.
//! * [`addons`]: rules for add-ons (`relations.extends`): own folder inside the
//!   base's, never over files of the base (any component) or other add-ons, only with
//!   the base's consent (`relations.addons`) or the same delegation.
//! * [`journal`]: every executed step is stored with typed undo actions
//!   (never free-form commands): the basis for abort and uninstallation.
//! * [`installer::Installer`]: all-or-nothing execution, admin steps only via
//!   the helper ([`helper`], binary `fsip-helper`), which verifies the signed manifest
//!   again itself and accepts only its steps.
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod addons;
pub mod command;
pub mod dirs;
pub mod error;
pub mod helper;
pub mod installer;
pub mod journal;
pub mod linux;
pub mod macos;
pub mod naming;
pub mod plan;
pub mod platform;
pub mod windows;

pub use error::{InstallError, Result};
pub use installer::{AdminBridge, Installer, NoAdmin};
pub use journal::{Journal, JournalEntry, Undo};
pub use plan::{Action, PlannedStep, StepContext, StepPlan, TargetOs, plan_steps};
pub use platform::Platform;
