//! Queue, scheduler and execution of jobs.

use std::sync::Arc;
use std::time::Duration;

use fsip_protocol::{ServerId, ServerStatus};

use super::model::{
    DownloadsView, JobClass, JobKind, JobOptions, JobRecord, JobState, JobView, WaitReason,
};
use super::settings::{DownloadSettings, DownloadSettingsView, MeteredChoice};
use super::transfer::{Signal, StopKind};
use crate::core::ClientCore;
use crate::dto::LibraryView;
use crate::error::{ClientError, Result};
use crate::net::Transport;

const SETTINGS_KEY: &str = "download_settings";
/// Re-check when space is low (server guide §2: every 10 minutes).
pub const DISK_RECHECK_SECS: i64 = 600;
/// How many finished jobs the list shows (server guide §1).
pub const RECENT_DONE: usize = 20;
/// Minimum battery level for automatic jobs on battery.
pub const BATTERY_MIN_PERCENT: u8 = 30;

/// Result of executing a job.
#[derive(Debug)]
pub enum Executed {
    /// Done (installed or switched over).
    Done(Box<LibraryView>),
    /// Update is staged, the program is still running.
    Ready(Box<LibraryView>),
}

/// What happens to the job after an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextStep {
    /// Wait (reason, next attempt, `Retry-After` from the server).
    Wait(WaitReason, Option<i64>, bool),
    /// Paused by the user.
    Pause,
    /// Cancelled.
    Cancel,
    /// Back into the queue (preemption).
    Requeue,
    /// Permanent error.
    Fail,
}

/// Classifies an error per spec §9 "Load and retries".
pub fn classify(e: &ClientError, now: i64, attempts: u32, rand01: f64) -> NextStep {
    use fsip_delivery::FetchError as F;
    let backoff =
        || now + i64::try_from(super::limits::backoff_secs(attempts.max(1), rand01)).unwrap_or(60);
    match e {
        ClientError::Interrupted(StopKind::Pause) => NextStep::Pause,
        ClientError::Interrupted(StopKind::Cancel) => NextStep::Cancel,
        ClientError::Interrupted(StopKind::Yield) => NextStep::Requeue,
        ClientError::InsufficientSpace { .. } => {
            NextStep::Wait(WaitReason::DiskSpace, Some(now + DISK_RECHECK_SECS), false)
        }
        ClientError::Auth(fsip_auth::AuthError::NotSignedIn | fsip_auth::AuthError::Expired) => {
            NextStep::Wait(WaitReason::NeedsLogin, None, false)
        }
        ClientError::Fetch(F::Busy {
            retry_after: Some(s),
            ..
        }) => NextStep::Wait(
            WaitReason::RateLimited,
            Some(now + i64::try_from(*s).unwrap_or(60).max(1)),
            true,
        ),
        ClientError::Fetch(F::Network(_)) => {
            NextStep::Wait(WaitReason::Offline, Some(backoff()), false)
        }
        ClientError::NotConnected { .. } => {
            NextStep::Wait(WaitReason::Offline, Some(backoff()), false)
        }
        ClientError::Fetch(f) if f.is_transient() => {
            NextStep::Wait(WaitReason::Backoff, Some(backoff()), false)
        }
        _ => NextStep::Fail,
    }
}

/// Removes access tokens from error texts (server guide §1 "Details … without addresses
/// with access tokens").
pub fn sanitize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_query = false;
    for ch in s.chars() {
        if ch == '?' {
            in_query = true;
            out.push_str("?…");
            continue;
        }
        if in_query && (ch.is_whitespace() || ch == ')' || ch == '"') {
            in_query = false;
        }
        if !in_query {
            out.push(ch);
        }
    }
    out
}

fn rand01() -> f64 {
    let mut b = [0u8; 8];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    (u64::from_le_bytes(b) >> 11) as f64 / (1u64 << 53) as f64
}

fn sort_key(j: &JobRecord) -> (JobClass, i64, u64) {
    (j.class, j.position, j.id)
}

impl<T: Transport> ClientCore<T> {
    // ------------------------------------------------------------ Settings

    fn stored_settings(&self) -> DownloadSettings {
        self.db
            .setting::<DownloadSettings>(SETTINGS_KEY)
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// Effective settings (the policy takes precedence).
    pub fn download_settings(&self) -> DownloadSettingsView {
        self.stored_settings().effective(&self.policy)
    }

    pub(crate) fn settings_eff(&self) -> DownloadSettings {
        self.download_settings().settings
    }

    /// Save settings.
    pub fn set_download_settings(&self, s: DownloadSettings) -> Result<DownloadSettingsView> {
        let mut s = s.sanitized();
        s.all_paused = self.stored_settings().all_paused;
        self.db.put_setting(SETTINGS_KEY, &s)?;
        self.downloads.notify.notify_waiters();
        Ok(s.effective(&self.policy))
    }

    // ----------------------------------------------------------------- Storage

    pub(crate) fn save_job(&self, j: &JobRecord) -> Result<()> {
        self.db.put_job(j.id, j)
    }

    /// All jobs.
    pub fn jobs(&self) -> Vec<JobRecord> {
        self.db.jobs().unwrap_or_default()
    }

    fn job_rec(&self, id: u64) -> Result<JobRecord> {
        self.db
            .job(id)?
            .ok_or_else(|| ClientError::NotFound(format!("job {id}")))
    }

    fn open_job_for(&self, id: &ServerId, item: &str) -> Option<JobRecord> {
        self.jobs()
            .into_iter()
            .find(|j| &j.server_id == id && j.item_id == item && !j.state.is_final())
    }

    // ------------------------------------------------------------- Enqueue

    /// Enqueues a job. If there already is an open one for the content,
    /// it is reused (class only upgraded).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enqueue(
        &self,
        id: &ServerId,
        item: &str,
        name: &str,
        kind: JobKind,
        class: JobClass,
        opts: JobOptions,
        versions: (Option<String>, Option<String>),
        not_before: Option<i64>,
    ) -> Result<JobRecord> {
        let now = self.now();
        if let Some(mut j) = self.open_job_for(id, item) {
            let mut changed = false;
            if class < j.class {
                j.class = class;
                changed = true;
            }
            if class == JobClass::User {
                if j.state == JobState::Paused {
                    j.state = JobState::Queued;
                }
                j.opts.launch_after |= opts.launch_after;
                j.force_now = true;
                changed = true;
            }
            if changed {
                self.save_job(&j)?;
                self.preempt_for(&j);
                self.downloads.notify.notify_waiters();
            }
            return Ok(j);
        }
        let position = self
            .jobs()
            .iter()
            .filter(|j| !j.state.is_final())
            .map(|j| j.position)
            .max()
            .unwrap_or(0)
            + 1;
        let rec = self.load_server(id)?;
        let j = JobRecord {
            id: self.downloads.next_id(),
            server_id: *id,
            item_id: item.to_owned(),
            name: name.to_owned(),
            kind,
            class,
            state: JobState::Queued,
            wait_reason: None,
            retry_at: not_before,
            retry_after_server: false,
            attempts: 0,
            bytes_done: 0,
            bytes_total: 0,
            reused_bytes: 0,
            position,
            created_at: now,
            finished_at: None,
            error: None,
            error_detail: None,
            error_code: None,
            opts,
            version_from: versions.0,
            version_to: versions.1,
            force_now: class == JobClass::User,
            account_scope: rec
                .as_ref()
                .and_then(Self::account_scope)
                .map(|s| s.as_str().to_owned()),
        };
        self.save_job(&j)?;
        self.preempt_for(&j);
        self.downloads.notify.notify_waiters();
        Ok(j)
    }

    /// A user job preempts a running automatic job when all
    /// slots are taken (at the next chunk boundary).
    fn preempt_for(&self, j: &JobRecord) {
        if j.class != JobClass::User {
            return;
        }
        let max = usize::from(self.settings_eff().max_active);
        let running: Vec<JobRecord> = self
            .jobs()
            .into_iter()
            .filter(|r| r.state.is_running() && r.id != j.id)
            .collect();
        if running.len() < max {
            return;
        }
        if let Some(victim) = running
            .iter()
            .filter(|r| r.class > JobClass::User && r.state == JobState::Active)
            .max_by_key(|r| sort_key(r))
        {
            if let Some(c) = self.downloads.existing_control(victim.id) {
                c.signal(Signal::Yield);
            }
        }
    }

    // ------------------------------------------------------- User actions

    /// Pause (chunk-exact; verified chunks stay in staging).
    pub fn download_pause(&self, job: u64) -> Result<()> {
        let mut j = self.job_rec(job)?;
        if j.state.is_final() {
            return Ok(());
        }
        if let Some(c) = self.downloads.existing_control(job) {
            c.signal(Signal::Pause);
        }
        if !j.state.is_running() {
            j.state = JobState::Paused;
            j.wait_reason = None;
            self.save_job(&j)?;
        }
        Ok(())
    }

    /// Resume.
    pub fn download_resume(&self, job: u64) -> Result<()> {
        let mut j = self.job_rec(job)?;
        if matches!(
            j.state,
            JobState::Paused | JobState::Waiting | JobState::Failed
        ) {
            j.state = JobState::Queued;
            j.wait_reason = None;
            if !j.retry_after_server {
                j.retry_at = None;
            }
            j.error = None;
            j.error_detail = None;
            j.error_code = None;
            self.save_job(&j)?;
            self.downloads.notify.notify_waiters();
        }
        Ok(())
    }

    /// "Download now" / "Try now": window, metered connection, battery and
    /// running programs no longer apply to this job. A server's `Retry-After`
    /// still applies.
    pub fn download_now(&self, job: u64) -> Result<()> {
        let mut j = self.job_rec(job)?;
        if j.state.is_final() || j.state.is_running() {
            return Ok(());
        }
        j.force_now = true;
        j.state = JobState::Queued;
        j.wait_reason = None;
        if !j.retry_after_server {
            j.retry_at = None;
        }
        self.save_job(&j)?;
        self.downloads.notify.notify_waiters();
        Ok(())
    }

    /// Cancel: staging is discarded.
    pub fn download_cancel(&self, job: u64) -> Result<()> {
        let mut j = self.job_rec(job)?;
        if j.state.is_final() {
            return Ok(());
        }
        if let Some(c) = self.downloads.existing_control(job) {
            if j.state.is_running() {
                c.signal(Signal::Cancel);
                return Ok(());
            }
        }
        self.discard_job_staging(&j);
        j.state = JobState::Canceled;
        j.finished_at = Some(self.now());
        self.save_job(&j)
    }

    fn discard_job_staging(&self, j: &JobRecord) {
        let dir = match self
            .db
            .library_entry::<crate::library::LibraryRecord>(&j.server_id, &j.item_id)
        {
            Ok(Some(lib)) => {
                if let Some(u) = lib.update.as_ref().filter(|u| u.staged.is_some()) {
                    let _ = u;
                    let mut lib = lib.clone();
                    if let Some(u) = lib.update.as_mut() {
                        u.staged = None;
                    }
                    let _ = self.db.put_library(&j.server_id, &j.item_id, &lib);
                }
                Some(lib.install_dir)
            }
            _ => self.planned_dir(j),
        };
        if let Some(d) = dir {
            let _ = fsip_delivery::Staging::new(d).discard();
        }
    }

    /// Cancels all open jobs of an item (end of a right, sign-out).
    pub(crate) fn cancel_jobs_for(&self, id: &ServerId, item: &str) {
        for j in self.jobs() {
            if &j.server_id == id && j.item_id == item && !j.state.is_final() {
                let _ = self.download_cancel(j.id);
            }
        }
    }

    /// Cancels all open jobs of a server that need an account
    /// (sign-out, server guide §3.5). Free content keeps loading anonymously.
    pub(crate) fn cancel_account_jobs(&self, id: &ServerId) {
        let protected = |item: &str| {
            self.db
                .library_entry::<crate::library::LibraryRecord>(id, item)
                .ok()
                .flatten()
                .is_some_and(|l| l.access != "free")
        };
        for j in self.jobs() {
            if &j.server_id == id
                && !j.state.is_final()
                && (j.account_scope.is_some() || protected(&j.item_id))
            {
                let _ = self.download_cancel(j.id);
            }
        }
    }

    /// Orders the queue (without running and finished jobs).
    fn queue_order(&self) -> Vec<JobRecord> {
        let mut q: Vec<JobRecord> = self
            .jobs()
            .into_iter()
            .filter(|j| {
                matches!(
                    j.state,
                    JobState::Queued | JobState::Waiting | JobState::Paused
                )
            })
            .collect();
        q.sort_by_key(sort_key);
        q
    }

    /// Moves a job by `delta` places (negative = up). It takes on
    /// the neighbor's class so the order visibly applies.
    pub fn download_move(&self, job: u64, delta: i32) -> Result<()> {
        let q = self.queue_order();
        let Some(idx) = q.iter().position(|j| j.id == job) else {
            return Ok(());
        };
        let target = (idx as i64 + i64::from(delta)).clamp(0, q.len() as i64 - 1) as usize;
        if target == idx {
            return Ok(());
        }
        let mut order: Vec<JobRecord> = q;
        let mut moved = order.remove(idx);
        // The order is (class, position): moving ahead of a more important job
        // takes on its class; moving behind a less important one
        // takes on that class.
        if target < idx {
            if let Some(next) = order.get(target) {
                moved.class = moved.class.min(next.class);
            }
        } else if let Some(prev) = order.get(target.saturating_sub(1)) {
            moved.class = moved.class.max(prev.class);
        }
        order.insert(target, moved);
        for (i, mut j) in order.into_iter().enumerate() {
            j.position = i as i64;
            self.save_job(&j)?;
        }
        self.downloads.notify.notify_waiters();
        Ok(())
    }

    /// "Up next": to the front of the queue (becomes a user job).
    pub fn download_next(&self, job: u64) -> Result<()> {
        let mut j = self.job_rec(job)?;
        if j.state.is_final() || j.state.is_running() {
            return Ok(());
        }
        let min = self
            .queue_order()
            .iter()
            .map(|j| j.position)
            .min()
            .unwrap_or(0);
        j.class = JobClass::User;
        j.position = min - 1;
        j.force_now = true;
        if j.state == JobState::Paused {
            j.state = JobState::Queued;
        }
        self.save_job(&j)?;
        self.preempt_for(&j);
        self.downloads.notify.notify_waiters();
        Ok(())
    }

    /// "Pause all" (`true`) or "Resume all" (`false`).
    pub fn downloads_pause_all(&self, pause: bool) -> Result<()> {
        let mut s = self.stored_settings();
        s.all_paused = pause;
        self.db.put_setting(SETTINGS_KEY, &s)?;
        for j in self.jobs() {
            if j.state.is_final() {
                continue;
            }
            if pause {
                self.download_pause(j.id)?;
            } else if j.state == JobState::Paused {
                self.download_resume(j.id)?;
            }
        }
        self.downloads.notify.notify_waiters();
        Ok(())
    }

    /// "Clear list": remove finished and cancelled jobs.
    pub fn downloads_clear_finished(&self) -> Result<()> {
        for j in self.jobs() {
            if matches!(j.state, JobState::Done | JobState::Canceled) {
                self.db.delete_job(j.id)?;
            }
        }
        Ok(())
    }

    /// After a restart: jobs that were running resume; jobs paused by the user
    /// stay paused (server guide §2 "Restart").
    pub fn recover_jobs(&self) -> Result<()> {
        for mut j in self.jobs() {
            if j.state.is_running() {
                j.state = JobState::Queued;
                self.save_job(&j)?;
            }
        }
        self.downloads.notify.notify_waiters();
        Ok(())
    }

    /// After a sign-in: re-enqueue waiting `needs_login` jobs.
    pub(crate) fn wake_login_jobs(&self, id: &ServerId) {
        for mut j in self.jobs() {
            if &j.server_id == id && j.wait_reason == Some(WaitReason::NeedsLogin) {
                j.state = JobState::Queued;
                j.wait_reason = None;
                let _ = self.save_job(&j);
            }
        }
        self.downloads.notify.notify_waiters();
    }

    // ------------------------------------------------------------------ Scheduler

    /// A program the client launched is running.
    fn any_app_running(&self) -> bool {
        self.processes.any_running()
    }

    /// Why may a job not start now? (`None` = it may.)
    fn gate(
        &self,
        j: &JobRecord,
        s: &DownloadSettings,
        now: i64,
    ) -> Option<(WaitReason, Option<i64>)> {
        if j.wait_reason == Some(WaitReason::NeedsLogin) {
            let signed_in = self
                .load_server(&j.server_id)
                .ok()
                .flatten()
                .is_some_and(|r| r.account.state_name() == "signed_in");
            if !signed_in {
                return Some((WaitReason::NeedsLogin, None));
            }
        }
        if j.force_now || j.class == JobClass::User {
            return None;
        }
        let rec = self.load_server(&j.server_id).ok().flatten();
        if let Some(ts) = rec.as_ref().and_then(|r| r.timestamp.as_ref()) {
            let in_window = ts
                .maintenance
                .as_ref()
                .is_some_and(|m| m.from.unix() <= now && m.to.is_none_or(|t| now < t.unix()));
            if matches!(ts.status, Some(ServerStatus::Maintenance)) || in_window {
                let until = ts.maintenance.as_ref().and_then(|m| m.to).map(|t| t.unix());
                return Some((WaitReason::Maintenance, until.or(Some(now + 900))));
            }
        }
        // Security and required updates ignore the time window.
        if j.class.is_automatic() {
            if let Some(w) = &s.window {
                if !w.contains(s.local_minute_of_day(now)) {
                    return Some((WaitReason::Window, s.window_opens_at(now)));
                }
            }
        }
        let p = self.downloads.power();
        if p.metered() && s.metered != MeteredChoice::Allow {
            return Some((WaitReason::Metered, Some(now + 300)));
        }
        if s.battery_guard
            && p.on_battery()
            && (p.power_saver() || p.battery_percent().is_some_and(|b| b < BATTERY_MIN_PERCENT))
        {
            return Some((WaitReason::Battery, Some(now + 300)));
        }
        if s.pause_auto_while_running && j.class.is_automatic() && self.any_app_running() {
            return Some((WaitReason::RunningApp, Some(now + 60)));
        }
        None
    }

    /// Picks the next job and marks it active.
    pub async fn claim_next(&self) -> Option<JobRecord> {
        let _g = self.downloads.claim.lock().await;
        let s = self.settings_eff();
        let now = self.now();
        let jobs = self.jobs();
        let running = jobs.iter().filter(|j| j.state.is_running()).count();
        if running >= usize::from(s.max_active) {
            return None;
        }
        let mut cands: Vec<JobRecord> = jobs
            .into_iter()
            .filter(|j| matches!(j.state, JobState::Queued | JobState::Waiting))
            .collect();
        cands.sort_by_key(sort_key);
        for mut j in cands {
            // `retry_at` only holds back retries and the jitter of new jobs;
            // conditions (window, battery, …) are re-checked on every selection.
            let timed = j.state == JobState::Queued
                || matches!(
                    j.wait_reason,
                    Some(
                        WaitReason::Backoff
                            | WaitReason::RateLimited
                            | WaitReason::Offline
                            | WaitReason::DiskSpace
                    )
                );
            if timed && j.retry_at.is_some_and(|t| t > now) {
                continue;
            }
            match self.gate(&j, &s, now) {
                Some((reason, at)) => {
                    if j.wait_reason != Some(reason) || j.state != JobState::Waiting {
                        j.state = JobState::Waiting;
                        j.wait_reason = Some(reason);
                        j.retry_at = at;
                        j.retry_after_server = false;
                        let _ = self.save_job(&j);
                    }
                }
                None => {
                    j.state = JobState::Active;
                    j.wait_reason = None;
                    j.retry_at = None;
                    j.retry_after_server = false;
                    let _ = self.save_job(&j);
                    return Some(j);
                }
            }
        }
        None
    }

    /// Executes a job (marked active) and stores the result.
    pub async fn run_job(&self, mut j: JobRecord) -> (JobRecord, Result<Executed>) {
        let control = self.downloads.control(j.id);
        control.signal(Signal::Run);
        control
            .done
            .store(j.bytes_done, std::sync::atomic::Ordering::Relaxed);
        let res = match j.kind {
            // On the heap: the execution futures are large (debug builds).
            JobKind::Install => Box::pin(self.execute_install(&j, &control)).await,
            JobKind::Update | JobKind::Preload => Box::pin(self.execute_update(&j, &control)).await,
            JobKind::Components => Box::pin(self.execute_components(&j, &control)).await,
        };
        let now = self.now();
        j.bytes_done = control.done.load(std::sync::atomic::Ordering::Relaxed);
        j.bytes_total = control
            .total
            .load(std::sync::atomic::Ordering::Relaxed)
            .max(j.bytes_done);
        j.reused_bytes = control.reused.load(std::sync::atomic::Ordering::Relaxed);
        match &res {
            Ok(Executed::Done(_)) => {
                j.state = JobState::Done;
                j.finished_at = Some(now);
                j.attempts = 0;
                j.error = None;
                j.error_detail = None;
                j.bytes_done = j.bytes_total;
            }
            Ok(Executed::Ready(_)) => {
                j.state = JobState::Ready;
                j.wait_reason = Some(WaitReason::RunningApp);
            }
            Err(e) => {
                j.attempts += 1;
                match classify(e, now, j.attempts, rand01()) {
                    NextStep::Pause => {
                        j.state = JobState::Paused;
                        j.wait_reason = None;
                    }
                    NextStep::Cancel => {
                        self.discard_job_staging(&j);
                        j.state = JobState::Canceled;
                        j.finished_at = Some(now);
                    }
                    NextStep::Requeue => {
                        j.state = JobState::Queued;
                        j.attempts = 0;
                    }
                    NextStep::Wait(reason, at, server) => {
                        j.state = JobState::Waiting;
                        j.wait_reason = Some(reason);
                        j.retry_at = at;
                        j.retry_after_server = server;
                    }
                    NextStep::Fail => {
                        j.state = JobState::Failed;
                        j.finished_at = Some(now);
                        j.error = Some(sanitize(&first_sentence(e)));
                        j.error_code = Some(e.code().to_owned());
                        j.error_detail = Some(sanitize(&format!("{} ({})", e, e.code())));
                    }
                }
                if !matches!(j.state, JobState::Failed) {
                    j.error_detail = Some(sanitize(&e.to_string()));
                }
            }
        }
        // A cancellation during execution may already have ended the job.
        let _ = self.save_job(&j);
        let _ = self.notice_job(&j);
        self.downloads.drop_control(j.id);
        self.downloads.notify.notify_waiters();
        (j, res)
    }

    /// Executes a job immediately (user job from the API, without a worker).
    pub(crate) async fn run_now(&self, j: JobRecord) -> Result<Executed> {
        let j = {
            let _g = self.downloads.claim.lock().await;
            let mut j = self.job_rec(j.id)?;
            if j.state.is_running() {
                return Err(ClientError::State("job already running".into()));
            }
            j.state = JobState::Active;
            j.wait_reason = None;
            j.retry_at = None;
            self.save_job(&j)?;
            j
        };
        let (_, r) = Box::pin(self.run_job(j)).await;
        r
    }

    /// Works through all startable jobs (tests, command line). Returns the number
    /// of executed jobs.
    pub async fn pump_downloads(&self) -> usize {
        let mut n = 0;
        while let Some(j) = self.claim_next().await {
            let _ = self.run_job(j).await;
            n += 1;
            if n > 1000 {
                break;
            }
        }
        self.finish_ready_jobs().await;
        n
    }

    /// Worker for the app: runs permanently, takes jobs as soon as a slot is free.
    /// For 1–3 concurrent jobs start several workers.
    pub async fn download_worker(self: Arc<Self>) {
        loop {
            match self.claim_next().await {
                Some(j) => {
                    let _ = self.run_job(j).await;
                }
                None => {
                    self.finish_ready_jobs().await;
                    let _ = tokio::time::timeout(
                        Duration::from_secs(5),
                        self.downloads.notify.notified(),
                    )
                    .await;
                }
            }
        }
    }

    /// Switch over ready updates whose program is no longer running.
    pub async fn finish_ready_jobs(&self) {
        for mut j in self.jobs() {
            if j.state != JobState::Ready {
                continue;
            }
            let lib = self
                .db
                .library_entry::<crate::library::LibraryRecord>(&j.server_id, &j.item_id)
                .ok()
                .flatten();
            let staged = lib
                .as_ref()
                .is_some_and(|l| l.update.as_ref().is_some_and(|u| u.staged.is_some()));
            if !staged {
                // Already switched over (e.g. after the process exited).
                j.state = JobState::Done;
                j.wait_reason = None;
                j.finished_at = Some(self.now());
                let _ = self.save_job(&j);
                continue;
            }
            if self.apply_update(&j.server_id, &j.item_id).await.is_ok() {
                j.state = JobState::Done;
                j.wait_reason = None;
                j.finished_at = Some(self.now());
                let _ = self.save_job(&j);
                let _ = self.notice_job(&j);
                if j.opts.launch_after {
                    let _ = self
                        .launch(&j.server_id, &j.item_id, None, true, false)
                        .await;
                }
            }
        }
    }

    // ------------------------------------------------------------------ View

    /// Downloads page (server guide §1).
    pub fn downloads(&self) -> DownloadsView {
        let s = self.settings_eff();
        let jobs = self.jobs();
        let l = crate::text::Localizer::new(&self.languages());
        let queue: Vec<u64> = self.queue_order().iter().map(|j| j.id).collect();
        let mut views: Vec<(u8, JobView)> = Vec::new();
        let mut done: Vec<JobView> = Vec::new();
        let mut attention = false;
        let mut badge = 0;
        for j in &jobs {
            let rec = self.load_server(&j.server_id).ok().flatten();
            let control = self.downloads.existing_control(j.id);
            let running = j.state.is_running();
            let (done_b, total, reused, reading) = match control.as_ref().filter(|_| running) {
                Some(c) => (
                    c.done.load(std::sync::atomic::Ordering::Relaxed),
                    c.total.load(std::sync::atomic::Ordering::Relaxed),
                    c.reused.load(std::sync::atomic::Ordering::Relaxed),
                    c.speed(),
                ),
                None => (
                    j.bytes_done,
                    j.bytes_total,
                    j.reused_bytes,
                    super::limits::SpeedReading {
                        bps: 0,
                        calculating: false,
                        stable: false,
                    },
                ),
            };
            let total = total.max(j.bytes_total);
            let speed = reading.bps;
            let eta = super::limits::eta_seconds(reading, done_b, total);
            // Pause/cancel is requested, but the job is still winding down.
            let stopping = control
                .as_ref()
                .filter(|_| running)
                .and_then(|c| match c.current() {
                    Signal::Pause => Some(StopKind::Pause),
                    Signal::Cancel => Some(StopKind::Cancel),
                    _ => None,
                });
            let launchable = self
                .db
                .library_entry::<crate::library::LibraryRecord>(&j.server_id, &j.item_id)
                .ok()
                .flatten()
                .and_then(|lib| lib.current.manifest().ok())
                .and_then(|m| m.launch)
                .is_some_and(|v| !v.is_empty());
            let v = JobView {
                job_id: j.id,
                server_id: j.server_id.to_string(),
                server_name: rec
                    .as_ref()
                    .map(|r| l.text(&r.manifest.server.name))
                    .unwrap_or_else(|| "Removed server".into()),
                item_id: j.item_id.clone(),
                name: j.name.clone(),
                icon: rec
                    .as_ref()
                    .map(|r| self.cached_icon(r, &j.item_id))
                    .unwrap_or_default(),
                accent: rec.as_ref().map(|r| self.accent_for(r)),
                kind: j.kind,
                class: j.class,
                state: j.state,
                wait_reason: j.wait_reason,
                retry_at: j.retry_at,
                retry_after_server: j.retry_after_server,
                bytes_done: done_b,
                bytes_total: total,
                reused_bytes: reused,
                speed_bps: speed,
                speed_calculating: running && reading.calculating && j.state == JobState::Active,
                stopping,
                eta_seconds: eta,
                position: queue.iter().position(|q| *q == j.id).unwrap_or(0),
                error: j.error.clone(),
                error_detail: j.error_detail.clone(),
                error_code: j.error_code.clone(),
                version_from: j.version_from.clone(),
                version_to: j.version_to.clone(),
                finished_at: j.finished_at,
                launchable,
            };
            if matches!(j.state, JobState::Failed) || j.wait_reason == Some(WaitReason::NeedsLogin)
            {
                attention = true;
            }
            if !j.state.is_final() && j.state != JobState::Ready {
                badge += 1;
            }
            let group = match j.state {
                JobState::Active | JobState::Verifying | JobState::Applying => 0,
                JobState::Queued => 1,
                JobState::Waiting | JobState::Paused => 2,
                JobState::Ready => 3,
                JobState::Failed => 4,
                JobState::Done | JobState::Canceled => 5,
            };
            if group == 5 {
                done.push(v);
            } else {
                views.push((group, v));
            }
        }
        views.sort_by_key(|(g, v)| (*g, v.position, v.job_id));
        done.sort_by_key(|v| std::cmp::Reverse(v.finished_at.unwrap_or(0)));
        done.truncate(RECENT_DONE);
        let active: Vec<&JobView> = views
            .iter()
            .filter(|(g, _)| *g == 0)
            .map(|(_, v)| v)
            .collect();
        let speed: u64 = views
            .iter()
            .filter(|(g, _)| *g == 0)
            .map(|(_, v)| v.speed_bps)
            .sum();
        let calculating = speed == 0 && views.iter().any(|(g, v)| *g == 0 && v.speed_calculating);
        let eta = active.first().and_then(|v| v.eta_seconds);
        let p = self.downloads.power();
        let global_wait = if p.metered() && s.metered != MeteredChoice::Allow {
            Some(WaitReason::Metered)
        } else if s.battery_guard && p.on_battery() {
            Some(WaitReason::Battery)
        } else {
            None
        };
        DownloadsView {
            speed_bps: speed,
            speed_calculating: calculating,
            eta_seconds: eta,
            all_paused: s.all_paused,
            global_wait,
            jobs: views.into_iter().map(|(_, v)| v).chain(done).collect(),
            badge_count: badge,
            attention,
        }
    }

    /// Folder of a job that is not installed yet (for discarding).
    fn planned_dir(&self, j: &JobRecord) -> Option<std::path::PathBuf> {
        Some(
            j.opts
                .location
                .clone()
                .unwrap_or_else(|| self.default_dir(&j.server_id, &j.item_id)),
        )
    }
}

fn first_sentence(e: &ClientError) -> String {
    let s = e.to_string();
    s.split(". ").next().unwrap_or(&s).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_errors() {
        use fsip_delivery::FetchError as F;
        let busy = ClientError::Fetch(F::Busy {
            status: 429,
            url: "u".into(),
            retry_after: Some(5),
        });
        assert_eq!(
            classify(&busy, 100, 1, 0.5),
            NextStep::Wait(WaitReason::RateLimited, Some(105), true)
        );
        let busy503 = ClientError::Fetch(F::Busy {
            status: 503,
            url: "u".into(),
            retry_after: None,
        });
        assert!(matches!(
            classify(&busy503, 100, 3, 0.999),
            NextStep::Wait(WaitReason::Backoff, Some(108), false)
        ));
        assert_eq!(
            classify(&ClientError::Fetch(F::Forbidden("u".into())), 0, 1, 0.5),
            NextStep::Fail
        );
        assert!(matches!(
            classify(
                &ClientError::InsufficientSpace {
                    needed: 2,
                    available: 1
                },
                0,
                1,
                0.5
            ),
            NextStep::Wait(WaitReason::DiskSpace, Some(600), false)
        ));
        assert_eq!(
            classify(&ClientError::Interrupted(StopKind::Yield), 0, 1, 0.5),
            NextStep::Requeue
        );
    }

    #[test]
    fn access_token_never_in_error_text() {
        let s = sanitize("HTTP 500: https://cdn.example/c/abc?fsip_grant=eyJ.geheim (x)");
        assert!(!s.contains("geheim"), "{s}");
        assert!(s.contains("https://cdn.example/c/abc?…"));
        assert!(s.ends_with("(x)"));
    }
}
