//! Download manager in the core (decision 2, client guide §3a): a persistently stored
//! queue across all servers.
//!
//! | Part | Task |
//! | --- | --- |
//! | [`model`] | jobs, classes, states, wait reasons, view for the UI |
//! | [`settings`] | settings (concurrent jobs, bandwidth, time window, …) and policy |
//! | [`limits`] | parallelism per host, halving after 429/503, wait times, mirrors, speed |
//! | [`transfer`] | load chunks chunk by chunk, pause, resume |
//! | [`queue`] | enqueue, order, pause/resume/cancel, scheduler, execution |
//!
//! Priority: user jobs before required updates before automatic updates before
//! pre-downloads; within a class in arrival order, reorderable.
//! A user job preempts a running automatic job at the next
//! chunk boundary; that job resumes afterwards.

pub mod limits;
pub mod model;
pub mod queue;
pub mod settings;
pub mod transfer;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub use model::{
    DownloadsView, JobClass, JobKind, JobOptions, JobRecord, JobState, JobView, WaitReason,
};
pub use settings::{DownloadSettings, DownloadSettingsView, MeteredChoice};

use crate::platform::{PowerNet, SystemPowerNet};
use transfer::{Control, Shared};

/// In-memory state of the manager.
pub struct Manager {
    controls: Mutex<HashMap<u64, Arc<Control>>>,
    /// Shared limits.
    pub(crate) shared: Shared,
    /// Wakes workers when the queue changes.
    pub(crate) notify: tokio::sync::Notify,
    next_id: AtomicU64,
    /// Serializes the selection of the next job.
    pub(crate) claim: tokio::sync::Mutex<()>,
    power: Mutex<Arc<dyn PowerNet>>,
    /// Free space (tests only): replaces the query to the operating system.
    space_override: Mutex<Option<u64>>,
}

impl std::fmt::Debug for Manager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Manager")
            .field("next_id", &self.next_id)
            .finish_non_exhaustive()
    }
}

impl Manager {
    /// New manager; numbers continue after `max_id`.
    pub fn new(max_id: u64) -> Self {
        Self {
            controls: Mutex::new(HashMap::new()),
            shared: Shared::default(),
            notify: tokio::sync::Notify::new(),
            next_id: AtomicU64::new(max_id + 1),
            claim: tokio::sync::Mutex::new(()),
            power: Mutex::new(Arc::new(SystemPowerNet)),
            space_override: Mutex::new(None),
        }
    }

    pub(crate) fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::SeqCst)
    }

    pub(crate) fn control(&self, id: u64) -> Arc<Control> {
        let Ok(mut m) = self.controls.lock() else {
            return Arc::new(Control::default());
        };
        m.entry(id).or_default().clone()
    }

    pub(crate) fn existing_control(&self, id: u64) -> Option<Arc<Control>> {
        self.controls.lock().ok()?.get(&id).cloned()
    }

    pub(crate) fn drop_control(&self, id: u64) {
        if let Ok(mut m) = self.controls.lock() {
            m.remove(&id);
        }
    }

    /// Network and power.
    pub fn power(&self) -> Arc<dyn PowerNet> {
        self.power
            .lock()
            .map(|p| p.clone())
            .unwrap_or_else(|_| Arc::new(SystemPowerNet))
    }

    /// Replaces the network and power query (tests, other platforms).
    pub fn set_power(&self, p: Arc<dyn PowerNet>) {
        if let Ok(mut g) = self.power.lock() {
            *g = p;
        }
    }

    /// Set free space (tests); `None` asks the operating system again.
    pub fn set_space_override(&self, bytes: Option<u64>) {
        if let Ok(mut g) = self.space_override.lock() {
            *g = bytes;
        }
        self.notify.notify_waiters();
    }

    pub(crate) fn space_override(&self) -> Option<u64> {
        self.space_override.lock().ok().and_then(|g| *g)
    }
}
