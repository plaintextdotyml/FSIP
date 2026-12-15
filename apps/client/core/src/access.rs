//! End of a right (spec §8 "End of a right") and access state of the library
//! (client guide §3, decision 1).
//!
//! Principles:
//! - A right only counts as ended once a **freshly verified** list with a higher
//!   `revision` lists the item with `state: "ended"` or no longer at all. Expired
//!   heads, `offline_until`, signing out or an unreachable server are not an end.
//! - On an end: cancel jobs, discard staging, delete content keys,
//!   no more updates. The content stays installed and launchable ("Finders Keepers").
//! - `on_revoke: "remove"` is a request: notice and an uninstall button. Without
//!   user action, content is only uninstalled if the policy allows it AND the
//!   server is managed; then after the program exits and with saves backed up.

use fsip_protocol::{EndedReason, EntitlementsItems, ItemId, OnRevoke, ServerId, UtcTime};
use serde::{Deserialize, Serialize};

use crate::core::ClientCore;
use crate::error::Result;
use crate::install::SaveChoice;
use crate::library::LibraryRecord;
use crate::net::Transport;
use crate::scope::CacheScope;
use crate::servers::ServerRecord;

/// Lead time for the notice "Access ends on …" (spec §8: 14 days).
pub const ENDING_NOTICE_SECS: i64 = 14 * 86_400;

/// What the client does with ended, removable content.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Removal {
    /// Nothing (`keep`).
    #[default]
    None,
    /// Uninstalling is offered (`remove`, not managed or without policy).
    Offered,
    /// Removed automatically as soon as the program is not running (managed + policy).
    Scheduled,
}

/// Stored end of a right (in the library, so it survives signing out).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndedRecord {
    /// Reason (`None`: entry missing entirely – "The server no longer lists this right").
    pub reason: Option<EndedReason>,
    /// Time according to the server.
    pub ended_at: Option<UtcTime>,
    /// Effective `on_revoke`.
    pub on_revoke: OnRevoke,
    /// What the client does with it.
    pub removal: Removal,
    /// The one-time notice (dialog for `remove`) has been shown.
    #[serde(default)]
    pub notice_shown: bool,
}

/// Access state of a library entry (server guide §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessState {
    /// Right exists (or is not needed).
    Active,
    /// Right ends within 14 days at most.
    Ending,
    /// Right ended.
    Ended,
    /// Updates paused (signed out, expired, other account, server removed,
    /// background updates off).
    Paused,
}

/// Reason for "Updates paused".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseReason {
    /// Not signed in.
    LoggedOut,
    /// Sign-in expired.
    Expired,
    /// Installed under another account.
    OtherAccount,
    /// Server removed from the list.
    ServerRemoved,
    /// Background updates off for the server.
    BackgroundOff,
}

/// Access for the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccessView {
    /// State.
    pub state: AccessState,
    /// Reason for the end (`refunded`, …), `None` if the entry is missing.
    pub reason: Option<String>,
    /// End (RFC 3339).
    pub ended_at: Option<String>,
    /// End of the right according to the list (RFC 3339), if known.
    pub valid_until: Option<String>,
    /// `keep` or `remove`.
    pub on_revoke: Option<String>,
    /// What the client does with the content.
    pub removal: Removal,
    /// The one-time notice for `remove` is still pending.
    pub notice_pending: bool,
    /// Reason for `paused`.
    pub pause_reason: Option<PauseReason>,
    /// The server reports security updates for signed-in accounts (`advisory`).
    pub advisory: bool,
}

impl AccessView {
    fn active() -> Self {
        Self {
            state: AccessState::Active,
            reason: None,
            ended_at: None,
            valid_until: None,
            on_revoke: None,
            removal: Removal::None,
            notice_pending: false,
            pause_reason: None,
            advisory: false,
        }
    }
}

/// Does the content need a right from the list (profile `entitlements`)?
pub fn needs_entitlement(lib: &LibraryRecord, rec: &ServerRecord) -> bool {
    matches!(lib.access.as_str(), "entitlement" | "purchase")
        && rec.manifest.has_profile("entitlements")
}

/// How does the right to `item` end according to the freshly verified list? `None`: right exists.
/// If the entry is missing entirely, it counts as ended without a reason and with `keep` (spec §8).
pub fn ended_in(
    list: &EntitlementsItems,
    item: &ItemId,
) -> Option<(Option<EndedReason>, Option<UtcTime>, OnRevoke)> {
    match list.for_item(item) {
        Some(e) if e.is_active() => None,
        Some(e) => Some((e.ended_reason.clone(), e.ended_at, e.on_revoke_effective())),
        None => Some((None, None, OnRevoke::Keep)),
    }
}

/// Event after a verified end (for the UI).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RevocationEvent {
    /// Server.
    pub server_id: String,
    /// Content.
    pub item_id: String,
    /// Name.
    pub name: String,
    /// Reason.
    pub reason: Option<String>,
    /// Removal.
    pub removal: Removal,
}

/// Result of an automatic removal (logged).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovalLogEntry {
    /// Time (Unix seconds).
    pub at: i64,
    /// Server.
    pub server_id: String,
    /// Content.
    pub item_id: String,
    /// Reason.
    pub reason: Option<String>,
    /// Result.
    pub outcome: String,
}

impl<T: Transport> ClientCore<T> {
    /// Reconciles a server's library with a **freshly verified** list
    /// (called only from [`Self::fetch_entitlements`] after verifying signature,
    /// binding and increasing `revision`). Ended rights: cancel jobs,
    /// discard staging, delete keys, mark. Rights that exist again
    /// clear the mark.
    pub(crate) fn apply_entitlement_list(
        &self,
        rec: &ServerRecord,
        list: &EntitlementsItems,
    ) -> Result<Vec<RevocationEvent>> {
        let scope = Self::account_scope(rec);
        let mut events = Vec::new();
        for mut lib in self.db.library::<LibraryRecord>()? {
            if lib.server_id != rec.server_id || !needs_entitlement(&lib, rec) {
                continue;
            }
            // Installed under another account: not an end, but "paused".
            if let (Some(owner), Some(cur)) = (&lib.owner_account, &scope) {
                if owner != cur.as_str() {
                    continue;
                }
            }
            let item = ItemId::new(lib.item_id.clone());
            match ended_in(list, &item) {
                None => {
                    if lib.ended.take().is_some() || lib.owner_account.is_none() {
                        lib.owner_account = scope.as_ref().map(|s| s.as_str().to_owned());
                        self.db.put_library(&rec.server_id, &lib.item_id, &lib)?;
                    }
                }
                Some((reason, at, on_revoke)) => {
                    if lib.ended.as_ref().is_some_and(|e| e.reason == reason) {
                        continue;
                    }
                    let removal = match on_revoke {
                        OnRevoke::Remove if self.policy.auto_remove_allowed(&rec.origin) => {
                            Removal::Scheduled
                        }
                        OnRevoke::Remove => Removal::Offered,
                        _ => Removal::None,
                    };
                    self.end_access(rec, &mut lib, scope.as_ref())?;
                    lib.ended = Some(EndedRecord {
                        reason: reason.clone(),
                        ended_at: at,
                        on_revoke,
                        removal,
                        notice_shown: false,
                    });
                    self.db.put_library(&rec.server_id, &lib.item_id, &lib)?;
                    let _ = self.notice_access_ended(
                        &rec.server_id,
                        &lib.item_id,
                        &lib.name,
                        reason.as_ref().map(ToString::to_string),
                    );
                    events.push(RevocationEvent {
                        server_id: rec.server_id.to_string(),
                        item_id: lib.item_id.clone(),
                        name: lib.name.clone(),
                        reason: reason.map(|r| r.to_string()),
                        removal,
                    });
                }
            }
        }
        Ok(events)
    }

    /// Immediate measures on a verified end (spec §8.3).
    fn end_access(
        &self,
        rec: &ServerRecord,
        lib: &mut LibraryRecord,
        scope: Option<&CacheScope>,
    ) -> Result<()> {
        self.cancel_jobs_for(&rec.server_id, &lib.item_id);
        if lib.update.as_ref().is_some_and(|u| u.staged.is_some()) {
            let _ = fsip_delivery::Staging::new(&lib.install_dir).discard();
        }
        lib.update = None;
        self.delete_item_keys(&rec.server_id, &lib.item_id, scope)
    }

    /// Deletes the remembered content keys of an item (all accounts of the server).
    fn delete_item_keys(
        &self,
        id: &ServerId,
        item: &str,
        _scope: Option<&CacheScope>,
    ) -> Result<()> {
        let marker = format!("/content/{item}/");
        for name in self.db.personal_secret_names(id)? {
            if name.contains(&marker) {
                // Key first, then the name: if deletion fails, the
                // name stays for a later attempt.
                if self.os.secrets.delete(&name).is_ok() {
                    self.db.forget_secret(id, &name)?;
                }
            }
        }
        Ok(())
    }

    /// Access state of an entry (server guide §2).
    pub(crate) fn access_view(
        &self,
        lib: &LibraryRecord,
        rec: Option<&ServerRecord>,
    ) -> AccessView {
        let mut v = AccessView::active();
        if let Some(e) = &lib.ended {
            v.state = AccessState::Ended;
            v.reason = e.reason.as_ref().map(ToString::to_string);
            v.ended_at = e.ended_at.map(|t| t.to_string());
            v.on_revoke = Some(e.on_revoke.to_string());
            v.removal = e.removal;
            v.notice_pending = e.removal == Removal::Offered && !e.notice_shown;
            return v;
        }
        let Some(rec) = rec else {
            v.state = AccessState::Paused;
            v.pause_reason = Some(PauseReason::ServerRemoved);
            return v;
        };
        if needs_entitlement(lib, rec) {
            let scope = Self::account_scope(rec);
            let pause = match rec.account.state_name().as_str() {
                "signed_in" | "offline" => match (&lib.owner_account, &scope) {
                    (Some(owner), Some(cur)) if owner != cur.as_str() => {
                        Some(PauseReason::OtherAccount)
                    }
                    _ => None,
                },
                "expired" => Some(PauseReason::Expired),
                _ => Some(PauseReason::LoggedOut),
            };
            if let Some(p) = pause {
                v.state = AccessState::Paused;
                v.pause_reason = Some(p);
                v.advisory = matches!(p, PauseReason::LoggedOut | PauseReason::Expired)
                    && rec
                        .timestamp
                        .as_ref()
                        .is_some_and(|t| t.security_advisory());
                return v;
            }
            let until = rec
                .account
                .entitlements
                .as_ref()
                .and_then(|e| e.items.for_item(&ItemId::new(lib.item_id.clone())))
                .and_then(|e| e.valid_until);
            if let Some(until) = until {
                v.valid_until = Some(until.to_string());
                if until.unix() - self.now() <= ENDING_NOTICE_SECS {
                    v.state = AccessState::Ending;
                }
            }
        }
        if !self.background_updates_on(&rec.server_id) {
            v.state = AccessState::Paused;
            v.pause_reason = Some(PauseReason::BackgroundOff);
        }
        v
    }

    /// The notice for `remove` has been shown (once per item, server guide §2).
    pub fn revoke_notice_shown(&self, id: &ServerId, item: &str) -> Result<()> {
        let mut lib = self.lib(id, item)?;
        if let Some(e) = lib.ended.as_mut() {
            e.notice_shown = true;
            self.db.put_library(id, item, &lib)?;
        }
        Ok(())
    }

    /// Automatic removal (spec §8.5): only entries with `Removal::Scheduled`
    /// (policy `entitlements.auto_remove` AND managed server, checked at the end
    /// and again here), only when the program is not running; saves are backed up
    /// first, every operation is logged.
    pub async fn apply_removals(&self) -> Vec<RemovalLogEntry> {
        let mut out = Vec::new();
        let Ok(libs) = self.db.library::<LibraryRecord>() else {
            return out;
        };
        for lib in libs {
            let Some(e) = &lib.ended else { continue };
            if e.removal != Removal::Scheduled {
                continue;
            }
            let origin = self
                .load_server(&lib.server_id)
                .ok()
                .flatten()
                .map(|r| r.origin);
            if !origin.is_some_and(|o| self.policy.auto_remove_allowed(&o)) {
                continue;
            }
            if self.processes.is_running(&lib.server_id, &lib.item_id)
                || crate::process::files_in_use(&lib.install_dir)
            {
                continue;
            }
            let outcome = match self
                .uninstall(&lib.server_id, &lib.item_id, SaveChoice::Backup)
                .await
            {
                Ok(_) => "removed".to_owned(),
                Err(err) => format!("failed: {err}"),
            };
            let entry = RemovalLogEntry {
                at: self.now(),
                server_id: lib.server_id.to_string(),
                item_id: lib.item_id.clone(),
                reason: e.reason.as_ref().map(ToString::to_string),
                outcome,
            };
            let _ = self.log_removal(&entry);
            out.push(entry);
        }
        out
    }

    fn log_removal(&self, entry: &RemovalLogEntry) -> Result<()> {
        use std::io::Write as _;
        let path = self.cfg.data_dir.join("removals.log");
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| crate::ClientError::io(path.display(), e))?;
        let line = serde_json::to_string(entry)?;
        writeln!(f, "{line}").map_err(|e| crate::ClientError::io(path.display(), e))
    }

    /// Log of automatic removals (for admins and tests).
    pub fn removal_log(&self) -> Vec<RemovalLogEntry> {
        std::fs::read_to_string(self.cfg.data_dir.join("removals.log"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fsip_protocol::{Entitlement, EntitlementSource, EntitlementState, Grant};

    fn ent(
        item: &str,
        state: Option<EntitlementState>,
        reason: Option<EndedReason>,
    ) -> Entitlement {
        Entitlement {
            item: ItemId::new(item),
            grant: if state.is_some() {
                vec![]
            } else {
                vec![Grant::Download]
            },
            source: EntitlementSource::Purchase,
            channels: None,
            valid_until: None,
            on_revoke: Some(OnRevoke::Remove),
            seat: None,
            ended_at: reason
                .as_ref()
                .map(|_| "2026-12-10T14:03:00Z".parse().unwrap()),
            state,
            ended_reason: reason,
        }
    }

    #[test]
    fn end_only_with_ended_or_missing_entry() {
        let list = EntitlementsItems {
            items: vec![
                ent("a.active", None, None),
                ent(
                    "a.gone",
                    Some(EntitlementState::Ended),
                    Some(EndedReason::Refunded),
                ),
            ],
            spaces: Vec::new(),
        };
        list.validate().unwrap();
        assert!(ended_in(&list, &ItemId::new("a.active")).is_none());
        let (r, at, o) = ended_in(&list, &ItemId::new("a.gone")).unwrap();
        assert_eq!(r, Some(EndedReason::Refunded));
        assert!(at.is_some());
        assert_eq!(o, OnRevoke::Remove);
        // Missing entirely: end without a reason, always `keep`.
        let (r, _, o) = ended_in(&list, &ItemId::new("a.unknown")).unwrap();
        assert!(r.is_none());
        assert_eq!(o, OnRevoke::Keep);
    }

    #[test]
    fn old_lists_with_run_and_lock() {
        let raw = br#"{"items": [{"item": "a.b", "grant": ["download", "run"],
            "source": "purchase", "on_revoke": "lock"}]}"#;
        let list: EntitlementsItems = serde_json::from_slice(raw).unwrap();
        list.validate().unwrap();
        let e = &list.items[0];
        assert!(e.is_active());
        assert!(e.has(&Grant::Download));
        assert!(!e.grant[1].is_known(), "run is no longer a right");
        assert_eq!(e.on_revoke_effective(), OnRevoke::Keep);
        // `ended` without a reason is rejected.
        let bad: EntitlementsItems = serde_json::from_slice(
            br#"{"items": [{"item": "a.b", "grant": [], "source": "purchase", "state": "ended"}]}"#,
        )
        .unwrap();
        assert!(bad.validate().is_err());
    }
}
