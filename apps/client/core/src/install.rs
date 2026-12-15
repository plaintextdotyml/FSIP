//! Install, update, switch-over, rollback, repair, uninstall (spec §7, client guide §3).

use std::path::{Path, PathBuf};

use fsip_delivery::parts::{InstallPlan, verify_part};
use fsip_delivery::repair::{FileCheck, check_file, verify_install};
use fsip_delivery::{
    ChunkSource, ContentKeyring, Fetcher, LocalChunks, SafeRelPath, Staging, assemble_release,
    repair_file,
};
use fsip_install::installer::SignedRelease;
use fsip_install::{Installer, StepContext, plan_steps};
use fsip_protocol::limits::MAX_MANIFEST_BYTES;
use fsip_protocol::snapshot::names;
use fsip_protocol::{Item, ItemId, ManifestPart, ReleaseManifest, SaveBase, ServerId};
use fsip_trust::ReleaseBinding;
use serde::{Deserialize, Serialize};

use crate::core::{ClientCore, b64};
use crate::downloads::queue::Executed;
use crate::downloads::{JobClass, JobKind, JobOptions};
use crate::dto::{LibraryView, TransferStats};
use crate::error::{ClientError, Result};
use crate::library::{InstalledRelease, LibraryRecord, PendingUpdate, select_release};
use crate::net::Transport;
use crate::sync::ServerCtx;
use crate::text::Localizer;

/// Folder for saves (`save_paths.base`, spec §7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveDirs {
    /// `user_data`.
    pub user_data: PathBuf,
    /// `user_config`.
    pub user_config: PathBuf,
    /// `user_documents`.
    pub user_documents: PathBuf,
}

impl SaveDirs {
    /// From the user's environment.
    pub fn from_env() -> Option<Self> {
        let d = fsip_install::dirs::UserDirs::from_env()?;
        Some(if cfg!(target_os = "macos") {
            let support = d.home.join("Library/Application Support");
            Self {
                user_data: support.clone(),
                user_config: d.home.join("Library/Preferences"),
                user_documents: d.home.join("Documents"),
            }
        } else {
            Self {
                user_data: d.data_home.clone(),
                user_config: d.config_home.clone(),
                user_documents: d.home.join("Documents"),
            }
        })
    }

    /// Folder for a base.
    pub fn base(&self, b: &SaveBase) -> Option<&Path> {
        match b {
            SaveBase::UserData => Some(&self.user_data),
            SaveBase::UserConfig => Some(&self.user_config),
            SaveBase::UserDocuments => Some(&self.user_documents),
            _ => None,
        }
    }
}

/// What happens to saves on uninstall (client guide §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveChoice {
    /// Leave them.
    Keep,
    /// Copy to the client's backup folder, then delete.
    Backup,
    /// Delete.
    Delete,
}

/// Install options.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallOptions {
    /// Channel (missing = `default_channel`).
    pub channel: Option<String>,
    /// Target folder (missing = policy/default).
    pub location: Option<PathBuf>,
    /// License key (selling without a backend, spec §8).
    pub license_key: Option<String>,
    /// The UI showed the driver warning and the user agreed
    /// (step `kernel_driver`, spec §7: "the client always shows a warning").
    #[serde(default)]
    pub confirm_kernel_driver: bool,
    /// Selected components (spec §7 "Components"); `None` = the manifest's preselection.
    #[serde(default)]
    pub components: Option<Vec<String>>,
}

/// A verified, downloaded release (not switched over yet).
struct Prepared {
    release: InstalledRelease,
    manifest: ReleaseManifest,
    /// Only the selected components.
    plan: InstallPlan,
    /// All paths of the release (all components), for the add-on rules.
    full_paths: Vec<String>,
    /// Verified parts.
    parts: Vec<ManifestPart>,
    item: Option<Item>,
    name: String,
    access: String,
}

impl Prepared {
    /// Base, if the release belongs to an add-on.
    fn base(&self) -> Option<&ItemId> {
        self.item
            .as_ref()
            .and_then(|i| i.relations.as_ref())
            .and_then(|r| r.extends.as_ref())
            .and_then(|e| e.first())
    }
}

fn rm_rf(p: &Path) -> Result<()> {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => {
            std::fs::remove_dir_all(p).map_err(|e| ClientError::io(p.display(), e))
        }
        Ok(_) => std::fs::remove_file(p).map_err(|e| ClientError::io(p.display(), e)),
        Err(_) => Ok(()),
    }
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).map_err(|e| ClientError::io(to.display(), e))?;
    for e in std::fs::read_dir(from).map_err(|e| ClientError::io(from.display(), e))? {
        let e = e.map_err(|e| ClientError::io(from.display(), e))?;
        let ty = e
            .file_type()
            .map_err(|e| ClientError::io(from.display(), e))?;
        let dest = to.join(e.file_name());
        if ty.is_dir() {
            copy_dir(&e.path(), &dest)?;
        } else if ty.is_file() {
            std::fs::copy(e.path(), &dest).map_err(|e| ClientError::io(dest.display(), e))?;
        }
    }
    Ok(())
}

/// Verified parts of a stored release.
fn parts_of(r: &InstalledRelease, manifest: &ReleaseManifest) -> Result<Vec<ManifestPart>> {
    Ok(r.part_bytes()?
        .iter()
        .zip(&manifest.parts)
        .map(|(b, p)| verify_part(b, p))
        .collect::<std::result::Result<_, _>>()?)
}

/// Verified install plan of a stored release with all components.
fn full_plan_of(r: &InstalledRelease) -> Result<InstallPlan> {
    let manifest = r.manifest()?;
    Ok(InstallPlan::from_parts(
        &manifest,
        &parts_of(r, &manifest)?,
    )?)
}

/// Verified install plan of the installed files (selected components only).
pub(crate) fn plan_of(r: &InstalledRelease) -> Result<InstallPlan> {
    Ok(full_plan_of(r)?.select(Some(&r.components)))
}

/// Path of an add-on relative to its base's install folder.
fn addon_rel(base: &LibraryRecord, addon: &LibraryRecord) -> Option<String> {
    addon
        .install_dir
        .strip_prefix(&base.install_dir)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .filter(|p| !p.is_empty())
}

/// Moves the folders of installed add-ons (including staging and previous version)
/// from one root folder to another – when the base switches over or rolls back,
/// so add-ons never disappear with the base.
fn move_addons(from: &Path, to: &Path, rels: &[String]) -> Result<()> {
    for rel in rels {
        for suffix in fsip_protocol::relations::DIR_SIBLINGS {
            let rp = SafeRelPath::parse_dir(&format!("{rel}{suffix}"))?;
            let (a, b) = (rp.join_to(from), rp.join_to(to));
            if std::fs::symlink_metadata(&a).is_ok() && std::fs::symlink_metadata(&b).is_err() {
                if let Some(parent) = b.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| ClientError::io(parent.display(), e))?;
                }
                std::fs::rename(&a, &b).map_err(|e| ClientError::io(a.display(), e))?;
            }
        }
    }
    Ok(())
}

/// Existing chunks of an installation: current and previous version.
fn local_chunks(lib: &LibraryRecord) -> LocalChunks {
    let mut local = LocalChunks::new();
    if let Ok(plan) = plan_of(&lib.current) {
        local.add_plan(&lib.install_dir, &plan);
    }
    if let Some(prev) = &lib.previous {
        if let Ok(plan) = plan_of(prev) {
            local.add_plan(Staging::new(&lib.install_dir).previous_dir(), &plan);
        }
    }
    local
}

impl<T: Transport> ClientCore<T> {
    fn step_context(
        &self,
        id: &ServerId,
        item: &str,
        name: &str,
        dir: &Path,
        components: &fsip_protocol::components::Selection,
    ) -> StepContext {
        StepContext {
            server_id: *id,
            item: ItemId::new(item),
            app_name: name.to_owned(),
            install_dir: dir.to_owned(),
            languages: self.languages(),
            pathext: std::env::var("PATHEXT").ok().filter(|_| cfg!(windows)),
            components: Some(components.clone()),
        }
    }

    /// Installed add-ons of a base.
    pub(crate) fn installed_addons(
        &self,
        id: &ServerId,
        base: &LibraryRecord,
    ) -> Vec<LibraryRecord> {
        self.db
            .library::<LibraryRecord>()
            .unwrap_or_default()
            .into_iter()
            .filter(|l| &l.server_id == id && l.item_id != base.item_id)
            .filter(|l| {
                l.extends.as_deref() == Some(base.item_id.as_str())
                    || (l.extends.is_none() && l.install_dir.starts_with(&base.install_dir))
            })
            .collect()
    }

    fn addon_rels(&self, id: &ServerId, base: &LibraryRecord) -> Vec<String> {
        self.installed_addons(id, base)
            .iter()
            .filter_map(|a| addon_rel(base, a))
            .collect()
    }

    pub(crate) fn default_dir(&self, id: &ServerId, item: &str) -> PathBuf {
        let root = self
            .policy
            .install
            .default_install_root
            .as_ref()
            .map(PathBuf::from)
            .unwrap_or_else(|| self.cfg.install_root.clone());
        let hex = id.0.to_hex();
        root.join(hex.get(..8).unwrap_or(&hex))
            .join(fsip_install::naming::slug(item))
    }

    /// Loads head and parts, verifies everything and plans the steps – still without chunks.
    async fn prepare<F: Fetcher>(
        &self,
        ctx: &mut ServerCtx<F>,
        item: &str,
        channel: Option<&str>,
        min_seq: Option<u64>,
        wanted: Option<&fsip_protocol::components::Selection>,
    ) -> Result<Prepared> {
        if let Some(e) = self.transport_block(&ctx.rec) {
            return Err(e);
        }
        if let Some(a) = ctx.rec.download_block() {
            return Err(ClientError::Blocked(a));
        }
        let (Some(ts), Some(snap)) = (ctx.rec.timestamp.clone(), ctx.rec.snapshot.clone()) else {
            return Err(ClientError::State("server not synced yet".into()));
        };
        // Expired timestamp/snapshot: no new downloads (spec §4).
        ctx.v.downloads_allowed(&ts, &snap)?;
        let l = Localizer::new(&self.languages());
        let item_page: Option<Item> = ctx.target(self, &names::item(item)).await?;
        let access_now = item_page
            .as_ref()
            .map(|p| p.entry.access.to_string())
            .unwrap_or_else(|| "free".into());
        if let Some(reason) = self.download_grant_missing(&ctx.rec, &ItemId::new(item), &access_now)
        {
            return Err(ClientError::Blocked(reason));
        }
        if let Some(page) = &item_page {
            let d = crate::country::decide(page, &crate::country::profile_for(&self.country()), &l);
            if d.refused {
                return Err(ClientError::Blocked("not approved in this country".into()));
            }
            let installed = self
                .db
                .library_entry::<crate::library::LibraryRecord>(&ctx.rec.server_id, item)?
                .is_some();
            if !installed
                && crate::legal::entry_verdict(
                    &page.entry,
                    ctx.rec.manifest.markets.as_ref(),
                    ctx.rec.manifest.legal.as_ref(),
                    &self.country(),
                ) == fsip_protocol::markets::MarketVerdict::NotAvailable
            {
                return Err(ClientError::Blocked("not available in your country".into()));
            }
            if !page.entry.kind.is_known() {
                return Err(ClientError::Unsupported(format!(
                    "content kind {}",
                    page.entry.kind
                )));
            }
        }
        let list: fsip_protocol::ReleaseList = ctx
            .target(self, &names::releases(item))
            .await?
            .ok_or_else(|| ClientError::NotFound(format!("no releases for {item}")))?;
        list.validate_structure()?;
        if list.item.as_str() != item {
            return Err(ClientError::Trust(fsip_trust::TrustError::Binding(
                "release list".into(),
            )));
        }
        let channel = channel
            .map(str::to_owned)
            .or_else(|| list.default_channel.clone())
            .unwrap_or_else(|| "stable".into());
        let seed = self.rollout_seed(&ctx.rec);
        let (release, target) =
            select_release(&list, &channel, &seed, &self.cfg.host).ok_or_else(|| {
                ClientError::Unsupported(format!(
                    "no release for {} in channel {channel}",
                    self.cfg.host.label()
                ))
            })?;
        if min_seq.is_some_and(|m| release.seq <= m) {
            return Err(ClientError::State("no newer release".into()));
        }
        let head = Box::pin(self.fetch_object(
            ctx,
            fsip_delivery::fetch::dirs::MANIFESTS,
            &target.manifest,
            MAX_MANIFEST_BYTES,
        ))
        .await?;
        let binding = ReleaseBinding {
            item: list.item.clone(),
            seq: release.seq,
            os: target.os.clone(),
            arch: target.arch.clone(),
            manifest_hash: target.manifest,
        };
        let vm = ctx.v.verify_release_manifest(&head, &binding, &channel)?;
        let mut part_bytes = Vec::new();
        let mut parts: Vec<ManifestPart> = Vec::new();
        for p in &vm.manifest.parts {
            let bytes = Box::pin(self.fetch_object(
                ctx,
                fsip_delivery::fetch::dirs::MANIFESTS,
                &p.hash,
                MAX_MANIFEST_BYTES,
            ))
            .await?;
            parts.push(verify_part(&bytes, p)?);
            part_bytes.push(b64(&bytes));
        }
        fsip_protocol::components::validate_components(&vm.manifest)?;
        fsip_protocol::components::validate_component_files(&vm.manifest, &parts)?;
        let full = InstallPlan::from_parts(&vm.manifest, &parts)?;
        let full_paths: Vec<String> = full.paths().map(ToString::to_string).collect();
        let langs = self.languages();
        let lang_refs: Vec<&str> = langs.iter().map(String::as_str).collect();
        let selection = match wanted {
            Some(w) => fsip_protocol::components::resolve_selection(&vm.manifest, w),
            None => fsip_protocol::components::default_selection(&vm.manifest, &lang_refs),
        };
        let plan = full.select(Some(&selection));
        let name = item_page
            .as_ref()
            .map(|p| l.text(&p.entry.name))
            .unwrap_or_else(|| item.to_owned());
        let access = item_page
            .as_ref()
            .map(|p| p.entry.access.to_string())
            .unwrap_or_else(|| "free".into());
        Ok(Prepared {
            release: InstalledRelease {
                seq: release.seq,
                version: release.version.clone(),
                channel,
                manifest_hash: target.manifest,
                manifest_file: b64(&head),
                parts: part_bytes,
                publisher: vm.publisher,
                update_policy: release.update_policy.clone(),
                components: selection,
            },
            manifest: vm.manifest,
            plan,
            full_paths,
            parts,
            item: item_page,
            name,
            access,
        })
    }

    fn check_steps(
        &self,
        id: &ServerId,
        item: &str,
        p: &Prepared,
        dir: &Path,
        confirm_kernel_driver: bool,
    ) -> Result<fsip_install::StepPlan> {
        let sctx = self.step_context(id, item, &p.name, dir, &p.release.components);
        let steps = plan_steps(&p.manifest, &sctx, &self.policy)?;
        Installer::new(self.os.platform.as_ref(), self.os.admin.as_ref()).check(&steps)?;
        if steps.has_kernel_driver() && !confirm_kernel_driver {
            return Err(ClientError::Confirm(
                crate::error::Confirmation::KernelDriver,
            ));
        }
        Ok(steps)
    }

    fn install_dir_for(
        &self,
        id: &ServerId,
        item: &str,
        p: &Prepared,
        location: Option<&Path>,
    ) -> Result<PathBuf> {
        if let Some(base) = p
            .item
            .as_ref()
            .and_then(|i| i.relations.as_ref())
            .and_then(|r| r.extends.as_ref())
            .and_then(|e| e.first())
        {
            // Extension: into the base app's folder (spec §7).
            let base_lib = self.lib(id, base.as_str())?;
            let rel = p
                .manifest
                .target_dir
                .as_deref()
                .or(p.item.as_ref().and_then(|i| i.target_dir.as_deref()))
                .unwrap_or(item);
            return Ok(SafeRelPath::parse_dir(rel)?.join_to(&base_lib.install_dir));
        }
        Ok(location
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.default_dir(id, item)))
    }

    /// Bytes still missing for a plan (not staged, not reusable).
    fn missing_bytes(p: &Prepared, dir: &Path) -> u64 {
        let staging = Staging::new(dir);
        p.plan
            .files
            .iter()
            .filter(|f| !staging.staged_path(&f.path).is_file())
            .map(|f| f.size)
            .sum()
    }

    /// Checks free space before a job starts (server guide §2: mandatory).
    fn ensure_space(&self, dir: &Path, needed: u64) -> Result<()> {
        match self.downloads.space_override() {
            Some(free) => {
                let want = needed.saturating_add(crate::space::RESERVE_BYTES);
                if free < want {
                    return Err(ClientError::InsufficientSpace {
                        needed: want,
                        available: free,
                    });
                }
                Ok(())
            }
            None => crate::space::ensure(dir, needed),
        }
    }

    /// Bandwidth limit in bytes/s (own limit while a program is running).
    fn rate_limit(&self) -> Option<u64> {
        let s = self.settings_eff();
        let kbps = if self.processes.any_running() {
            s.max_kbps_while_running.or(s.max_kbps)
        } else {
            s.max_kbps
        };
        kbps.map(|k| u64::from(k) * 1024)
    }

    /// Loads all chunks into the staging folder – controllable chunk by chunk via
    /// `control` (pause, cancel, preemption). Unchanged files are reused from
    /// the installed version, existing chunks are reused via
    /// `plain_hash`; after a cancellation or restart it resumes.
    #[allow(clippy::too_many_arguments)]
    async fn download<F: Fetcher>(
        &self,
        ctx: &ServerCtx<F>,
        item: &str,
        p: &Prepared,
        dir: &Path,
        keys: &ContentKeyring,
        local: &LocalChunks,
        control: &crate::downloads::transfer::Control,
    ) -> Result<TransferStats> {
        use std::sync::atomic::Ordering;
        let staging = Staging::new(dir);
        self.ensure_space(dir, Self::missing_bytes(p, dir))?;
        staging
            .prepare()
            .map_err(|e| ClientError::io("Staging", e))?;
        let total: u64 = p.plan.files.iter().map(|f| f.size).sum();
        control.total.store(total, Ordering::Relaxed);
        control.start(0);
        let item_id = ItemId::new(item);
        let rate = || self.rate_limit();
        let now = || self.now();
        let t = crate::downloads::transfer::Transfer {
            fetcher: &ctx.fetcher,
            loc: &ctx.loc,
            keys,
            item: &item_id,
            local,
            control,
            shared: &self.downloads.shared,
            max_parallel: usize::from(fsip_protocol::Delivery::parallel(
                ctx.rec.manifest.delivery.as_ref(),
            )),
            rate: &rate,
            grant: None,
            now: &now,
            fetched_chunks: Default::default(),
            fetched_bytes: Default::default(),
            reused_chunks: Default::default(),
        };
        let mut reused_files = 0;
        let mut reused_bytes = 0;
        for f in &p.plan.files {
            let staged = staging.staged_path(&f.path);
            let installed = f.path.join_to(dir);
            if !staged.exists()
                && installed.is_file()
                && check_file(&installed, f.size, &f.chunks)? == FileCheck::Ok
            {
                staging
                    .reuse_from_install(&f.path)
                    .map_err(|e| ClientError::io("reuse", e))?;
                crate::process::set_mode(&staged, f.exec);
                reused_files += 1;
                reused_bytes += f.size;
                control.done.fetch_add(f.size, Ordering::Relaxed);
                control.reused.fetch_add(f.size, Ordering::Relaxed);
            } else {
                t.file(&staged, f).await?;
            }
        }
        if !p.plan.symlinks.is_empty() {
            let src = ChunkSource::new(&ctx.fetcher, &ctx.loc, keys, &item_id).with_local(local);
            assemble_release(&src, &staging, &p.plan).await?;
        }
        Ok(TransferStats {
            reused_files,
            reused_chunks: t.reused_chunks.load(Ordering::Relaxed),
            reused_bytes: reused_bytes
                + control
                    .reused
                    .load(Ordering::Relaxed)
                    .saturating_sub(reused_bytes),
            fetched_chunks: t.fetched_chunks.load(Ordering::Relaxed),
            fetched_bytes: t.fetched_bytes.load(Ordering::Relaxed),
        })
    }

    fn signed(
        &self,
        ctx_rec: &crate::servers::ServerRecord,
        r: &InstalledRelease,
    ) -> Result<SignedRelease> {
        Ok(SignedRelease {
            server_id: ctx_rec.server_id,
            root_chain: ctx_rec
                .root_files
                .iter()
                .map(|f| crate::core::unb64(f))
                .collect::<Result<_>>()?,
            manifest: crate::core::unb64(&r.manifest_file)?,
            parts: r.part_bytes()?,
        })
    }

    /// Switches over: undo old steps, swap folders, run new steps.
    /// If the new steps fail, the old state is restored.
    fn switch(
        &self,
        rec: &crate::servers::ServerRecord,
        lib_old: Option<&LibraryRecord>,
        item: &str,
        name: &str,
        dir: &Path,
        new: &InstalledRelease,
    ) -> Result<()> {
        let installer = Installer::new(self.os.platform.as_ref(), self.os.admin.as_ref());
        let journal = self.journal_path(&rec.server_id, item);
        let staging = Staging::new(dir);
        if lib_old.is_some() {
            installer.uninstall(&journal)?;
        }
        // Add-ons live in the base's folder: take them along into the new version before
        // switching (they do not belong to the base and never come from its staging).
        let addons = lib_old
            .map(|old| self.addon_rels(&rec.server_id, old))
            .unwrap_or_default();
        move_addons(dir, staging.staging_dir(), &addons)?;
        if let Err(e) = staging.commit() {
            let _ = move_addons(staging.staging_dir(), dir, &addons);
            if let Some(old) = lib_old {
                let _ = self.reapply_steps(rec, old, &old.current);
            }
            return Err(ClientError::io("switch-over", e));
        }
        let manifest = new.manifest()?;
        let sctx = self.step_context(&rec.server_id, item, name, dir, &new.components);
        let steps = plan_steps(&manifest, &sctx, &self.policy)?;
        let signed = self.signed(rec, new)?;
        if let Err(e) = installer.install(&steps, &sctx, new.seq, Some(&signed), &journal) {
            if let Some(old) = lib_old {
                let _ = move_addons(dir, staging.previous_dir(), &addons);
                let _ = staging.rollback();
                let _ = self.reapply_steps(rec, old, &old.current);
            } else {
                let _ = rm_rf(dir);
            }
            return Err(e.into());
        }
        Ok(())
    }

    fn reapply_steps(
        &self,
        rec: &crate::servers::ServerRecord,
        lib: &LibraryRecord,
        r: &InstalledRelease,
    ) -> Result<()> {
        let installer = Installer::new(self.os.platform.as_ref(), self.os.admin.as_ref());
        let journal = self.journal_path(&rec.server_id, &lib.item_id);
        installer.uninstall(&journal)?;
        let sctx = self.step_context(
            &rec.server_id,
            &lib.item_id,
            &lib.name,
            &lib.install_dir,
            &r.components,
        );
        let steps = plan_steps(&r.manifest()?, &sctx, &self.policy)?;
        installer.install(&steps, &sctx, r.seq, Some(&self.signed(rec, r)?), &journal)?;
        Ok(())
    }

    /// Enqueues an install as a user job (UI); the download manager's
    /// workers run it.
    pub fn enqueue_install(
        &self,
        id: &ServerId,
        item: &str,
        name: &str,
        opts: &InstallOptions,
    ) -> Result<crate::downloads::JobRecord> {
        if self.db.library_entry::<LibraryRecord>(id, item)?.is_some() {
            return Err(ClientError::State(format!("{item} is already installed")));
        }
        if let Some(lic) = &opts.license_key {
            // License key only in the key store, never in the jobs table.
            let _ = self
                .os
                .secrets
                .set(&fsip_auth::store::keys::license(&id.to_string(), item), lic);
        }
        self.enqueue(
            id,
            item,
            name,
            JobKind::Install,
            JobClass::User,
            JobOptions {
                channel: opts.channel.clone(),
                location: opts.location.clone(),
                confirm_kernel_driver: opts.confirm_kernel_driver,
                launch_after: false,
                components: opts.components.clone(),
            },
            (None, None),
            None,
        )
    }

    /// Installs an item immediately (client guide §3 "Not installed" → "Installed"):
    /// a user job run without a worker.
    pub async fn install(
        &self,
        id: &ServerId,
        item: &str,
        opts: &InstallOptions,
    ) -> Result<LibraryView> {
        if let Some(lic) = &opts.license_key {
            self.check_license(id, item, lic).await?;
        }
        let job = self.enqueue_install(id, item, item, opts)?;
        match self.run_now(job).await? {
            Executed::Done(v) | Executed::Ready(v) => Ok(*v),
        }
    }

    /// Checks a license key against the manifest before enqueueing (immediate
    /// feedback instead of a failed job).
    async fn check_license(&self, id: &ServerId, item: &str, lic: &str) -> Result<()> {
        let _guard = self.op_lock.lock().await;
        let mut ctx = self.ctx(id)?;
        let p = self.prepare(&mut ctx, item, None, None, None).await?;
        self.finish(&mut ctx)?;
        if let Some(w) = p.manifest.license_wrapped_keys.as_ref() {
            fsip_delivery::license::unwrap_license_keys_any(
                w,
                lic,
                &ctx.rec.server_id,
                &p.manifest.item,
            )?;
        }
        Ok(())
    }

    /// Execution of an install job (download manager).
    pub(crate) async fn execute_install(
        &self,
        job: &crate::downloads::JobRecord,
        control: &crate::downloads::transfer::Control,
    ) -> Result<Executed> {
        let (id, item) = (&job.server_id, job.item_id.as_str());
        let opts = InstallOptions {
            channel: job.opts.channel.clone(),
            location: job.opts.location.clone(),
            license_key: None,
            confirm_kernel_driver: job.opts.confirm_kernel_driver,
            components: job.opts.components.clone(),
        };
        let mut res = self.install_inner(id, item, &opts, control).await;
        if matches!(&res, Err(e) if crate::sync::is_not_found(e)) {
            // Spec §6: file missing → reload timestamp/snapshot, retry once.
            {
                let _guard = self.op_lock.lock().await;
                self.resync_locked(id).await?;
            }
            res = self.install_inner(id, item, &opts, control).await;
        }
        res.map(|v| Executed::Done(Box::new(v)))
    }

    async fn install_inner(
        &self,
        id: &ServerId,
        item: &str,
        opts: &InstallOptions,
        control: &crate::downloads::transfer::Control,
    ) -> Result<LibraryView> {
        if self.db.library_entry::<LibraryRecord>(id, item)?.is_some() {
            return Err(ClientError::State(format!("{item} is already installed")));
        }
        // Verify and plan under the lock (changes the server record), download without it.
        let addon_unlisted;
        let (ctx, p, dir, keys) = {
            let _guard = self.op_lock.lock().await;
            let mut ctx = self.ctx(id)?;
            let wanted: Option<fsip_protocol::components::Selection> = opts
                .components
                .as_ref()
                .map(|v| v.iter().cloned().collect());
            let p = self
                .prepare(
                    &mut ctx,
                    item,
                    opts.channel.as_deref(),
                    None,
                    wanted.as_ref(),
                )
                .await?;
            addon_unlisted = self.check_addon(&mut ctx, id, item, &p).await?;
            let dir = self.install_dir_for(id, item, &p, opts.location.as_deref())?;
            if dir.exists() {
                return Err(ClientError::State(format!(
                    "{} already exists",
                    dir.display()
                )));
            }
            self.check_steps(id, item, &p, &dir, opts.confirm_kernel_driver)?;
            // Keys of all `key_id`s before the first chunk (server guide §2).
            let keys = self
                .content_keys(&mut ctx, item, &p.manifest, &p.access, None)
                .await?;
            self.finish(&mut ctx)?;
            (ctx, p, dir, keys)
        };
        self.update_job_meta(id, item, &p.name, None, Some(p.release.version.clone()));
        let transfer =
            Box::pin(self.download(&ctx, item, &p, &dir, &keys, &LocalChunks::new(), control))
                .await?;
        let _guard = self.op_lock.lock().await;
        if let Err(e) = self.switch(&ctx.rec, None, item, &p.name, &dir, &p.release) {
            let _ = Staging::new(&dir).discard();
            return Err(e);
        }
        let extends = p.base().map(ToString::to_string);
        let lib = LibraryRecord {
            server_id: *id,
            item_id: item.to_owned(),
            name: p.name.clone(),
            access: p.access.clone(),
            install_dir: dir,
            current: p.release,
            previous: None,
            update: None,
            auto_update: self.policy.updates.force_auto_updates.unwrap_or(true),
            first_start_confirmed: false,
            follow_channel: None,
            channel_reinstall: false,
            last_launched: None,
            started_ok_since_switch: true,
            unavailable: false,
            damaged: false,
            installed_at: self.now(),
            last_transfer: Some(transfer),
            owner_account: (p.access != "free")
                .then(|| Self::account_scope(&ctx.rec).map(|s| s.as_str().to_owned()))
                .flatten(),
            ended: None,
            extends,
            addon_unlisted,
        };
        self.db.put_library(id, item, &lib)?;
        self.library_view(&lib).await
    }

    /// Rules for add-ons before the first chunk (spec §7 `extends`): base installed,
    /// consent of the base (`addons`) or the same delegation (transition K15: otherwise
    /// only a warning), no path of the base (all components) and none of another add-on
    /// in the add-on's folder. Returns `true` if it only warns.
    async fn check_addon<F: Fetcher>(
        &self,
        ctx: &mut ServerCtx<F>,
        id: &ServerId,
        item: &str,
        p: &Prepared,
    ) -> Result<bool> {
        let Some(base) = p.base() else {
            return Ok(false);
        };
        let base_lib = self
            .lib(id, base.as_str())
            .map_err(|_| fsip_install::InstallError::BaseMissing(base.to_string()))?;
        let rel = p
            .manifest
            .target_dir
            .as_deref()
            .or(p.item.as_ref().and_then(|i| i.target_dir.as_deref()))
            .unwrap_or(item)
            .to_owned();
        let base_paths: Vec<String> = full_plan_of(&base_lib.current)?
            .paths()
            .map(ToString::to_string)
            .collect();
        let others = self.addon_rels(id, &base_lib);
        let base_page: Option<Item> = ctx.target(self, &names::item(base.as_str())).await?;
        let listed = base_page
            .as_ref()
            .and_then(|b| b.relations.as_ref())
            .and_then(|r| r.addons.as_ref())
            .is_some_and(|a| a.iter().any(|x| x.as_str() == item));
        let same_delegation =
            p.release.publisher.is_some() && p.release.publisher == base_lib.current.publisher;
        let consent = if listed {
            fsip_install::addons::Consent::Listed
        } else if same_delegation {
            fsip_install::addons::Consent::SameDelegation
        } else {
            fsip_install::addons::Consent::Unlisted
        };
        Ok(fsip_install::addons::check_addon(
            base_paths.iter().map(String::as_str),
            &rel,
            others.iter().map(String::as_str),
            consent,
        )?)
    }

    /// Fill in name and versions of an open job (after planning).
    fn update_job_meta(
        &self,
        id: &ServerId,
        item: &str,
        name: &str,
        from: Option<String>,
        to: Option<String>,
    ) {
        for mut j in self.jobs() {
            if &j.server_id == id && j.item_id == item && !j.state.is_final() {
                j.name = name.to_owned();
                if from.is_some() {
                    j.version_from = from.clone();
                }
                if to.is_some() {
                    j.version_to = to.clone();
                }
                let _ = self.save_job(&j);
            }
        }
    }

    /// Sync while already holding the lock (retry after 404, spec §6).
    async fn resync_locked(&self, id: &ServerId) -> Result<()> {
        let mut ctx = self.ctx(id)?;
        self.sync_inner(&mut ctx).await?;
        self.finish(&mut ctx)
    }

    /// Enqueues an update (class by trigger) and returns the job.
    pub fn enqueue_update(
        &self,
        id: &ServerId,
        item: &str,
        class: JobClass,
        launch_after: bool,
        not_before: Option<i64>,
    ) -> Result<crate::downloads::JobRecord> {
        let lib = self.lib(id, item)?;
        if lib.ended.is_some() {
            return Err(ClientError::AccessEnded);
        }
        self.enqueue(
            id,
            item,
            &lib.name,
            JobKind::Update,
            class,
            JobOptions {
                launch_after,
                ..JobOptions::default()
            },
            (
                Some(lib.current.version.clone()),
                lib.update.as_ref().map(|u| u.version.clone()),
            ),
            not_before,
        )
    }

    /// Downloads an update into the staging folder immediately (user job; also while the
    /// app is running, client guide §3 step 2).
    pub async fn download_update(&self, id: &ServerId, item: &str) -> Result<LibraryView> {
        let job = self.enqueue_update(id, item, JobClass::User, false, None)?;
        match self.run_now(job).await? {
            Executed::Done(v) | Executed::Ready(v) => Ok(*v),
        }
    }

    /// Execution of an update job: download, then switch over if the app is not
    /// running (otherwise `Ready`). If a file is missing (404), sync once more.
    pub(crate) async fn execute_update(
        &self,
        job: &crate::downloads::JobRecord,
        control: &crate::downloads::transfer::Control,
    ) -> Result<Executed> {
        let (id, item) = (&job.server_id, job.item_id.as_str());
        let v = match self.download_update_inner(id, item, control).await {
            Err(e) if crate::sync::is_not_found(&e) => {
                {
                    let _guard = self.op_lock.lock().await;
                    self.resync_locked(id).await?;
                }
                self.download_update_inner(id, item, control).await?
            }
            other => other?,
        };
        if job.kind == JobKind::Preload {
            return Ok(Executed::Ready(Box::new(v)));
        }
        match Box::pin(self.apply_update(id, item)).await {
            Ok(v) => {
                if job.opts.launch_after {
                    let _ = Box::pin(self.launch(id, item, None, true, false)).await;
                }
                Ok(Executed::Done(Box::new(v)))
            }
            Err(ClientError::State(_)) => Ok(Executed::Ready(Box::new(v))),
            Err(e) => Err(e),
        }
    }

    async fn download_update_inner(
        &self,
        id: &ServerId,
        item: &str,
        control: &crate::downloads::transfer::Control,
    ) -> Result<LibraryView> {
        let lib0 = self.lib(id, item)?;
        if lib0.update.as_ref().is_some_and(|u| u.staged.is_some()) {
            return self.library_view(&lib0).await;
        }
        let (ctx, p, keys) = {
            let _guard = self.op_lock.lock().await;
            let lib = self.lib(id, item)?;
            if lib.ended.is_some() {
                return Err(ClientError::AccessEnded);
            }
            let mut ctx = self.ctx(id)?;
            // In the selected channel; lower `seq` only after a confirmed reinstall.
            let allow_older = lib.channel_reinstall && lib.channel() != lib.current.channel;
            // Updates download only selected components; new components are not added
            // automatically, vanished ones are dropped (spec §7 "Components" no. 6).
            let p = self
                .prepare(
                    &mut ctx,
                    item,
                    Some(lib.channel()),
                    (!allow_older).then_some(lib.current.seq),
                    Some(&lib.current.components),
                )
                .await?;
            // A new version of the base must not write into the folder of an installed
            // add-on.
            let rels = self.addon_rels(id, &lib);
            for rel in &rels {
                let hits = fsip_protocol::relations::addon_collisions(
                    p.full_paths.iter().map(String::as_str),
                    rel,
                    std::iter::empty(),
                );
                if !hits.is_empty() {
                    return Err(fsip_install::InstallError::AddonCollision(hits).into());
                }
            }
            // An update may only bring a driver if the installed version already
            // had one (consent was given at install).
            let had_driver = lib
                .current
                .manifest()
                .ok()
                .and_then(|m| {
                    let sctx = self.step_context(
                        id,
                        item,
                        &lib.name,
                        &lib.install_dir,
                        &lib.current.components,
                    );
                    plan_steps(&m, &sctx, &self.policy).ok()
                })
                .is_some_and(|s| s.has_kernel_driver());
            self.check_steps(id, item, &p, &lib.install_dir, had_driver)?;
            let keys = self
                .content_keys(&mut ctx, item, &p.manifest, &p.access, None)
                .await?;
            self.finish(&mut ctx)?;
            (ctx, p, keys)
        };
        self.update_job_meta(
            id,
            item,
            &lib0.name,
            Some(lib0.current.version.clone()),
            Some(p.release.version.clone()),
        );
        let local = local_chunks(&lib0);
        let transfer =
            Box::pin(self.download(&ctx, item, &p, &lib0.install_dir, &keys, &local, control))
                .await?;
        let _guard = self.op_lock.lock().await;
        let mut lib = self.lib(id, item)?;
        if lib.ended.is_some() {
            // The right ended during the download (spec §8.3).
            let _ = Staging::new(&lib.install_dir).discard();
            return Err(ClientError::AccessEnded);
        }
        lib.last_transfer = Some(transfer);
        lib.update = Some(PendingUpdate {
            seq: p.release.seq,
            version: p.release.version.clone(),
            policy: p.release.update_policy.clone(),
            staged: Some(p.release),
        });
        self.db.put_library(id, item, &lib)?;
        self.library_view(&lib).await
    }

    /// Switches over a prepared update – only if the app is not running (client guide §3 step 3).
    pub async fn apply_update(&self, id: &ServerId, item: &str) -> Result<LibraryView> {
        let _guard = self.op_lock.lock().await;
        self.apply_update_locked(id, item).await
    }

    pub(crate) async fn apply_update_locked(
        &self,
        id: &ServerId,
        item: &str,
    ) -> Result<LibraryView> {
        let mut lib = self.lib(id, item)?;
        if self.processes.is_running(id, item) || crate::process::files_in_use(&lib.install_dir) {
            return Err(ClientError::State(
                "app is running; the update applies after it closes".into(),
            ));
        }
        let staged = lib
            .update
            .as_ref()
            .and_then(|u| u.staged.clone())
            .ok_or_else(|| ClientError::State("no prepared update".into()))?;
        let rec = self.record(id)?;
        self.switch(
            &rec,
            Some(&lib),
            item,
            &lib.name.clone(),
            &lib.install_dir.clone(),
            &staged,
        )?;
        lib.previous = Some(std::mem::replace(&mut lib.current, staged));
        lib.update = None;
        lib.channel_reinstall = false;
        lib.started_ok_since_switch = false;
        self.db.put_library(id, item, &lib)?;
        self.library_view(&lib).await
    }

    /// Update in one step: download and, if the app is not running, switch over.
    pub async fn update(&self, id: &ServerId, item: &str) -> Result<LibraryView> {
        Box::pin(self.download_update(id, item)).await?;
        match self.apply_update(id, item).await {
            Err(ClientError::State(_)) => self.library_view(&self.lib(id, item)?).await,
            other => other,
        }
    }

    /// Roll back to the previous version (first launch after an update failed, client guide §3).
    pub async fn rollback(&self, id: &ServerId, item: &str) -> Result<LibraryView> {
        let _guard = self.op_lock.lock().await;
        let mut lib = self.lib(id, item)?;
        if self.processes.is_running(id, item) {
            return Err(ClientError::State("app is running".into()));
        }
        let prev = lib
            .previous
            .clone()
            .ok_or_else(|| ClientError::State("no previous version".into()))?;
        let rec = self.record(id)?;
        let staging = Staging::new(&lib.install_dir);
        let addons = self.addon_rels(id, &lib);
        move_addons(&lib.install_dir, staging.previous_dir(), &addons)?;
        if let Err(e) = staging.rollback() {
            let _ = move_addons(staging.previous_dir(), &lib.install_dir, &addons);
            return Err(ClientError::io("Rollback", e));
        }
        self.reapply_steps(&rec, &lib, &prev)?;
        lib.current = prev;
        lib.previous = None;
        lib.started_ok_since_switch = true;
        self.db.put_library(id, item, &lib)?;
        self.library_view(&lib).await
    }

    /// Verifies all files and downloads only broken chunks again (client guide §3 "Damaged").
    pub async fn repair(&self, id: &ServerId, item: &str) -> Result<usize> {
        let _guard = self.op_lock.lock().await;
        let mut lib = self.lib(id, item)?;
        if self.processes.is_running(id, item) {
            return Err(ClientError::State("app is running".into()));
        }
        let manifest = lib.current.manifest()?;
        let plan = plan_of(&lib.current)?;
        let report = verify_install(&lib.install_dir, &plan)?;
        if report.is_clean() {
            lib.damaged = false;
            self.db.put_library(id, item, &lib)?;
            return Ok(0);
        }
        let mut ctx = self.ctx(id)?;
        let keys = self
            .content_keys(&mut ctx, item, &manifest, &lib.access, None)
            .await?;
        self.finish(&mut ctx)?;
        let item_id = ItemId::new(item);
        let src = ChunkSource::new(&ctx.fetcher, &ctx.loc, &keys, &item_id);
        let mut fixed = 0;
        for (path, _) in &report.damaged {
            if let Some(f) = plan.files.iter().find(|f| f.path.to_string() == *path) {
                repair_file(&src, &f.path.join_to(&lib.install_dir), f).await?;
                fixed += 1;
            }
        }
        if !report.bad_symlinks.is_empty() {
            let staging = Staging::new(&lib.install_dir);
            for l in plan
                .symlinks
                .iter()
                .filter(|l| report.bad_symlinks.contains(&l.path.to_string()))
            {
                let p = l.path.join_to(staging.install_dir());
                rm_rf(&p)?;
                crate::process::symlink(&l.target, &p)?;
                fixed += 1;
            }
        }
        lib.damaged = !verify_install(&lib.install_dir, &plan)?.is_clean();
        self.db.put_library(id, item, &lib)?;
        Ok(fixed)
    }

    /// Verifies the installation without repairing (sets "Damaged").
    pub async fn verify(&self, id: &ServerId, item: &str) -> Result<bool> {
        let mut lib = self.lib(id, item)?;
        let ok = verify_install(&lib.install_dir, &plan_of(&lib.current)?)?.is_clean();
        lib.damaged = !ok;
        self.db.put_library(id, item, &lib)?;
        Ok(ok)
    }

    /// Uninstalls: undo steps, delete folders, saves as chosen (client guide §3).
    pub async fn uninstall(
        &self,
        id: &ServerId,
        item: &str,
        saves: SaveChoice,
    ) -> Result<Vec<String>> {
        let _guard = self.op_lock.lock().await;
        self.uninstall_locked(id, item, saves)
    }

    /// Uninstalls while holding the lock; a base takes its add-ons along,
    /// extras (`companion_of`) stay (spec §7 `extends`).
    fn uninstall_locked(
        &self,
        id: &ServerId,
        item: &str,
        saves: SaveChoice,
    ) -> Result<Vec<String>> {
        let lib = self.lib(id, item)?;
        if self.processes.is_running(id, item) {
            return Err(ClientError::State("app is running".into()));
        }
        let mut warnings = Vec::new();
        for addon in self.installed_addons(id, &lib) {
            warnings.extend(self.uninstall_locked(id, &addon.item_id, saves)?);
        }
        let installer = Installer::new(self.os.platform.as_ref(), self.os.admin.as_ref());
        let mut report = installer.uninstall(&self.journal_path(id, item))?;
        report.warnings.splice(0..0, warnings);
        let staging = Staging::new(&lib.install_dir);
        rm_rf(staging.staging_dir())?;
        rm_rf(staging.previous_dir())?;
        rm_rf(&lib.install_dir)?;
        if saves != SaveChoice::Keep {
            for sp in lib.current.manifest()?.save_paths.unwrap_or_default() {
                let Some(base) = self.cfg.save_dirs.base(&sp.base) else {
                    continue;
                };
                let path = SafeRelPath::parse_dir(&sp.path)?.join_to(base);
                if !path.exists() {
                    continue;
                }
                if saves == SaveChoice::Backup {
                    let hex = id.0.to_hex();
                    let dest = self
                        .cfg
                        .data_dir
                        .join("save-backups")
                        .join(hex.get(..8).unwrap_or(&hex))
                        .join(fsip_install::naming::slug(item))
                        .join(self.now().to_string())
                        .join(sp.base.as_str())
                        .join(&sp.path);
                    copy_dir(&path, &dest)?;
                }
                rm_rf(&path)?;
            }
        }
        self.db.delete_library(id, item)?;
        Ok(report.warnings)
    }

    /// Enqueues a component change (user job; client guide §3 "Manage components and
    /// add-ons"). Runs like an update via staging and an atomic switch-over:
    /// newly selected components are downloaded, deselected ones are missing in the new version,
    /// the old selection stays as the previous version (rollback possible).
    pub fn enqueue_components(
        &self,
        id: &ServerId,
        item: &str,
        wanted: Vec<String>,
    ) -> Result<crate::downloads::JobRecord> {
        let lib = self.lib(id, item)?;
        if lib.ended.is_some() {
            return Err(ClientError::AccessEnded);
        }
        if self
            .jobs()
            .iter()
            .any(|j| &j.server_id == id && j.item_id == item && !j.state.is_final())
        {
            return Err(ClientError::State(
                "a download for this item is running".into(),
            ));
        }
        self.enqueue(
            id,
            item,
            &lib.name,
            JobKind::Components,
            JobClass::User,
            JobOptions {
                components: Some(wanted),
                ..JobOptions::default()
            },
            (
                Some(lib.current.version.clone()),
                Some(lib.current.version.clone()),
            ),
            None,
        )
    }

    /// Changes the components immediately (without a worker; tests, CLI).
    pub async fn change_components(
        &self,
        id: &ServerId,
        item: &str,
        wanted: Vec<String>,
    ) -> Result<LibraryView> {
        let job = self.enqueue_components(id, item, wanted)?;
        match self.run_now(job).await? {
            Executed::Done(v) | Executed::Ready(v) => Ok(*v),
        }
    }

    pub(crate) async fn execute_components(
        &self,
        job: &crate::downloads::JobRecord,
        control: &crate::downloads::transfer::Control,
    ) -> Result<Executed> {
        let (id, item) = (&job.server_id, job.item_id.as_str());
        let wanted: fsip_protocol::components::Selection =
            job.opts.components.iter().flatten().cloned().collect();
        let (ctx, p, keys, lib0) = {
            let _guard = self.op_lock.lock().await;
            let mut lib = self.lib(id, item)?;
            if self.processes.is_running(id, item) {
                return Err(ClientError::State("app is running".into()));
            }
            let mut ctx = self.ctx(id)?;
            if let Some(e) = self.transport_block(&ctx.rec) {
                return Err(e);
            }
            if let Some(a) = ctx.rec.download_block() {
                return Err(ClientError::Blocked(a));
            }
            // A prepared update applies to the old selection: discard it.
            if lib.update.as_ref().is_some_and(|u| u.staged.is_some()) {
                let _ = Staging::new(&lib.install_dir).discard();
                if let Some(u) = lib.update.as_mut() {
                    u.staged = None;
                }
                self.db.put_library(id, item, &lib)?;
            }
            let manifest = lib.current.manifest()?;
            let parts = parts_of(&lib.current, &manifest)?;
            let full = InstallPlan::from_parts(&manifest, &parts)?;
            let selection = fsip_protocol::components::resolve_selection(&manifest, &wanted);
            let mut release = lib.current.clone();
            release.components = selection.clone();
            let p = Prepared {
                full_paths: full.paths().map(ToString::to_string).collect(),
                plan: full.select(Some(&selection)),
                release,
                manifest,
                parts,
                item: None,
                name: lib.name.clone(),
                access: lib.access.clone(),
            };
            let had_driver = {
                let sctx = self.step_context(
                    id,
                    item,
                    &lib.name,
                    &lib.install_dir,
                    &lib.current.components,
                );
                plan_steps(&p.manifest, &sctx, &self.policy).is_ok_and(|s| s.has_kernel_driver())
            };
            self.check_steps(
                id,
                item,
                &p,
                &lib.install_dir,
                had_driver || job.opts.confirm_kernel_driver,
            )?;
            let keys = self
                .content_keys(&mut ctx, item, &p.manifest, &p.access, None)
                .await?;
            self.finish(&mut ctx)?;
            (ctx, p, keys, lib)
        };
        let local = local_chunks(&lib0);
        let transfer =
            Box::pin(self.download(&ctx, item, &p, &lib0.install_dir, &keys, &local, control))
                .await?;
        let _guard = self.op_lock.lock().await;
        let mut lib = self.lib(id, item)?;
        if self.processes.is_running(id, item) {
            let _ = Staging::new(&lib.install_dir).discard();
            return Err(ClientError::State("app is running".into()));
        }
        let rec = self.record(id)?;
        self.switch(
            &rec,
            Some(&lib),
            item,
            &lib.name.clone(),
            &lib.install_dir.clone(),
            &p.release,
        )?;
        lib.previous = Some(std::mem::replace(&mut lib.current, p.release));
        lib.last_transfer = Some(transfer);
        lib.damaged = false;
        self.db.put_library(id, item, &lib)?;
        Ok(Executed::Done(Box::new(self.library_view(&lib).await?)))
    }

    /// Components of an item for the install sheet or "Manage…": installed
    /// from the installed version (without network), otherwise from the newest release for
    /// this system (verified like an install, without chunks).
    pub async fn components_view(
        &self,
        id: &ServerId,
        item: &str,
    ) -> Result<crate::dto::ComponentsView> {
        let l = Localizer::new(&self.languages());
        let langs = self.languages();
        let lang_refs: Vec<&str> = langs.iter().map(String::as_str).collect();
        let (manifest, parts, selected, installed, name, version, location) =
            match self.db.library_entry::<LibraryRecord>(id, item)? {
                Some(lib) => {
                    let m = lib.current.manifest()?;
                    let parts = parts_of(&lib.current, &m)?;
                    (
                        m,
                        parts,
                        lib.current.components.clone(),
                        true,
                        lib.name.clone(),
                        lib.current.version.clone(),
                        lib.install_dir.clone(),
                    )
                }
                None => {
                    let _guard = self.op_lock.lock().await;
                    let mut ctx = self.ctx(id)?;
                    let p = self.prepare(&mut ctx, item, None, None, None).await?;
                    self.finish(&mut ctx)?;
                    let sel = p.release.components.clone();
                    let dir = self.default_dir(id, item);
                    (
                        p.manifest,
                        p.parts,
                        sel,
                        false,
                        p.name,
                        p.release.version,
                        dir,
                    )
                }
            };
        let defaults = fsip_protocol::components::default_selection(&manifest, &lang_refs);
        let mut sizes: std::collections::BTreeMap<String, (u64, u64)> = Default::default();
        let (mut base_size, mut base_download) = (0, 0);
        for k in parts
            .iter()
            .flat_map(|p| p.files.iter())
            .filter_map(fsip_protocol::OpenTagged::known)
        {
            if let fsip_protocol::KnownEntry::File {
                size,
                chunks,
                component,
                ..
            } = k
            {
                let dl: u64 = chunks.iter().map(|c| c.stored_size.unwrap_or(c.size)).sum();
                match component {
                    Some(c) => {
                        let e = sizes.entry(c.clone()).or_default();
                        e.0 += size;
                        e.1 += dl;
                    }
                    None => {
                        base_size += size;
                        base_download += dl;
                    }
                }
            }
        }
        let components = manifest
            .components
            .iter()
            .flatten()
            .map(|c| crate::dto::ComponentOption {
                id: c.id.clone(),
                label: l.opt(c.label.as_ref()).unwrap_or_else(|| c.id.clone()),
                group: c.group.clone(),
                hidden: c.is_hidden(),
                requires: c.requires.clone().unwrap_or_default(),
                size: sizes.get(&c.id).map_or(0, |s| s.0),
                download_size: sizes.get(&c.id).map_or(0, |s| s.1),
                default: defaults.contains(&c.id),
            })
            .collect();
        let groups = manifest
            .component_groups
            .iter()
            .flatten()
            .map(|g| crate::dto::ComponentGroupView {
                id: g.id.clone(),
                label: l.opt(g.label.as_ref()).unwrap_or_else(|| g.id.clone()),
                one: g.is_one(),
            })
            .collect();
        let free_space = self
            .downloads
            .space_override()
            .or_else(|| crate::space::available(&location));
        Ok(crate::dto::ComponentsView {
            item_id: item.to_owned(),
            name,
            version,
            installed,
            components,
            groups,
            selected: selected.into_iter().collect(),
            base_size,
            base_download,
            location: location.display().to_string(),
            free_space,
        })
    }
}
