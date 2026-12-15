//! Data contract of the download manager (client guide §3a, server guide §2): jobs, classes, states,
//! wait reasons. Not protocol, but a matter of the reference client.

use std::path::PathBuf;

use fsip_protocol::ServerId;
use serde::{Deserialize, Serialize};

/// Kind of job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    /// Initial install.
    Install,
    /// Update (load into staging, switch over after the program exits).
    Update,
    /// Pre-download (`release_at`).
    Preload,
    /// Change components (same version, different selection; spec §7 "Components", client guide §3).
    Components,
}

/// Priority class (smaller = more important).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobClass {
    /// Triggered by the user ("Install", "Update now").
    User,
    /// Required and security updates.
    Required,
    /// Automatic updates.
    Auto,
    /// Pre-downloads.
    Preload,
}

impl JobClass {
    /// Automatic job (without user action)?
    pub fn is_automatic(self) -> bool {
        matches!(self, Self::Auto | Self::Preload)
    }
}

/// State of a job (server guide §2 "States and wait reasons").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    /// Waiting for a free slot.
    Queued,
    /// Loading.
    Active,
    /// Paused by the user.
    Paused,
    /// Waiting for a reason (`wait_reason`).
    Waiting,
    /// Verifying files.
    Verifying,
    /// Fully staged, switch-over pending (program running).
    Ready,
    /// Switching over.
    Applying,
    /// Done.
    Done,
    /// Failed (no automatic retry).
    Failed,
    /// Cancelled.
    Canceled,
}

impl JobState {
    /// Final state?
    pub fn is_final(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Canceled)
    }

    /// Occupies a slot?
    pub fn is_running(self) -> bool {
        matches!(self, Self::Active | Self::Verifying | Self::Applying)
    }
}

/// Reason for `waiting`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    /// Outside the time window for automatic jobs.
    Window,
    /// Metered connection.
    Metered,
    /// On battery.
    Battery,
    /// A program is running.
    RunningApp,
    /// Retry after a temporary error.
    Backoff,
    /// Server busy (429/503 with `Retry-After`).
    RateLimited,
    /// Maintenance at the server.
    Maintenance,
    /// Not enough space.
    DiskSpace,
    /// Sign-in expired or missing.
    NeedsLogin,
    /// No connection.
    Offline,
}

/// Options of a job (no secrets: a license key lives in the
/// key store, never in the database).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobOptions {
    /// Channel.
    pub channel: Option<String>,
    /// Target folder.
    pub location: Option<PathBuf>,
    /// Consent to the driver warning.
    #[serde(default)]
    pub confirm_kernel_driver: bool,
    /// Launch after the update ("Update and launch").
    #[serde(default)]
    pub launch_after: bool,
    /// Desired components (install, "Manage…" → Components).
    #[serde(default)]
    pub components: Option<Vec<String>>,
}

/// A job (stored in the table `jobs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobRecord {
    /// ID.
    pub id: u64,
    /// Server.
    pub server_id: ServerId,
    /// Content.
    pub item_id: String,
    /// Display name.
    pub name: String,
    /// Kind.
    pub kind: JobKind,
    /// Class.
    pub class: JobClass,
    /// State.
    pub state: JobState,
    /// Reason for `waiting`.
    pub wait_reason: Option<WaitReason>,
    /// Next attempt (Unix seconds).
    pub retry_at: Option<i64>,
    /// `Retry-After` came from the server (no "Try now").
    #[serde(default)]
    pub retry_after_server: bool,
    /// Consecutive failures.
    #[serde(default)]
    pub attempts: u32,
    /// Bytes done (loaded or reused).
    pub bytes_done: u64,
    /// All bytes.
    pub bytes_total: u64,
    /// Reused from existing files.
    pub reused_bytes: u64,
    /// Order within the class (smaller = earlier).
    pub position: i64,
    /// Enqueued (Unix seconds).
    pub created_at: i64,
    /// Done (Unix seconds).
    pub finished_at: Option<i64>,
    /// Error (one sentence, without tokens and addresses with access tokens).
    pub error: Option<String>,
    /// Technical details of the error.
    pub error_detail: Option<String>,
    /// Error code for the UI (translated there, e.g. `delivery`, `blocked`).
    #[serde(default)]
    pub error_code: Option<String>,
    /// Options.
    pub opts: JobOptions,
    /// Version before.
    pub version_from: Option<String>,
    /// Version after.
    pub version_to: Option<String>,
    /// "Download now": window, metered connection, battery and running programs
    /// do not apply to this job.
    #[serde(default)]
    pub force_now: bool,
    /// Account under which the job needs keys (account scope), for
    /// `needs_login` and cancellation on sign-out.
    #[serde(default)]
    pub account_scope: Option<String>,
}

/// Job for the UI (server guide §1).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JobView {
    /// ID.
    pub job_id: u64,
    /// Server.
    pub server_id: String,
    /// Server name.
    pub server_name: String,
    /// Content.
    pub item_id: String,
    /// Name.
    pub name: String,
    /// Icon (asset hash) from the cached catalog; empty = monogram.
    pub icon: String,
    /// Accent color of the server.
    pub accent: Option<crate::dto::AccentView>,
    /// Kind.
    pub kind: JobKind,
    /// Class.
    pub class: JobClass,
    /// State.
    pub state: JobState,
    /// Wait reason.
    pub wait_reason: Option<WaitReason>,
    /// Next attempt (Unix seconds).
    pub retry_at: Option<i64>,
    /// `Retry-After` from the server.
    pub retry_after_server: bool,
    /// Bytes done.
    pub bytes_done: u64,
    /// All bytes.
    pub bytes_total: u64,
    /// Reused bytes.
    pub reused_bytes: u64,
    /// Speed (bytes/s, moving).
    pub speed_bps: u64,
    /// Speed still being calculated (first seconds): "Calculating…".
    #[serde(default)]
    pub speed_calculating: bool,
    /// Remaining time (seconds), if it can be estimated.
    pub eta_seconds: Option<u64>,
    /// Pause or cancel requested, still winding down ("Pausing…", "Cancelling…").
    #[serde(default)]
    pub stopping: Option<super::transfer::StopKind>,
    /// Position in the queue (0 = next).
    pub position: usize,
    /// Error.
    pub error: Option<String>,
    /// Technical details.
    pub error_detail: Option<String>,
    /// Error code (translated by the UI).
    pub error_code: Option<String>,
    /// Version before → after.
    pub version_from: Option<String>,
    /// Version after.
    pub version_to: Option<String>,
    /// Done (Unix seconds).
    pub finished_at: Option<i64>,
    /// The content has a launch entry (for "Launch"/"Open" on finished jobs).
    pub launchable: bool,
}

/// Downloads page (server guide §1).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DownloadsView {
    /// Overall speed (bytes/s).
    pub speed_bps: u64,
    /// Speed still being calculated (first seconds): "Calculating…".
    #[serde(default)]
    pub speed_calculating: bool,
    /// Remaining time of the active job.
    pub eta_seconds: Option<u64>,
    /// Everything paused.
    pub all_paused: bool,
    /// Global wait reason (e.g. metered connection for automatic jobs).
    pub global_wait: Option<WaitReason>,
    /// Jobs: active first, then queue, waiting, ready, failed, done.
    pub jobs: Vec<JobView>,
    /// Counter for the sidebar: active and waiting jobs.
    pub badge_count: usize,
    /// Dot in the sidebar (error or `needs_login`).
    pub attention: bool,
}
