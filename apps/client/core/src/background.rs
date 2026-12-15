//! Sessions and background contact per server (decision 3, server guide §3).
//!
//! Three contact classes:
//!
//! | Class | Server | Contact |
//! | --- | --- | --- |
//! | Entered | the one store in the foreground | live notices or polling per `poll` (`events`) |
//! | Background | at least one installed item, background updates on | `timestamp.json` anonymously, every 6 h with jitter and once after start |
//! | Dormant | all others | no contact without user action |
//!
//! Tokens are only sent for specific tasks (entitlement head at most every
//! 24 h, keys). The background never starts a sign-in: expired
//! sessions set jobs to `needs_login`, with a notification at most once per
//! server in 7 days.

use fsip_protocol::ServerId;
use fsip_protocol::timestamp::{Poll, REFERENCE_BACKGROUND_SECONDS};
use serde::Serialize;

use crate::core::ClientCore;
use crate::library::LibraryRecord;
use crate::net::Transport;
use crate::servers::ServerRecord;

/// Renew the entitlement head in the background at most every 24 hours.
pub const ENTITLEMENT_REFRESH_SECS: i64 = 86_400;
/// Notification "Sign-in expired" at most once in 7 days.
pub const EXPIRED_NOTICE_SECS: i64 = 7 * 86_400;

/// Contact class of a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContactClass {
    /// In the foreground.
    Entered,
    /// Background polling.
    Background,
    /// No contact without user action.
    Dormant,
}

/// Background polling schedule of a server (for the "Background" card).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackgroundPlan {
    /// Class.
    pub class: ContactClass,
    /// Interval in seconds.
    pub interval_seconds: u64,
    /// Last check.
    pub last_check: Option<i64>,
    /// Next check (approximately).
    pub next_check: Option<i64>,
    /// Installed content from this server.
    pub installed: usize,
    /// Of which with sign-in for updates.
    pub protected: usize,
}

/// Event of a background run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BackgroundEvent {
    /// Server was checked.
    Checked {
        /// Server.
        server_id: String,
        /// New updates queued.
        queued: usize,
    },
    /// Sign-in expired (notification, at most every 7 days per server).
    LoginExpired {
        /// Server.
        server_id: String,
        /// Server name.
        server_name: String,
    },
}

/// Random jitter ±10 % (deterministic from server ID and period, so
/// not all clients ask at the same time).
fn spread(id: &ServerId, interval: u64, slot: i64) -> i64 {
    let tenth = (interval / 10).max(1);
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in id.0.to_hex().bytes().chain(slot.to_le_bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    i64::try_from(h % (2 * tenth)).unwrap_or(0) - i64::try_from(tenth).unwrap_or(0)
}

impl<T: Transport> ClientCore<T> {
    fn installed_of(&self, id: &ServerId) -> Vec<LibraryRecord> {
        self.db
            .library::<LibraryRecord>()
            .unwrap_or_default()
            .into_iter()
            .filter(|l| &l.server_id == id)
            .collect()
    }

    /// Interval for background polling: policy (1–168 h), otherwise 6 h; never shorter than
    /// the server's `poll.background_seconds` (server guide §3).
    pub fn background_interval(&self, rec: &ServerRecord) -> u64 {
        let own = self
            .policy
            .updates
            .background_check_hours
            .map(|h| u64::from(h.clamp(1, 168)) * 3600)
            .unwrap_or(REFERENCE_BACKGROUND_SECONDS);
        Poll::background_interval(rec.timestamp.as_ref().and_then(|t| t.poll.as_ref()), own)
    }

    /// Schedule of a server.
    pub fn background_plan(&self, id: &ServerId, entered: Option<&ServerId>) -> BackgroundPlan {
        let installed = self.installed_of(id);
        let protected = installed.iter().filter(|l| l.access != "free").count();
        let prefs = self.server_prefs(id);
        let rec = self.load_server(id).ok().flatten();
        let interval = rec
            .as_ref()
            .map(|r| self.background_interval(r))
            .unwrap_or(REFERENCE_BACKGROUND_SECONDS);
        let class = if entered == Some(id) {
            ContactClass::Entered
        } else if installed.is_empty() || !self.background_updates_on(id) {
            ContactClass::Dormant
        } else {
            ContactClass::Background
        };
        let next = (class == ContactClass::Background).then(|| match prefs.last_background_check {
            None => self.now(),
            Some(t) => {
                let slot = t / i64::try_from(interval.max(1)).unwrap_or(1);
                t + i64::try_from(interval).unwrap_or(0) + spread(id, interval, slot)
            }
        });
        BackgroundPlan {
            class,
            interval_seconds: interval,
            last_check: prefs.last_background_check,
            next_check: next,
            installed: installed.len(),
            protected,
        }
    }

    /// One background polling pass over all registered servers (including
    /// ones just added). `entered` is the store in the foreground (its own polling
    /// via `events`). `first_run`: once shortly after program start.
    pub async fn background_tick(
        &self,
        entered: Option<&ServerId>,
        first_run: bool,
    ) -> Vec<BackgroundEvent> {
        let mut events = Vec::new();
        let ids: Vec<ServerId> = self
            .load_servers()
            .unwrap_or_default()
            .into_iter()
            .map(|r| r.server_id)
            .collect();
        for id in ids {
            let plan = self.background_plan(&id, entered);
            if plan.class != ContactClass::Background {
                continue;
            }
            let mut prefs = self.server_prefs(&id);
            let due = first_run
                && prefs
                    .last_background_check
                    .is_none_or(|t| self.now() - t > 600)
                || plan.next_check.is_some_and(|t| t <= self.now());
            if !due {
                continue;
            }
            prefs.last_background_check = Some(self.now());
            let _ = self.put_server_prefs(&id, &prefs);
            // Anonymous: timestamp (conditional) and, on a new snapshot, the sync.
            let mut queued = 0;
            if self.sync(&id).await.is_ok() {
                let _ = self.check_updates(&id).await;
                queued = self.run_auto_updates(&id).await;
                // News from the just-verified snapshot (no further contact).
                let _ = self.collect_news(&id).await;
            }
            let _ = self.notices_access_ending(&id);
            // Tokens only for a specific task: entitlement head at most every
            // 24 hours and only for installed content with a right.
            if plan.protected > 0 {
                if let Some(e) = self.background_account(&id).await {
                    events.push(e);
                }
            }
            events.push(BackgroundEvent::Checked {
                server_id: id.to_string(),
                queued,
            });
        }
        events
    }

    async fn background_account(&self, id: &ServerId) -> Option<BackgroundEvent> {
        let rec = self.load_server(id).ok().flatten()?;
        if !rec.manifest.has_profile("entitlements") {
            return None;
        }
        let mut prefs = self.server_prefs(id);
        let state = rec.account.state_name();
        if state == "signed_in" {
            let due = prefs
                .last_entitlement_refresh
                .is_none_or(|t| self.now() - t >= ENTITLEMENT_REFRESH_SECS);
            if !due {
                return None;
            }
            prefs.last_entitlement_refresh = Some(self.now());
            let _ = self.put_server_prefs(id, &prefs);
            // Renews silently via the refresh token; never opens a browser.
            let _ = self.refresh_account(id).await;
        }
        let rec = self.load_server(id).ok().flatten()?;
        if rec.account.state_name() != "expired" {
            return None;
        }
        let mut prefs = self.server_prefs(id);
        if prefs
            .last_expired_notice
            .is_some_and(|t| self.now() - t < EXPIRED_NOTICE_SECS)
        {
            return None;
        }
        prefs.last_expired_notice = Some(self.now());
        let _ = self.put_server_prefs(id, &prefs);
        let _ = self.notice_login_expired(id);
        let l = crate::text::Localizer::new(&self.languages());
        Some(BackgroundEvent::LoginExpired {
            server_id: id.to_string(),
            server_name: l.text(&rec.manifest.server.name),
        })
    }
}
