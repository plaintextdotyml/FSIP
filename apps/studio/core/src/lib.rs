//! # fsip-studio-core
//!
//! Core of **FSIP Studio**, the management app for operators: create or open a
//! store, edit content and releases, preview as in the client, pair with a
//! server and publish via `admin@1`. No GUI dependencies (the
//! Tauri app is a thin layer on top) and the same library as `fsip`.
//!
//! **Security:** all signing keys stay in the project folder on this computer
//! (encrypted key files as with `fsip`). The passphrase lives only in
//! memory and – if requested – in the operating system's keychain. Only
//! fully signed files go to the server.
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod access;
pub mod accounts;
pub mod builds;
mod certinfo;
pub mod cloud;
pub mod community;
pub mod components;
pub mod diagnose;
pub mod drafts;
pub mod error;
pub mod items;
pub mod keys;
pub mod look;
pub mod markets;
pub mod moderation;
pub mod pages;
pub mod paths;
pub mod project;
pub mod publish;
pub mod releases;
pub mod scan;
pub mod server;
pub mod setup;
pub mod sync;
pub mod upload;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fsip_admin::client::AdminClient;
use fsip_auth::store::SecretStore;
use fsip_cli::keystore::Passphrases;
use fsip_cli::project::Project;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub use error::{Result, StudioError};
/// Setup via SSH (for the Tauri layer).
pub use fsip_provision;

/// Connection of a project to a server (`studio.json` in the project).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectMeta {
    /// Paired server.
    pub server: Option<ServerLink>,
    /// Last verified head of the audit log (detects a replaced chain).
    pub audit_head: Option<fsip_admin::proto::AuditHead>,
    /// Commercial operator (legal notice required).
    #[serde(default)]
    pub business: bool,
    /// Default markets for new content (empty = everywhere).
    #[serde(default)]
    pub default_markets: Vec<String>,
    /// SSH access of the server from "Set up a server" (no secrets; for
    /// "Update server program" and "Remove FSIP from server").
    #[serde(default)]
    pub ssh: Option<setup::SshMemo>,
    /// "Markets & legal" wizard: countries, answers, unlocks.
    #[serde(default)]
    pub markets: markets::MarketsMeta,
}

/// Paired server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerLink {
    /// Base address `{admin}`.
    pub url: String,
    /// Server instance ID (`hello`).
    pub instance: String,
    /// Own admin key.
    pub key_id: String,
    /// Display name of this device on the server.
    pub device: String,
}

/// An open project.
pub struct Open {
    /// Project.
    pub p: Project,
    pass: Zeroizing<String>,
    /// Studio metadata.
    pub meta: ProjectMeta,
    /// Connection to the server (after pairing or on open).
    pub client: Option<Arc<AdminClient>>,
}

impl std::fmt::Debug for Open {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Open")
            .field("dir", &self.p.dir)
            .finish_non_exhaustive()
    }
}

impl Open {
    /// Passphrases for the library commands.
    pub fn pw(&self) -> Passphrases {
        Passphrases::fixed(&self.pass)
    }

    /// `studio.json`.
    pub fn meta_path(&self) -> PathBuf {
        self.p.path("studio.json")
    }

    /// Saves the metadata.
    pub fn save_meta(&self) -> Result<()> {
        fsip_cli::fsutil::write_json_pretty(&self.meta_path(), &self.meta)?;
        Ok(())
    }

    /// Admin key of this project on this computer.
    pub fn admin_key_path(&self) -> PathBuf {
        self.p.dir.join("keys").join("admin.key.json")
    }

    /// Re-read the project (after changes to `fsip.toml`).
    pub fn reload(&mut self) -> Result<()> {
        self.p = Project::open(&self.p.dir)?;
        Ok(())
    }
}

/// App settings (recently opened projects).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppPrefs {
    /// Recently opened, newest first.
    #[serde(default)]
    pub recent: Vec<String>,
    /// "Open the last store on start"; `None` = on (only effective with a stored
    /// passphrase).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_last: Option<bool>,
}

/// Entry of the "Recent stores" list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecentStore {
    /// Project folder.
    pub dir: String,
    /// Store name (empty if the folder is missing or not a store).
    pub name: String,
    /// Server ID (empty if unknown).
    pub server_id: String,
    /// Passphrase stored in the keychain: one click opens the store.
    pub saved: bool,
    /// The folder is (still) a store.
    pub exists: bool,
}

/// Das Studio.
pub struct Studio {
    data_dir: PathBuf,
    secrets: Box<dyn SecretStore>,
    state: tokio::sync::Mutex<Option<Open>>,
    /// Running "Set up a server" wizard (SSH connection, credentials only here).
    setup: tokio::sync::Mutex<Option<setup::Session>>,
    /// Folders with bundled `fsip-serverd` programs.
    bundles: std::sync::Mutex<Vec<PathBuf>>,
    /// Debug builds only (demo, tests): check `admin@1` at this address after setup
    /// instead of the public one.
    verify_url: std::sync::Mutex<Option<String>>,
    /// Paths on the server for "Set up a server" (default: usual Linux locations).
    layout: std::sync::Mutex<fsip_provision::plan::layout::Layout>,
    /// Tests and demos only: HTTP client for the public checks.
    public_http: std::sync::Mutex<Option<reqwest::Client>>,
}

impl std::fmt::Debug for Studio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Studio")
            .field("data_dir", &self.data_dir)
            .finish_non_exhaustive()
    }
}

/// Name of the keychain entry.
fn secret_name(server_id: &str) -> String {
    format!("project-passphrase/{server_id}")
}

impl Studio {
    /// New Studio; `data_dir` for app settings.
    pub fn new(data_dir: PathBuf, secrets: Box<dyn SecretStore>) -> Self {
        Self {
            data_dir,
            secrets,
            state: tokio::sync::Mutex::new(None),
            setup: tokio::sync::Mutex::new(None),
            bundles: std::sync::Mutex::new(Vec::new()),
            verify_url: std::sync::Mutex::new(None),
            layout: std::sync::Mutex::new(fsip_provision::plan::layout::Layout::standard()),
            public_http: std::sync::Mutex::new(None),
        }
    }

    /// Does the passphrase survive a restart (keychain available)?
    pub fn keyring(&self) -> bool {
        self.secrets.persistent()
    }

    fn prefs_path(&self) -> PathBuf {
        self.data_dir.join("studio-prefs.json")
    }

    /// Settings.
    pub fn prefs(&self) -> AppPrefs {
        fsip_cli::fsutil::read_json_opt(&self.prefs_path())
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    fn save_prefs(&self, p: &AppPrefs) {
        let _ = std::fs::create_dir_all(&self.data_dir);
        let _ = fsip_cli::fsutil::write_json_pretty(&self.prefs_path(), p);
    }

    /// Turn "Open the last store on start" on or off.
    pub fn set_open_last(&self, on: bool) {
        let mut p = self.prefs();
        p.open_last = Some(on);
        self.save_prefs(&p);
    }

    /// Recently opened stores with name and whether the passphrase is stored.
    pub fn recent_stores(&self) -> Vec<RecentStore> {
        self.prefs()
            .recent
            .into_iter()
            .map(|dir| {
                let p = Project::open(Path::new(&dir)).ok();
                let sid = p
                    .as_ref()
                    .and_then(|p| p.server_id().ok())
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                RecentStore {
                    name: p
                        .as_ref()
                        .and_then(|p| p.config.server.name.resolve(&["en", "de"]))
                        .unwrap_or_default()
                        .to_owned(),
                    saved: !sid.is_empty() && self.stored_passphrase(&sid).is_some(),
                    exists: p.is_some(),
                    server_id: sid,
                    dir,
                }
            })
            .collect()
    }

    /// On start: open the last store right away if the setting is on
    /// (default) and its passphrase is stored. `None` = nothing attempted;
    /// `Some(Err(locked, stored=wrong))` if the stored one no longer matches.
    pub async fn auto_open(&self) -> Option<Result<project::ProjectSummary>> {
        if self.prefs().open_last == Some(false) {
            return None;
        }
        let last = self.recent_stores().into_iter().next()?;
        if !last.saved {
            return None;
        }
        Some(self.open(&last.dir, None, false).await)
    }

    /// Is the passphrase of the open store stored?
    pub async fn passphrase_saved(&self) -> Result<bool> {
        let sid = self.with(|o| Ok(o.p.server_id()?.to_string())).await?;
        Ok(self.stored_passphrase(&sid).is_some())
    }

    /// Remember (`true`) or forget (`false`) the open store's passphrase in the
    /// keychain. Remembering needs a persistent keychain.
    pub async fn remember_passphrase(&self, on: bool) -> Result<bool> {
        let (sid, pass) = self
            .with(|o| Ok((o.p.server_id()?.to_string(), o.pass.clone())))
            .await?;
        if on && !self.keyring() {
            return Err(StudioError::new(
                "no_keyring",
                "this computer has no system keychain",
            ));
        }
        self.store_passphrase(&sid, on.then_some(pass.as_str()))?;
        Ok(self.stored_passphrase(&sid).is_some())
    }

    fn remember_recent(&self, dir: &Path) {
        let mut p = self.prefs();
        let d = dir.display().to_string();
        p.recent.retain(|x| *x != d);
        p.recent.insert(0, d);
        p.recent.truncate(8);
        self.save_prefs(&p);
    }

    /// Access to the open project.
    pub async fn with<T>(&self, f: impl FnOnce(&mut Open) -> Result<T>) -> Result<T> {
        let mut g = self.state.lock().await;
        let o = g
            .as_mut()
            .ok_or_else(|| StudioError::new("no_project", "no project is open"))?;
        f(o)
    }

    /// Project and passphrase for longer work outside the lock.
    pub async fn snapshot(
        &self,
    ) -> Result<(
        Project,
        Zeroizing<String>,
        ProjectMeta,
        Option<Arc<AdminClient>>,
    )> {
        self.with(|o| {
            Ok((
                o.p.clone(),
                o.pass.clone(),
                o.meta.clone(),
                o.client.clone(),
            ))
        })
        .await
    }

    /// Sets the open project.
    async fn set_open(&self, o: Open) {
        self.remember_recent(&o.p.dir);
        *self.state.lock().await = Some(o);
    }

    /// Closes the project (the passphrase is forgotten, the keychain entry stays).
    pub async fn close(&self) {
        *self.state.lock().await = None;
    }

    /// Stored passphrase of a project.
    pub fn stored_passphrase(&self, server_id: &str) -> Option<Zeroizing<String>> {
        self.secrets.get(&secret_name(server_id)).ok().flatten()
    }

    /// Store or delete the passphrase in the keychain.
    pub fn store_passphrase(&self, server_id: &str, pass: Option<&str>) -> Result<()> {
        let r = match pass {
            Some(p) => self.secrets.set(&secret_name(server_id), p),
            None => self.secrets.delete(&secret_name(server_id)),
        };
        r.map_err(|e| StudioError::new("io", e.to_string()))
    }
}
