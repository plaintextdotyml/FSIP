//! Facade of the core service.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine as _;
use fsip_auth::browser::BrowserOpener;
use fsip_auth::{SecretStore, ServerSession};
use fsip_install::{AdminBridge, Platform};
use fsip_policy::Policy;
use fsip_protocol::ServerId;
use fsip_trust::{ServerVerifier, TrustedRoot};

use crate::clock::CoreClock;
use crate::db::Db;
use crate::error::{ClientError, Result};
use crate::net::{PolicyFetcher, Transport};
use crate::platform::HostPlatform;
use crate::process::Tracker;
use crate::servers::ServerRecord;

/// Startup settings.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// Folder for database, journals, staging metadata.
    pub data_dir: PathBuf,
    /// Default folder for installs (suggestion; the policy can set it).
    pub install_root: PathBuf,
    /// Languages in order (BCP 47), e.g. `["de-DE", "de"]`.
    pub languages: Vec<String>,
    /// User's country (ISO 3166-1 alpha-2) for age ratings and country profile.
    pub country: String,
    /// ID for `FSIP-Client`.
    pub client_name: String,
    /// Platform of this computer.
    pub host: HostPlatform,
    /// Folder for saves (`save_paths.base`).
    pub save_dirs: crate::install::SaveDirs,
}

/// Replaceable parts of the operating system.
pub struct OsBackends {
    /// Key store.
    pub secrets: Box<dyn SecretStore>,
    /// Runner for user steps.
    pub platform: Box<dyn Platform>,
    /// Path to admin rights.
    pub admin: Box<dyn AdminBridge>,
    /// System-Browser.
    pub browser: Box<dyn BrowserOpener>,
    /// Default apps for files and the file manager.
    pub files: Box<dyn crate::files::FileOpener>,
}

impl std::fmt::Debug for OsBackends {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OsBackends")
            .field("persistent_secrets", &self.secrets.persistent())
            .finish_non_exhaustive()
    }
}

/// Core service.
pub struct ClientCore<T: Transport> {
    pub(crate) cfg: ClientConfig,
    pub(crate) db: Db,
    pub(crate) policy: Arc<Policy>,
    pub(crate) transport: T,
    pub(crate) clock: CoreClock,
    pub(crate) os: OsBackends,
    pub(crate) sessions: tokio::sync::Mutex<HashMap<ServerId, ServerSession>>,
    pub(crate) processes: Tracker,
    /// Serializes changes to server records (sync, install).
    pub(crate) op_lock: tokio::sync::Mutex<()>,
    /// Connection status per server (memory).
    pub(crate) connections: std::sync::Mutex<HashMap<ServerId, crate::connection::ConnState>>,
    /// Open store (section "Connection model"): `None` = the UI reports
    /// nothing (tests, tools; then every store counts as open), `Some(None)` =
    /// no store open.
    pub(crate) entered: std::sync::Mutex<Option<Option<ServerId>>>,
    /// Download manager.
    pub(crate) downloads: crate::downloads::Manager,
    /// Account data without a persistent key store (memory only, appendix B2).
    pub(crate) volatile: crate::vault::Volatile,
    /// Pending FSIP links (spec §4 "Links"; memory only).
    pub(crate) links: std::sync::Mutex<crate::links::LinkQueue>,
    /// New notifications (bell, system notifications).
    pub(crate) notices_tx: tokio::sync::broadcast::Sender<crate::notify::Notice>,
}

impl<T: Transport> std::fmt::Debug for ClientCore<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientCore")
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

pub(crate) fn b64(v: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(v)
}

pub(crate) fn unb64(s: &str) -> Result<Vec<u8>> {
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|_| ClientError::Db("Base64 in the database".into()))
}

impl<T: Transport> ClientCore<T> {
    /// Starts the core service.
    pub fn new(
        cfg: ClientConfig,
        db: Db,
        policy: Policy,
        transport: T,
        clock: CoreClock,
        os: OsBackends,
    ) -> Self {
        let db_max_job = db.max_job_id().unwrap_or(0);
        Self {
            cfg,
            db,
            policy: Arc::new(policy),
            transport,
            clock,
            os,
            sessions: tokio::sync::Mutex::new(HashMap::new()),
            processes: Tracker::default(),
            op_lock: tokio::sync::Mutex::new(()),
            connections: std::sync::Mutex::new(HashMap::new()),
            entered: std::sync::Mutex::new(None),
            downloads: crate::downloads::Manager::new(db_max_job),
            volatile: crate::vault::Volatile::default(),
            links: std::sync::Mutex::new(crate::links::LinkQueue::default()),
            notices_tx: tokio::sync::broadcast::channel(64).0,
        }
        .migrated()
    }

    fn migrated(self) -> Self {
        if let Err(e) = self.migrate_account_data() {
            eprintln!("FSIP: account data migration: {e}");
        }
        self
    }

    /// Subscribe to new notifications (Tauri: event `core:notice`).
    pub fn subscribe_notices(&self) -> tokio::sync::broadcast::Receiver<crate::notify::Notice> {
        self.notices_tx.subscribe()
    }

    /// Download manager (network/power and storage replaceable for tests).
    pub fn download_manager(&self) -> &crate::downloads::Manager {
        &self.downloads
    }

    /// Settings.
    pub fn config(&self) -> &ClientConfig {
        &self.cfg
    }

    /// Policy.
    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    /// Does a sign-in survive a restart? (Not without Secret Service, appendix B2.)
    pub fn persistent_secrets(&self) -> bool {
        self.os.secrets.persistent()
    }

    /// Clock.
    pub fn clock(&self) -> &CoreClock {
        &self.clock
    }

    /// Transport.
    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// Local database (intended read-only: display, tests).
    pub fn db(&self) -> &Db {
        &self.db
    }

    /// Key store (tests use it to check deletion on sign-out).
    pub fn secrets(&self) -> &dyn SecretStore {
        self.os.secrets.as_ref()
    }

    /// Now per the core's clock (Unix seconds).
    pub fn clock_now(&self) -> i64 {
        self.now()
    }

    /// Now (computer clock or test clock).
    pub(crate) fn now(&self) -> i64 {
        fsip_trust::Clock::now_unix(&self.clock)
    }

    pub(crate) fn record(&self, id: &ServerId) -> Result<ServerRecord> {
        self.load_server(id)?
            .ok_or_else(|| ClientError::NotFound(format!("Server {id}")))
    }

    /// Verifier from the stored state.
    pub(crate) fn verifier(&self, rec: &ServerRecord) -> Result<ServerVerifier<CoreClock>> {
        let root = TrustedRoot::from_stored(&unb64(&rec.root_payload)?, rec.server_id)?;
        Ok(ServerVerifier::new(
            root,
            rec.trust.clone(),
            self.clock.clone(),
        ))
    }

    /// Writes the verifier's state into the record.
    pub(crate) fn absorb(rec: &mut ServerRecord, v: &ServerVerifier<CoreClock>) {
        rec.trust = v.state().clone();
        rec.root_payload = b64(v.root().payload());
    }

    /// Policy-checked fetcher for a server.
    pub(crate) fn fetcher(&self, rec: &ServerRecord) -> Result<PolicyFetcher<T::F>> {
        Ok(PolicyFetcher::new(
            self.transport.fetcher(rec.zone)?,
            self.policy.clone(),
            rec.zone,
        ))
    }

    /// Folder for journals.
    pub(crate) fn journal_path(&self, id: &ServerId, item: &str) -> PathBuf {
        self.cfg
            .data_dir
            .join("journal")
            .join(id.0.to_hex())
            .join(format!("{}.json", fsip_install::naming::slug(item)))
    }
}
