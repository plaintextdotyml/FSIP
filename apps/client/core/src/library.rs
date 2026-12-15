//! Library (server ID + item ID), update detection, required updates (spec §7, client guide §3).
//! Nothing blocks launching installed content (decision 1, "Finders Keepers").

use std::path::PathBuf;

use fsip_protocol::releases::{UpdatePolicy, rollout_group};
use fsip_protocol::{
    Envelope, ReleaseList, ReleaseManifest, ServerId, Sha256Hash, UpdatePolicyType, UtcTime,
};
use serde::{Deserialize, Serialize};

use crate::core::{ClientCore, unb64};
use crate::dto::{LibraryView, LifecycleState, ReleaseInfo};
use crate::error::{ClientError, Result};
use crate::net::Transport;
use crate::platform::HostPlatform;
use crate::servers::ServerRecord;
use crate::text::Localizer;

/// An installed (or prepared) release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledRelease {
    /// `seq`.
    pub seq: u64,
    /// Display version.
    pub version: String,
    /// Channel.
    pub channel: String,
    /// Hash of the manifest head.
    pub manifest_hash: Sha256Hash,
    /// Manifest head (DSSE, Base64) – for helpers, repair, rollback.
    pub manifest_file: String,
    /// Manifest parts (Base64).
    pub parts: Vec<String>,
    /// Publisher delegation, if co-signed.
    pub publisher: Option<String>,
    /// The release's update rule.
    pub update_policy: Option<UpdatePolicy>,
    /// Selected components of this version (spec §7 "Components"; without the base part).
    /// Empty for manifests without components and for installs before this version.
    #[serde(default)]
    pub components: fsip_protocol::components::Selection,
}

impl InstalledRelease {
    /// Verified stored manifest head.
    pub fn manifest(&self) -> Result<ReleaseManifest> {
        let env = Envelope::from_slice(&unb64(&self.manifest_file)?)?;
        Ok(serde_json::from_slice(&env.payload_bytes()?)?)
    }

    /// Parts as bytes.
    pub fn part_bytes(&self) -> Result<Vec<Vec<u8>>> {
        self.parts.iter().map(|p| unb64(p)).collect()
    }
}

/// Library entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryRecord {
    /// Server.
    pub server_id: ServerId,
    /// Content.
    pub item_id: String,
    /// Name (for display without network).
    pub name: String,
    /// Access of the content (`free`, …).
    pub access: String,
    /// Install folder.
    pub install_dir: PathBuf,
    /// Installed release.
    pub current: InstalledRelease,
    /// Previous version (until the first successful launch, client guide §3).
    pub previous: Option<InstalledRelease>,
    /// Available or prepared update.
    pub update: Option<PendingUpdate>,
    /// Automatic updates.
    pub auto_update: bool,
    /// First launch confirmed (client guide §2.8, without publisher proof).
    pub first_start_confirmed: bool,
    /// Launched successfully since the last switch-over.
    pub started_ok_since_switch: bool,
    /// No longer in the catalog.
    pub unavailable: bool,
    /// Hash verification failed.
    pub damaged: bool,
    /// Installed (Unix seconds).
    pub installed_at: i64,
    /// Transfer of the last download.
    #[serde(default)]
    pub last_transfer: Option<crate::dto::TransferStats>,
    /// Account scope (hash) under which it was installed (server guide §3.6); `None` for
    /// free content or installs before this version.
    #[serde(default)]
    pub owner_account: Option<String>,
    /// Right ended (spec §8 "End of a right"), only after a freshly verified list.
    #[serde(default)]
    pub ended: Option<crate::access::EndedRecord>,
    /// Chosen update channel ("Update channel"); `None` = channel of the installed
    /// version (the default channel at install).
    #[serde(default)]
    pub follow_channel: Option<String>,
    /// The user confirmed "Reinstall" in the chosen channel: the next update
    /// may have a lower `seq` (spec §7: highest `seq` per channel wins; switching
    /// back never downgrades automatically).
    #[serde(default)]
    pub channel_reinstall: bool,
    /// Last launched (Unix seconds).
    #[serde(default)]
    pub last_launched: Option<i64>,
    /// Base, if this item is an add-on (`relations.extends`); it then lives
    /// in its own folder inside the base's install folder.
    #[serde(default)]
    pub extends: Option<String>,
    /// Add-on was installed without being named by the base (transition K15).
    #[serde(default)]
    pub addon_unlisted: bool,
}

impl LibraryRecord {
    /// Channel that updates follow.
    pub fn channel(&self) -> &str {
        self.follow_channel
            .as_deref()
            .unwrap_or(self.current.channel.as_str())
    }
}

/// A channel that exists for an item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChannelOption {
    /// `stable`, `beta`, …
    pub channel: String,
    /// Newest version of this channel for this system.
    pub version: String,
    /// Its `seq`.
    pub seq: u64,
}

/// "Update channel" of an installed item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChannelsView {
    /// Chosen channel.
    pub following: String,
    /// Channel of the installed version.
    pub installed_channel: String,
    /// Installed version.
    pub installed_version: String,
    /// Default channel of the item.
    pub default_channel: String,
    /// Channels with a release for this system (default channel first).
    pub options: Vec<ChannelOption>,
    /// A confirmed switch is waiting for the reinstall.
    pub reinstall_pending: bool,
}

/// Result of "Update channel".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChannelSwitch {
    /// Chosen channel.
    pub channel: String,
    /// `update` (newer version in the channel, normal update), `current` (installed
    /// version is the newest of the channel), `reinstall` (the channel has only older
    /// versions: no automatic downgrade, offer a reinstall).
    pub outcome: String,
    /// The version in question.
    pub version: Option<String>,
}

/// Channels of a release list with a release for this system.
pub fn channel_options(list: &ReleaseList, seed: &str, host: &HostPlatform) -> Vec<ChannelOption> {
    let default = list
        .default_channel
        .clone()
        .unwrap_or_else(|| "stable".into());
    let mut names: Vec<String> = Vec::new();
    for r in &list.releases {
        let c = list.channel_of(r).unwrap_or("stable").to_owned();
        if !names.contains(&c) {
            names.push(c);
        }
    }
    let rank = |c: &str| match c {
        c if c == default => 0,
        "stable" => 1,
        "beta" => 2,
        "alpha" => 3,
        "dev" => 4,
        _ => 5,
    };
    names.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.cmp(b)));
    names
        .into_iter()
        .filter_map(|c| {
            select_release(list, &c, seed, host).map(|(r, _)| ChannelOption {
                channel: c.clone(),
                version: r.version.clone(),
                seq: r.seq,
            })
        })
        .collect()
}

/// Update-Information.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingUpdate {
    /// `seq`.
    pub seq: u64,
    /// Display version.
    pub version: String,
    /// Rule.
    pub policy: Option<UpdatePolicy>,
    /// All chunks are staged and verified (client guide §3 "Update ready").
    pub staged: Option<InstalledRelease>,
}

/// Picks the matching release: channel, not revoked, rollout group, platform.
pub fn select_release<'a>(
    list: &'a ReleaseList,
    channel: &str,
    seed: &str,
    host: &HostPlatform,
) -> Option<(&'a fsip_protocol::Release, &'a fsip_protocol::ReleaseTarget)> {
    list.releases
        .iter()
        .filter(|r| list.channel_of(r) == Some(channel))
        .filter(|r| !list.is_revoked(r.seq))
        .filter(|r| r.applies_to_group(rollout_group(seed, &list.item, r.seq)))
        .filter_map(|r| r.target_for(&host.os, &host.arch).map(|t| (r, t)))
        .filter(|(_, t)| host.runs(&t.os, &t.arch))
        .max_by_key(|(r, _)| r.seq)
}

/// Required update offered before the next launch (spec §7, decision 1.4).
/// Does not block launching: "Update and launch" is the main button, "Launch
/// without update" is possible after a warning (unless the policy hides it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateNotice {
    /// Version of the required update.
    pub version: String,
    /// Security update.
    pub security: bool,
    /// Text for the warning.
    pub text: String,
    /// Offer "Launch without update" (policy `updates.hide_outdated_start`).
    pub can_start_outdated: bool,
}

/// Is there a required update? (`required`, `security`, `required_by` after the deadline.)
/// Required applies to all devices in the channel, also outside the rollout group (spec §7).
pub fn update_notice(
    installed_seq: u64,
    list: Option<&ReleaseList>,
    channel: &str,
    host: &HostPlatform,
    now: UtcTime,
    hide_outdated_start: bool,
) -> Option<UpdateNotice> {
    let list = list?;
    let newer = list
        .releases
        .iter()
        .filter(|r| list.channel_of(r) == Some(channel) && r.seq > installed_seq)
        .filter(|r| !list.is_revoked(r.seq))
        .filter(|r| r.target_for(&host.os, &host.arch).is_some());
    for r in newer {
        let Some(p) = &r.update_policy else { continue };
        let (security, text) = match p.policy_type {
            UpdatePolicyType::Security => {
                (true, format!("Security update to {} available", r.version))
            }
            UpdatePolicyType::Required => {
                (false, format!("Required update to {} available", r.version))
            }
            UpdatePolicyType::RequiredBy if p.deadline.is_some_and(|d| now >= d) => (
                false,
                format!("Deadline for the update to {} has passed", r.version),
            ),
            _ => continue,
        };
        return Some(UpdateNotice {
            version: r.version.clone(),
            security,
            text,
            can_start_outdated: !hide_outdated_start,
        });
    }
    None
}

/// Release info for display.
pub fn release_info(list: &ReleaseList, r: &fsip_protocol::Release, l: &Localizer) -> ReleaseInfo {
    ReleaseInfo {
        seq: r.seq,
        version: r.version.clone(),
        channel: list.channel_of(r).unwrap_or("stable").to_owned(),
        update_policy: r
            .update_policy
            .as_ref()
            .map(|p| p.policy_type.to_string())
            .unwrap_or_else(|| "optional".into()),
        deadline: r
            .update_policy
            .as_ref()
            .and_then(|p| p.deadline)
            .map(|d| d.to_string()),
        changelog: r
            .changelog
            .iter()
            .flatten()
            .flat_map(|c| crate::product::text_blocks(&c.blocks, l))
            .collect(),
        revoked: list.is_revoked(r.seq),
        released: r.released_at.map(|t| t.to_string()),
    }
}

impl<T: Transport> ClientCore<T> {
    pub(crate) fn lib(&self, id: &ServerId, item: &str) -> Result<LibraryRecord> {
        self.db
            .library_entry(id, item)?
            .ok_or_else(|| ClientError::NotFound(format!("{item} is not installed")))
    }

    pub(crate) fn rollout_seed(&self, rec: &ServerRecord) -> String {
        rec.account
            .entitlements
            .as_ref()
            .and_then(|e| e.head.rollout_seed.clone())
            .unwrap_or_else(|| rec.device_id.clone())
    }

    /// Release list of an item (verified, from cache or server).
    pub(crate) async fn release_list(
        &self,
        id: &ServerId,
        item: &str,
    ) -> Result<Option<ReleaseList>> {
        Box::pin(self.release_list_inner(id, item)).await
    }

    async fn release_list_inner(&self, id: &ServerId, item: &str) -> Result<Option<ReleaseList>> {
        let mut ctx = self.ctx(id)?;
        let list: Option<ReleaseList> = ctx
            .target(self, &fsip_protocol::snapshot::names::releases(item))
            .await?;
        self.finish(&mut ctx)?;
        if let Some(l) = &list {
            l.validate_structure()?;
            if l.item.as_str() != item {
                return Err(ClientError::Trust(fsip_trust::TrustError::Binding(
                    format!("release list for {} instead of {item}", l.item),
                )));
            }
        }
        Ok(list)
    }

    /// Channels of an installed item ("Update channel"): only channels that exist for
    /// this item and this system; the default channel first.
    pub async fn channels(&self, id: &ServerId, item: &str) -> Result<ChannelsView> {
        let lib = self.lib(id, item)?;
        let rec = self.record(id)?;
        let seed = self.rollout_seed(&rec);
        let list = self.release_list(id, item).await?;
        let mut options = list
            .as_ref()
            .map(|l| channel_options(l, &seed, &self.cfg.host))
            .unwrap_or_default();
        for c in [lib.channel(), lib.current.channel.as_str()] {
            if !options.iter().any(|o| o.channel == c) {
                options.push(ChannelOption {
                    channel: c.to_owned(),
                    version: lib.current.version.clone(),
                    seq: lib.current.seq,
                });
            }
        }
        Ok(ChannelsView {
            following: lib.channel().to_owned(),
            installed_channel: lib.current.channel.clone(),
            installed_version: lib.current.version.clone(),
            default_channel: list
                .as_ref()
                .and_then(|l| l.default_channel.clone())
                .unwrap_or_else(|| "stable".into()),
            options,
            reinstall_pending: lib.channel_reinstall,
        })
    }

    /// Chooses the update channel. If there is a newer version there, it is a normal
    /// update; if the channel only has older versions (e.g. back from Beta to Stable),
    /// the client does not downgrade automatically but reports `reinstall`.
    pub async fn set_channel(
        &self,
        id: &ServerId,
        item: &str,
        channel: &str,
    ) -> Result<ChannelSwitch> {
        let view = self.channels(id, item).await?;
        let Some(opt) = view.options.iter().find(|o| o.channel == channel).cloned() else {
            return Err(ClientError::NotFound(format!(
                "channel {channel} for {item}"
            )));
        };
        {
            let _guard = self.op_lock.lock().await;
            let mut lib = self.lib(id, item)?;
            lib.follow_channel = (channel != lib.current.channel || lib.follow_channel.is_some())
                .then(|| channel.to_owned());
            lib.channel_reinstall = false;
            if lib
                .update
                .as_ref()
                .is_some_and(|u| u.seq != opt.seq || opt.seq <= lib.current.seq)
            {
                lib.update = None;
            }
            self.db.put_library(id, item, &lib)?;
        }
        let _ = self.check_updates(id).await;
        let lib = self.lib(id, item)?;
        let outcome = if opt.seq > lib.current.seq {
            "update"
        } else if opt.seq == lib.current.seq || channel == lib.current.channel {
            "current"
        } else {
            "reinstall"
        };
        Ok(ChannelSwitch {
            channel: channel.to_owned(),
            outcome: outcome.into(),
            version: Some(opt.version),
        })
    }

    /// After "Reinstall": install the newest version of the chosen channel, even
    /// if it is older than the installed one (user job; saves stay,
    /// the install folder is switched over like an update).
    pub fn reinstall_in_channel(
        &self,
        id: &ServerId,
        item: &str,
    ) -> Result<crate::downloads::JobRecord> {
        let mut lib = self.lib(id, item)?;
        if lib.channel() == lib.current.channel {
            return Err(ClientError::State("already in the chosen channel".into()));
        }
        lib.channel_reinstall = true;
        lib.update = None;
        self.db.put_library(id, item, &lib)?;
        self.enqueue_update(id, item, crate::downloads::JobClass::User, false, None)
    }

    /// Checks all installed items of a server for updates (after `sync`).
    pub async fn check_updates(&self, id: &ServerId) -> Result<Vec<LibraryView>> {
        let rec = self.record(id)?;
        let seed = self.rollout_seed(&rec);
        let mut out = Vec::new();
        for mut lib in self.db.library::<LibraryRecord>()? {
            if &lib.server_id != id {
                continue;
            }
            let name = fsip_protocol::snapshot::names::releases(&lib.item_id);
            lib.unavailable = !rec.files.contains_key(&name)
                && !rec
                    .files
                    .contains_key(&fsip_protocol::snapshot::names::item(&lib.item_id));
            if let Some(list) = self.release_list(id, &lib.item_id).await? {
                if lib.channel() == lib.current.channel {
                    lib.channel_reinstall = false;
                }
                let found = select_release(&list, lib.channel(), &seed, &self.cfg.host);
                match found {
                    Some((r, _)) if r.seq > lib.current.seq => {
                        let staged = lib
                            .update
                            .as_ref()
                            .filter(|u| u.seq == r.seq)
                            .and_then(|u| u.staged.clone());
                        lib.update = Some(PendingUpdate {
                            seq: r.seq,
                            version: r.version.clone(),
                            policy: r.update_policy.clone(),
                            staged,
                        });
                    }
                    _ => lib.update = None,
                }
            }
            self.db.put_library(id, &lib.item_id, &lib)?;
            out.push(self.library_view(&lib).await?);
        }
        Ok(out)
    }

    /// Enqueues updates for items with automatic updates (download manager,
    /// client guide §3 steps 2–3). Required and security updates go into the class
    /// `required`, otherwise `auto`; automatic updates start after a new
    /// snapshot with a random delay up to `poll.max_seconds` (spec §9).
    /// Returns the number of enqueued jobs.
    pub async fn run_auto_updates(&self, id: &ServerId) -> usize {
        let mut n = 0;
        let Ok(libs) = self.db.library::<LibraryRecord>() else {
            return 0;
        };
        let max_delay = self
            .load_server(id)
            .ok()
            .flatten()
            .and_then(|r| r.timestamp.and_then(|t| t.poll))
            .and_then(|p| p.max_seconds)
            .unwrap_or(900);
        for lib in libs.into_iter().filter(|l| &l.server_id == id) {
            let auto = self
                .policy
                .updates
                .force_auto_updates
                .unwrap_or(lib.auto_update);
            let Some(u) = &lib.update else { continue };
            if !auto || lib.ended.is_some() {
                continue;
            }
            let required = u.policy.as_ref().is_some_and(|p| {
                matches!(
                    p.policy_type,
                    UpdatePolicyType::Required | UpdatePolicyType::Security
                )
            });
            let (class, not_before) = if required {
                (crate::downloads::JobClass::Required, None)
            } else {
                let delay = jitter_secs(max_delay);
                (crate::downloads::JobClass::Auto, Some(self.now() + delay))
            };
            if u.staged.is_some() {
                // Already downloaded: only switch over if the app is not running.
                let _ = self.apply_update(id, &lib.item_id).await;
                continue;
            }
            if self
                .enqueue_update(id, &lib.item_id, class, false, not_before)
                .is_ok()
            {
                n += 1;
            }
        }
        n
    }

    /// Library (all servers).
    pub async fn library(&self) -> Result<Vec<LibraryView>> {
        let mut out = Vec::new();
        for lib in self.db.library::<LibraryRecord>()? {
            out.push(self.library_view(&lib).await?);
        }
        Ok(out)
    }

    /// Required update before launch (does not block, spec §7).
    pub(crate) async fn update_notice_for(&self, lib: &LibraryRecord) -> Option<UpdateNotice> {
        if lib.ended.is_some() {
            return None;
        }
        let list = match self.load_server(&lib.server_id).ok()? {
            Some(_) => self
                .release_list(&lib.server_id, &lib.item_id)
                .await
                .ok()
                .flatten(),
            None => None,
        };
        let now = UtcTime::from_unix(self.now()).unwrap_or_else(UtcTime::now_system);
        update_notice(
            lib.current.seq,
            list.as_ref(),
            lib.channel(),
            &self.cfg.host,
            now,
            self.policy.updates.hide_outdated_start,
        )
    }

    /// Library entry for the UI (on the heap: large state).
    pub(crate) async fn library_view(&self, lib: &LibraryRecord) -> Result<LibraryView> {
        Box::pin(self.library_view_inner(lib)).await
    }

    async fn library_view_inner(&self, lib: &LibraryRecord) -> Result<LibraryView> {
        let rec = self.load_server(&lib.server_id)?;
        let l = Localizer::new(&self.languages());
        let notice = self.update_notice_for(lib).await;
        let running = self.processes.is_running(&lib.server_id, &lib.item_id);
        let state = if running {
            LifecycleState::Running
        } else if lib.damaged {
            LifecycleState::Damaged
        } else if notice.is_some() {
            LifecycleState::UpdateRequired
        } else if lib.update.as_ref().is_some_and(|u| u.staged.is_some()) {
            LifecycleState::UpdateReady
        } else if lib.update.is_some() {
            LifecycleState::UpdateAvailable
        } else {
            LifecycleState::Installed
        };
        let update = match (&lib.update, &rec) {
            (Some(u), Some(_)) => self
                .release_list(&lib.server_id, &lib.item_id)
                .await
                .ok()
                .flatten()
                .and_then(|list| list.by_seq(u.seq).map(|r| release_info(&list, r, &l))),
            _ => None,
        };
        let has_saves = lib
            .current
            .manifest()
            .ok()
            .and_then(|m| m.save_paths)
            .is_some_and(|s| !s.is_empty());
        Ok(LibraryView {
            server_id: lib.server_id.to_string(),
            server_name: rec
                .as_ref()
                .map(|r| l.text(&r.manifest.server.name))
                .unwrap_or_else(|| "Removed server".into()),
            item_id: lib.item_id.clone(),
            name: lib.name.clone(),
            icon: rec
                .as_ref()
                .map(|r| self.cached_icon(r, &lib.item_id))
                .unwrap_or_default(),
            version: lib.current.version.clone(),
            seq: lib.current.seq,
            channel: lib.current.channel.clone(),
            follow_channel: lib.channel().to_owned(),
            kind: rec
                .as_ref()
                .and_then(|r| self.cached_entry(r, &lib.item_id))
                .map(|e| e.kind.to_string())
                .unwrap_or_default(),
            game: rec
                .as_ref()
                .and_then(|r| self.cached_entry(r, &lib.item_id))
                .is_some_and(|e| e.is_game()),
            size: plan_size(&lib.current),
            last_launched: lib.last_launched,
            state,
            reason: lib
                .damaged
                .then(|| "Damaged. Repair it to use it again.".to_owned()),
            update_required: notice,
            access: self.access_view(lib, rec.as_ref()),
            owner_account: lib.owner_account.clone(),
            update,
            can_rollback: lib.previous.is_some(),
            auto_update: lib.auto_update,
            install_dir: lib.install_dir.display().to_string(),
            launchable: lib
                .current
                .manifest()
                .ok()
                .and_then(|m| m.launch)
                .is_some_and(|v| !v.is_empty()),
            launches: launch_views(&lib.current, &l),
            has_components: lib
                .current
                .manifest()
                .ok()
                .and_then(|m| m.components)
                .is_some_and(|c| c.iter().any(|c| !c.is_hidden())),
            addon_of: lib.extends.clone(),
            addon_unlisted: lib.addon_unlisted,
            accent: rec.as_ref().map(|r| self.accent_for(r)),
            unavailable: lib.unavailable,
            has_saves,
            last_transfer: lib.last_transfer,
        })
    }

    /// Automatic updates per item on/off (the policy can enforce).
    pub fn set_auto_update(&self, id: &ServerId, item: &str, on: bool) -> Result<()> {
        let mut lib = self.lib(id, item)?;
        lib.auto_update = self.policy.updates.force_auto_updates.unwrap_or(on);
        self.db.put_library(id, item, &lib)
    }
}

/// Size of the installed files (selected components only).
pub(crate) fn plan_size(r: &InstalledRelease) -> u64 {
    match crate::install::plan_of(r) {
        Ok(p) => p.files.iter().map(|f| f.size).sum(),
        Err(_) => r.manifest().map(|m| m.size).unwrap_or(0),
    }
}

/// Launch entries of an installed version with availability (components).
pub(crate) fn launch_views(r: &InstalledRelease, l: &Localizer) -> Vec<crate::dto::LaunchView> {
    let Ok(m) = r.manifest() else {
        return Vec::new();
    };
    m.launch
        .iter()
        .flatten()
        .map(|e| crate::dto::LaunchView {
            id: e.id.clone(),
            label: l.opt(e.label.as_ref()),
            available: fsip_protocol::components::launch_available(e, &r.components),
            components: e.components.clone().unwrap_or_default(),
        })
        .collect()
}

/// Random delay in seconds up to `max` (jitter of auto-updates, spec §9).
fn jitter_secs(max: u64) -> i64 {
    let mut b = [0u8; 8];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    i64::try_from(u64::from_le_bytes(b) % max.max(1)).unwrap_or(0)
}
