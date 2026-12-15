//! Launching and tracking apps (client guide §3: switch-over only after the process exits).

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Child;
use std::sync::Mutex;

use fsip_delivery::{SafeRelPath, Staging};
use fsip_protocol::ServerId;
use serde::Serialize;

use crate::core::ClientCore;
use crate::error::{ClientError, Result};
use crate::net::Transport;

/// A running process.
#[derive(Debug)]
struct Running {
    child: Child,
    started: i64,
}

/// Processes launched by the client.
#[derive(Debug, Default)]
pub struct Tracker {
    running: Mutex<BTreeMap<(String, String), Running>>,
}

/// Minimum run time after which a launch counts as successful (seconds).
pub const OK_AFTER_SECONDS: i64 = 10;

/// Event after a process exits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExitEvent {
    /// Server.
    pub server_id: String,
    /// Content.
    pub item_id: String,
    /// Successful (exit 0 or ran long enough).
    pub success: bool,
    /// Offer a rollback to the previous version (first launch after an update failed).
    pub offer_rollback: bool,
    /// A prepared update was switched over now.
    pub update_applied: bool,
}

fn key(id: &ServerId, item: &str) -> (String, String) {
    (id.to_string(), item.to_owned())
}

impl Tracker {
    /// Is the item running (launched by the client)?
    pub fn is_running(&self, id: &ServerId, item: &str) -> bool {
        self.running
            .lock()
            .map(|m| m.contains_key(&key(id, item)))
            .unwrap_or(false)
    }

    /// Is any item launched by the client running?
    pub fn any_running(&self) -> bool {
        self.running.lock().map(|m| !m.is_empty()).unwrap_or(false)
    }

    fn insert(&self, id: &ServerId, item: &str, child: Child, now: i64) {
        if let Ok(mut m) = self.running.lock() {
            m.insert(
                key(id, item),
                Running {
                    child,
                    started: now,
                },
            );
        }
    }

    /// Collect exited processes: (server, item, success).
    fn reap(&self, now: i64) -> Vec<(String, String, bool)> {
        let mut out = Vec::new();
        if let Ok(mut m) = self.running.lock() {
            let mut done = Vec::new();
            for (k, r) in m.iter_mut() {
                if let Ok(Some(status)) = r.child.try_wait() {
                    let ok = status.success() || now - r.started >= OK_AFTER_SECONDS;
                    done.push((k.clone(), ok));
                }
            }
            for (k, ok) in done {
                m.remove(&k);
                out.push((k.0, k.1, ok));
            }
        }
        out
    }
}

/// Sets the execute bit (Unix).
pub fn set_mode(p: &Path, exec: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(
            p,
            std::fs::Permissions::from_mode(if exec { 0o755 } else { 0o644 }),
        );
    }
    #[cfg(not(unix))]
    {
        let _ = (p, exec);
    }
}

/// Creates a relative link.
pub fn symlink(target: &str, link: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).map_err(|e| ClientError::io(link.display(), e))
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(target, link)
            .map_err(|e| ClientError::io(link.display(), e))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (target, link);
        Err(ClientError::Unsupported("Links".into()))
    }
}

/// Is a program from the folder running that the client did not launch itself?
/// (Linux: `/proc/*/exe`; other systems: only self-launched processes.)
pub fn files_in_use(dir: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        let Ok(canon) = dir.canonicalize() else {
            return false;
        };
        let Ok(rd) = std::fs::read_dir("/proc") else {
            return false;
        };
        rd.flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .chars()
                    .all(|c| c.is_ascii_digit())
            })
            .any(|e| {
                std::fs::read_link(e.path().join("exe")).is_ok_and(|exe| exe.starts_with(&canon))
            })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = dir;
        false
    }
}

impl<T: Transport> ClientCore<T> {
    /// Launches an app – only on explicit request (client guide §2.3). Rights, sign-in
    /// and `offline_until` never block launching (decision 1). With a
    /// required update, `NeedsUpdate` is returned; with `start_outdated` the
    /// old version launches anyway (after a warning in the UI; not if the policy
    /// hides that). Damaged installs are repaired first. Without a delegation
    /// the store operator counts as the publisher (client guide §2.8, no prompt).
    pub async fn launch(
        &self,
        id: &ServerId,
        item: &str,
        launch_id: Option<&str>,
        confirm_first_start: bool,
        start_outdated: bool,
    ) -> Result<()> {
        let mut lib = self.lib(id, item)?;
        if self.processes.is_running(id, item) {
            return Err(ClientError::State("already running".into()));
        }
        if lib.damaged {
            return Err(ClientError::Blocked("damaged; repair it first".into()));
        }
        if let Some(n) = self.update_notice_for(&lib).await {
            if !(start_outdated && n.can_start_outdated) {
                return Err(ClientError::NeedsUpdate {
                    version: n.version,
                    security: n.security,
                    can_start_outdated: n.can_start_outdated,
                });
            }
        }
        // Client guide §2.8 "publisher proof": without a delegation the store operator is the
        // publisher; its `targets` signature is the proof. With a delegation the
        // install verifies the publisher signature strictly (otherwise no install).
        // So no launch needs its own confirmation; `confirm_first_start`
        // remains for older callers and is ignored.
        let _ = confirm_first_start;
        lib.first_start_confirmed = true;
        lib.last_launched = Some(self.now());
        self.db.put_library(id, item, &lib)?;
        let manifest = lib.current.manifest()?;
        // The client does not run launch entries of a component that is not installed
        // (spec §7 "Components", 5.3); without one, the first available entry applies.
        let available = |e: &&fsip_protocol::LaunchEntry| {
            fsip_protocol::components::launch_available(e, &lib.current.components)
        };
        let entry = match launch_id {
            Some(l) => manifest.launch_by_id(l),
            None => manifest
                .launch
                .as_ref()
                .and_then(|v| v.iter().find(available)),
        }
        .ok_or_else(|| ClientError::NotFound("launch entry".into()))?;
        if !available(&entry) {
            return Err(ClientError::Blocked(
                "this start entry needs a component that is not installed".into(),
            ));
        }
        if !self
            .cfg
            .host
            .runs(&manifest.target.os, &manifest.target.arch)
        {
            return Err(ClientError::Unsupported("download-only target".into()));
        }
        let exec = SafeRelPath::parse(&entry.exec)?.join_to(&lib.install_dir);
        let workdir = match entry.workdir.as_deref() {
            None | Some(".") | Some("") => lib.install_dir.clone(),
            Some(w) => SafeRelPath::parse_dir(w)?.join_to(&lib.install_dir),
        };
        let prefix = fsip_protocol::ItemId::new(item).env_prefix();
        let mut cmd = std::process::Command::new(&exec);
        cmd.args(entry.args.iter().flatten()).current_dir(&workdir);
        for (k, v) in entry.env.iter().flatten() {
            if k.starts_with(&prefix) {
                cmd.env(k, v);
            }
        }
        let child = cmd
            .spawn()
            .map_err(|e| ClientError::io(exec.display(), e))?;
        self.processes.insert(id, item, child, self.now());
        Ok(())
    }

    /// Collects exited apps: after the first successful launch the previous
    /// version is removed, otherwise a rollback is offered; prepared updates are
    /// switched over now.
    pub async fn poll_processes(&self) -> Vec<ExitEvent> {
        let mut events = Vec::new();
        for (sid, item, success) in self.processes.reap(self.now()) {
            let Ok(id) = sid.parse::<ServerId>() else {
                continue;
            };
            let Ok(mut lib) = self.lib(&id, &item) else {
                continue;
            };
            let mut offer_rollback = false;
            if !lib.started_ok_since_switch {
                if success {
                    let _ = Staging::new(&lib.install_dir).finalize();
                    lib.previous = None;
                    lib.started_ok_since_switch = true;
                } else {
                    offer_rollback = lib.previous.is_some();
                }
                let _ = self.db.put_library(&id, &item, &lib);
            }
            let mut update_applied = false;
            if lib.update.as_ref().is_some_and(|u| u.staged.is_some()) && !offer_rollback {
                let _guard = self.op_lock.lock().await;
                update_applied = self.apply_update_locked(&id, &item).await.is_ok();
            }
            events.push(ExitEvent {
                server_id: sid,
                item_id: item,
                success,
                offer_rollback,
                update_applied,
            });
        }
        events
    }
}
